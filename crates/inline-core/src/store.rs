//! Writes, history, the log, crash recovery and undo.
//!
//! Every write holds the per-vault write lock (`.inline/write.lock`) for the whole
//! read-modify-write, then: secret check → previous versions into `.inline/history/<op>/` →
//! journal marker `.pending.json` → atomic writes → synced line in `.inline/log.jsonl` →
//! remove `.pending.json`.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::util::{atomic_write, new_id, now_rfc3339};
use crate::{Error, Result, Vault};

const LOG: &str = ".inline/log.jsonl";
const HISTORY: &str = ".inline/history";
const LOCK: &str = ".inline/write.lock";
const PENDING_MARKER: &str = ".pending.json";
const UNRESOLVED_MARKER: &str = ".unresolved.json";

/// Default maximum wait for acquiring a vault's cross-process write lock.
pub(crate) const DEFAULT_LOCK_TIMEOUT: Duration = Duration::from_secs(5);

/// Exclusive per-vault write lock backed by an OS file lock (`std::fs::File::try_lock`).
/// Released automatically on drop or if the holding process exits unexpectedly.
pub(crate) struct WriteLock {
    file: fs::File,
}

impl Drop for WriteLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// One file to write (`Some`) or remove (`None`), by vault-relative path.
pub(crate) struct Change {
    pub rel: String,
    pub bytes: Option<Vec<u8>>,
}

impl Change {
    pub fn write(rel: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Change {
        Change {
            rel: rel.into(),
            bytes: Some(bytes.into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FileChange {
    pub path: String,
    /// The file existed before, so its previous version is in history.
    pub existed: bool,
    /// SHA-256 hex digest of the file before this op (None if it did not exist).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_sha256: Option<String>,
    /// SHA-256 hex digest of the file as this op left it (None if deleted or legacy log).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_sha256: Option<String>,
    /// True when this op deleted the file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
}

/// One line of `.inline/log.jsonl`: a load or a write.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LogEntry {
    pub time: String,
    pub agent: String,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub op: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undoes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
}

/// One marker file stored in `.inline/history/<op>/.pending.json` while a write is in flight.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct PendingOp {
    op: String,
    action: String,
    time: String,
    files: Vec<FileChange>,
}

/// Summary returned by [`Vault::recover_interrupted`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RecoveryReport {
    /// Pending operations whose log entry was already committed (stale marker cleaned up).
    pub finalized: usize,
    /// Interrupted operations cleanly rolled back to their pre-operation state.
    pub rolled_back: usize,
    /// Interrupted operations that left files untouched because newer work was detected.
    pub skipped_conflicts: usize,
    /// Human-readable details for any skipped conflicts.
    pub warnings: Vec<String>,
}

/// Lowercase hex SHA-256 digest of `bytes`.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn file_sha256(path: &std::path::Path) -> Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(sha256_hex(&bytes))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::io(path.display(), e)),
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FailPoint {
    HistoryBackup,
    JournalWrite,
    ApplyChange(usize),
    LogAppend,
    Rollback,
}

#[cfg(test)]
std::thread_local! {
    static FAIL_ONCE: std::cell::Cell<Option<FailPoint>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn set_fail_once(fp: Option<FailPoint>) {
    FAIL_ONCE.with(|c| c.set(fp));
}

#[cfg(test)]
fn check_fail(fp: FailPoint) -> Result<()> {
    FAIL_ONCE.with(|c| {
        if c.get() == Some(fp) {
            c.set(None);
            Err(Error::Io(format!("injected failure at {fp:?}")))
        } else {
            Ok(())
        }
    })
}

#[cfg(not(test))]
#[inline]
fn check_fail_noop() -> Result<()> {
    Ok(())
}

struct PlannedChange<'a> {
    change: &'a Change,
    meta: FileChange,
    old_bytes: Option<Vec<u8>>,
}

impl Vault {
    /// Acquires the exclusive per-vault OS lock without running recovery (used by recovery itself).
    fn raw_write_lock(&self) -> Result<WriteLock> {
        let path = self.path(LOCK);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| Error::io(dir.display(), e))?;
        }
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| Error::io(path.display(), e))?;

        let timeout = self.lock_timeout();
        let deadline = Instant::now() + timeout;
        let mut backoff = Duration::from_millis(2);
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(WriteLock { file }),
                Err(fs::TryLockError::WouldBlock) => {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(Error::Busy(format!(
                            "Another Inline process is writing to this vault ({}). Wait a moment and try again.",
                            self.root().display()
                        )));
                    }
                    let sleep_for = backoff.min(deadline - now);
                    std::thread::sleep(sleep_for);
                    backoff = (backoff * 2).min(Duration::from_millis(25));
                }
                Err(fs::TryLockError::Error(e)) => {
                    return Err(Error::io(path.display(), e));
                }
            }
        }
    }

    /// Acquires the exclusive per-vault write lock with a bounded wait and recovers any
    /// interrupted prior write before the new operation reads or modifies vault state.
    pub(crate) fn write_lock(&self) -> Result<WriteLock> {
        let lock = self.raw_write_lock()?;
        self.recover_interrupted_locked(&lock)?;
        Ok(lock)
    }

    /// Inspects `.inline/history/*/.pending.json` under the vault write lock and safely
    /// recovers any interrupted write operations without overwriting newer work.
    pub fn recover_interrupted(&self) -> Result<RecoveryReport> {
        let lock = self.raw_write_lock()?;
        self.recover_interrupted_locked(&lock)
    }

    fn recover_interrupted_locked(&self, _lock: &WriteLock) -> Result<RecoveryReport> {
        let hist_root = self.path(HISTORY);
        let Ok(entries) = fs::read_dir(&hist_root) else {
            return Ok(RecoveryReport::default());
        };
        let mut pending_dirs = Vec::new();
        for entry in entries.flatten() {
            let dir = entry.path();
            let marker = dir.join(PENDING_MARKER);
            if marker.is_file() {
                pending_dirs.push((
                    entry.file_name().to_string_lossy().into_owned(),
                    dir,
                    marker,
                ));
            }
        }
        if pending_dirs.is_empty() {
            return Ok(RecoveryReport::default());
        }
        pending_dirs.sort_by(|a, b| a.0.cmp(&b.0));

        let committed_ops: HashSet<String> = self
            .log_entries()?
            .into_iter()
            .filter_map(|e| e.op)
            .collect();

        let mut report = RecoveryReport::default();
        for (_op_dir_name, dir, marker) in pending_dirs {
            let text = match fs::read_to_string(&marker) {
                Ok(t) => t,
                Err(e) => return Err(Error::io(marker.display(), e)),
            };
            let pending: PendingOp = match serde_json::from_str(&text) {
                Ok(p) => p,
                Err(e) => {
                    let dest = dir.join(UNRESOLVED_MARKER);
                    let _ = fs::rename(&marker, &dest);
                    report.skipped_conflicts += 1;
                    report.warnings.push(format!(
                        "Could not parse recovery marker {}: {e}",
                        marker.display()
                    ));
                    continue;
                }
            };

            // If the log entry is already present, the write committed before the crash.
            if committed_ops.contains(&pending.op) {
                let _ = fs::remove_file(&marker);
                report.finalized += 1;
                continue;
            }

            let mut had_conflict = false;
            for f in pending.files.iter().rev() {
                let target = self.path(&f.path);
                let cur_hash = file_sha256(&target)?;
                if f.existed {
                    if cur_hash == f.before_sha256 {
                        // Already in its pre-operation state.
                        continue;
                    }
                    let matches_op_output = (f.deleted && cur_hash.is_none())
                        || (f.after_sha256.is_some() && cur_hash == f.after_sha256);
                    if matches_op_output {
                        let hist = self.path(&format!("{HISTORY}/{}/{}", pending.op, f.path));
                        let backup = fs::read(&hist).map_err(|e| Error::io(hist.display(), e))?;
                        if let Some(ref want) = f.before_sha256
                            && sha256_hex(&backup) != *want
                        {
                            had_conflict = true;
                            report.warnings.push(format!(
                                "Skipped recovering {} for interrupted {} ({}): history backup hash mismatch.",
                                f.path, pending.action, pending.op
                            ));
                            continue;
                        }
                        atomic_write(&target, &backup)?;
                    } else {
                        had_conflict = true;
                        report.warnings.push(format!(
                            "Skipped recovering {} for interrupted {} ({}): file contains newer changes.",
                            f.path, pending.action, pending.op
                        ));
                    }
                } else {
                    if cur_hash.is_none() {
                        // File was never written or was already removed.
                        continue;
                    }
                    if f.after_sha256.is_some() && cur_hash == f.after_sha256 {
                        match fs::remove_file(&target) {
                            Ok(()) => {}
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                            Err(e) => return Err(Error::io(target.display(), e)),
                        }
                    } else {
                        had_conflict = true;
                        report.warnings.push(format!(
                            "Skipped removing {} for interrupted {} ({}): file contains newer changes.",
                            f.path, pending.action, pending.op
                        ));
                    }
                }
            }

            if had_conflict {
                let dest = dir.join(UNRESOLVED_MARKER);
                let _ = fs::rename(&marker, &dest);
                report.skipped_conflicts += 1;
            } else {
                let _ = fs::remove_file(&marker);
                let _ = fs::remove_dir(&dir);
                report.rolled_back += 1;
            }
        }
        Ok(report)
    }

    /// Applies a set of changes as one operation under an already-held vault write lock
    /// and returns its op id.
    pub(crate) fn commit_locked(
        &self,
        _lock: &WriteLock,
        action: &str,
        profiles: Vec<String>,
        items: Vec<String>,
        changes: Vec<Change>,
        undoes: Option<String>,
    ) -> Result<String> {
        // 1. Validate paths and secret-check all text payloads before touching disk.
        for c in &changes {
            if c.rel.split('/').any(|p| p == ".." || p.is_empty()) {
                return Err(Error::Invalid(format!("bad path {}", c.rel)));
            }
            if let Some(bytes) = &c.bytes
                && let Ok(text) = std::str::from_utf8(bytes)
                && let Some(kind) = crate::secrets::find(text)
            {
                return Err(Error::Secret(kind));
            }
        }

        let op = new_id();
        let time = now_rfc3339();

        // 2. Plan every file change and snapshot existing bytes.
        let mut planned: Vec<PlannedChange<'_>> = Vec::with_capacity(changes.len());
        for c in &changes {
            let path = self.path(&c.rel);
            let existed = path.is_file();
            if c.bytes.is_none() && !existed {
                continue;
            }
            let old_bytes = if existed {
                Some(fs::read(&path).map_err(|e| Error::io(path.display(), e))?)
            } else {
                None
            };
            let before_sha256 = old_bytes.as_deref().map(sha256_hex);
            let (after_sha256, deleted) = match &c.bytes {
                Some(b) => (Some(sha256_hex(b)), false),
                None => (None, true),
            };
            planned.push(PlannedChange {
                change: c,
                meta: FileChange {
                    path: c.rel.clone(),
                    existed,
                    before_sha256,
                    after_sha256,
                    deleted,
                },
                old_bytes,
            });
        }

        let op_hist_dir = self.path(&format!("{HISTORY}/{op}"));

        // 3. Back up every pre-existing file into `.inline/history/<op>/` before modifying any target.
        for p in &planned {
            if let Some(old) = &p.old_bytes {
                #[cfg(test)]
                if let Err(e) = check_fail(FailPoint::HistoryBackup) {
                    let _ = fs::remove_dir_all(&op_hist_dir);
                    return Err(e);
                }
                #[cfg(not(test))]
                let _ = check_fail_noop();

                let hist = self.path(&format!("{HISTORY}/{op}/{}", p.meta.path));
                if let Err(e) = atomic_write(&hist, old) {
                    let _ = fs::remove_dir_all(&op_hist_dir);
                    return Err(e);
                }
            }
        }

        let files: Vec<FileChange> = planned.iter().map(|p| p.meta.clone()).collect();

        // 4. Write the journal marker `.inline/history/<op>/.pending.json` before modifying targets.
        let marker = op_hist_dir.join(PENDING_MARKER);
        let pending = PendingOp {
            op: op.clone(),
            action: action.to_string(),
            time: time.clone(),
            files: files.clone(),
        };
        let marker_bytes = serde_json::to_vec(&pending)
            .map_err(|e| Error::Invalid(format!("can't write journal marker: {e}")))?;
        #[cfg(test)]
        if let Err(e) = check_fail(FailPoint::JournalWrite) {
            let _ = fs::remove_dir_all(&op_hist_dir);
            return Err(e);
        }
        if let Err(e) = atomic_write(&marker, &marker_bytes) {
            let _ = fs::remove_dir_all(&op_hist_dir);
            return Err(e);
        }

        // 5. Apply atomic writes / removals. Roll back explicitly on any error.
        let mut applied = 0usize;
        for (idx, p) in planned.iter().enumerate() {
            let path = self.path(&p.meta.path);
            let step: Result<()> = apply_planned_change(idx, &path, p.change.bytes.as_deref());
            match step {
                Ok(()) => applied += 1,
                Err(orig_err) => {
                    return Err(self.rollback_failed_op(
                        &op,
                        &op_hist_dir,
                        &marker,
                        &planned[..applied],
                        orig_err,
                    ));
                }
            }
        }

        // 6. Commit the log line durably; roll back vault changes if the log write fails.
        let entry = LogEntry {
            time,
            agent: self.agent().to_string(),
            action: action.to_string(),
            op: Some(op.clone()),
            profiles,
            items,
            files,
            undoes,
            query: None,
        };
        if let Err(log_err) = self.append_log_checked(&entry) {
            return Err(self.rollback_failed_op(
                &op,
                &op_hist_dir,
                &marker,
                &planned[..applied],
                log_err,
            ));
        }

        // 7. Commit succeeded: remove the journal marker (and empty history dir if no backups).
        let _ = fs::remove_file(&marker);
        let _ = fs::remove_dir(&op_hist_dir);
        Ok(op)
    }

    fn rollback_failed_op(
        &self,
        op: &str,
        op_hist_dir: &std::path::Path,
        marker: &std::path::Path,
        applied: &[PlannedChange<'_>],
        orig_err: Error,
    ) -> Error {
        let mut rollback_errs = Vec::new();
        for p in applied.iter().rev() {
            let path = self.path(&p.meta.path);
            let res: Result<()> = (|| {
                #[cfg(test)]
                check_fail(FailPoint::Rollback)?;
                if p.meta.existed {
                    let hist = self.path(&format!("{HISTORY}/{op}/{}", p.meta.path));
                    let backup = fs::read(&hist).map_err(|e| Error::io(hist.display(), e))?;
                    atomic_write(&path, &backup)
                } else {
                    match fs::remove_file(&path) {
                        Ok(()) => Ok(()),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                        Err(e) => Err(Error::io(path.display(), e)),
                    }
                }
            })();
            if let Err(e) = res {
                rollback_errs.push(format!("{}: {e}", p.meta.path));
            }
        }
        if rollback_errs.is_empty() {
            let _ = fs::remove_file(marker);
            let _ = fs::remove_dir_all(op_hist_dir);
            orig_err
        } else {
            // Keep `.pending.json` in place so crash recovery can inspect the partial state.
            Error::Io(format!(
                "{orig_err}; rollback also failed: {}",
                rollback_errs.join("; ")
            ))
        }
    }

    /// Logs a read (start, load_profile, search, get). Never fails the caller.
    /// Redacts queries matching secret patterns so sensitive text is never written to disk.
    pub(crate) fn log_read(
        &self,
        action: &str,
        profiles: Vec<String>,
        items: Vec<String>,
        query: Option<String>,
    ) {
        let query = query.map(|q| match crate::secrets::find(&q) {
            Some(kind) => format!("[redacted: {kind}]"),
            None => q,
        });
        let _ = self.append_log_best_effort(&LogEntry {
            time: now_rfc3339(),
            agent: self.agent().to_string(),
            action: action.to_string(),
            profiles,
            items,
            query,
            ..LogEntry::default()
        });
    }

    fn append_log_checked(&self, entry: &LogEntry) -> Result<()> {
        #[cfg(test)]
        check_fail(FailPoint::LogAppend)?;

        let path = self.path(LOG);
        let mut line = serde_json::to_string(entry)
            .map_err(|e| Error::Invalid(format!("can't serialize log entry: {e}")))?;
        line.push('\n');
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| Error::io(dir.display(), e))?;
        }
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| Error::io(path.display(), e))?;
        f.write_all(line.as_bytes())
            .map_err(|e| Error::io(path.display(), e))?;
        f.sync_all().map_err(|e| Error::io(path.display(), e))?;
        Ok(())
    }

    fn append_log_best_effort(&self, entry: &LogEntry) -> std::io::Result<()> {
        let path = self.path(LOG);
        let Ok(mut line) = serde_json::to_string(entry) else {
            return Ok(());
        };
        line.push('\n');
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        f.write_all(line.as_bytes())
    }

    /// All log entries, oldest first. Lines that don't parse are skipped.
    pub fn log_entries(&self) -> Result<Vec<LogEntry>> {
        let path = self.path(LOG);
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(Error::io(path.display(), e)),
        };
        Ok(text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect())
    }

    /// Restores the previous version of the files an earlier write changed.
    /// `target` is an item id (or a 6+ character prefix) or an op id; with none,
    /// the most recent write that hasn't been undone is undone.
    ///
    /// Validates every affected file before changing anything so a targeted undo
    /// can never silently overwrite newer edits or external modifications.
    pub fn undo(&self, target: Option<&str>) -> Result<crate::UndoResult> {
        let lock = self.write_lock()?;
        let entries = self.log_entries()?;
        // An op is undone when an undo that is itself still in effect targets it.
        // Walking newest first, an undo that was undone (a redo) cancels nothing.
        let mut undone: Vec<&str> = Vec::new();
        for e in entries.iter().rev() {
            let cancelled = e.op.as_deref().is_some_and(|op| undone.contains(&op));
            if let (false, Some(target)) = (cancelled, e.undoes.as_deref()) {
                undone.push(target);
            }
        }
        let want = target.map(|t| t.trim().to_ascii_uppercase());
        let pick_idx = entries.iter().enumerate().rev().find_map(|(idx, e)| {
            let op = e.op.as_deref()?;
            if e.files.is_empty() || undone.contains(&op) {
                return None;
            }
            let matched = match &want {
                // The first build of the vault is only undone by its op id.
                None => e.action != "undo" && e.action != "seed",
                Some(w) => {
                    op == w
                        || (e.action != "undo"
                            && e.items.iter().any(|i| {
                                let i = i.to_ascii_uppercase();
                                i == *w || (w.len() >= 6 && i.starts_with(w.as_str()))
                            }))
                }
            };
            matched.then_some(idx)
        });
        let Some(entry_idx) = pick_idx else {
            return Err(Error::NotFound(match target {
                Some(t) => format!("No change to {t} that can be undone."),
                None => "Nothing to undo.".into(),
            }));
        };
        let entry = &entries[entry_idx];
        let op = entry.op.clone().unwrap_or_default();

        // Active (not undone) operations that occurred after `entry`.
        let later_active = |rel: &str| -> Option<&LogEntry> {
            entries[entry_idx + 1..].iter().rev().find(|e| {
                let Some(later_op) = e.op.as_deref() else {
                    return false;
                };
                !undone.contains(&later_op) && e.files.iter().any(|f| f.path == rel)
            })
        };

        // Pre-flight check every affected file and its history backup BEFORE applying anything.
        let mut changes = Vec::with_capacity(entry.files.len());
        for f in entry.files.iter().rev() {
            let path = self.path(&f.path);
            let cur_hash = file_sha256(&path)?;
            let later = later_active(&f.path);

            if f.deleted {
                if cur_hash.is_some() {
                    return Err(Error::Conflict(match later {
                        Some(l) => format!(
                            "Can't undo {} ({op}): {} was recreated by a later {} ({}). Undo that change first so newer work isn't overwritten.",
                            entry.action,
                            f.path,
                            l.action,
                            l.op.as_deref().unwrap_or("")
                        ),
                        None => format!(
                            "Can't undo {} ({op}): {} exists again on disk (recreated externally). Move or remove it first so your newer file isn't overwritten.",
                            entry.action, f.path
                        ),
                    }));
                }
            } else if let Some(expected_after) = &f.after_sha256 {
                match cur_hash.as_deref() {
                    Some(actual) if actual == expected_after.as_str() => {}
                    Some(_) => {
                        return Err(Error::Conflict(match later {
                            Some(l) => format!(
                                "Can't undo {} ({op}): {} was modified by a later {} ({}). Undo that change first so newer work isn't overwritten.",
                                entry.action,
                                f.path,
                                l.action,
                                l.op.as_deref().unwrap_or("")
                            ),
                            None => format!(
                                "Can't undo {} ({op}): {} was modified externally since then. Review or back up the file before restoring the older version from .inline/history/{op}/{}.",
                                entry.action, f.path, f.path
                            ),
                        }));
                    }
                    None => {
                        return Err(Error::Conflict(match later {
                            Some(l) => format!(
                                "Can't undo {} ({op}): {} was removed or moved by a later {} ({}). Undo that change first.",
                                entry.action,
                                f.path,
                                l.action,
                                l.op.as_deref().unwrap_or("")
                            ),
                            None => format!(
                                "Can't undo {} ({op}): {} is no longer on disk (removed or moved externally).",
                                entry.action, f.path
                            ),
                        }));
                    }
                }
            } else if let Some(l) = later {
                // Legacy log entry without hashes: still block if a later active op touched the file.
                return Err(Error::Conflict(format!(
                    "Can't undo {} ({op}): {} was changed by a later {} ({}). Undo that change first.",
                    entry.action,
                    f.path,
                    l.action,
                    l.op.as_deref().unwrap_or("")
                )));
            }

            if f.existed {
                let hist = self.path(&format!("{HISTORY}/{op}/{}", f.path));
                let bytes = fs::read(&hist).map_err(|e| {
                    Error::Io(format!(
                        "Can't undo {} ({op}): history backup {} is unreadable ({e}).",
                        entry.action,
                        hist.display()
                    ))
                })?;
                if let Some(expected_before) = &f.before_sha256
                    && sha256_hex(&bytes) != *expected_before
                {
                    return Err(Error::Conflict(format!(
                        "Can't undo {} ({op}): history backup for {} does not match its recorded checksum.",
                        entry.action, f.path
                    )));
                }
                changes.push(Change::write(f.path.clone(), bytes));
            } else {
                changes.push(Change {
                    rel: f.path.clone(),
                    bytes: None,
                });
            }
        }

        let new_op = self.commit_locked(
            &lock,
            "undo",
            entry.profiles.clone(),
            entry.items.clone(),
            changes,
            Some(op.clone()),
        )?;
        Ok(crate::UndoResult {
            undone_op: op,
            undone_action: entry.action.clone(),
            items: entry.items.clone(),
            files: entry.files.iter().map(|f| f.path.clone()).collect(),
            op: new_op,
        })
    }
}

fn apply_planned_change(idx: usize, path: &std::path::Path, bytes: Option<&[u8]>) -> Result<()> {
    #[cfg(test)]
    check_fail(FailPoint::ApplyChange(idx))?;
    let _ = idx;
    match bytes {
        Some(b) => atomic_write(path, b),
        None => fs::remove_file(path).map_err(|e| Error::io(path.display(), e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AddRule, Level, NewNote};

    fn test_vault() -> (tempfile::TempDir, Vault) {
        let tmp = tempfile::tempdir().unwrap();
        let v = Vault::open(tmp.path()).unwrap().with_agent("tester");
        (tmp, v)
    }

    #[test]
    fn failed_history_backup_leaves_vault_and_log_untouched() {
        let (tmp, v) = test_vault();
        let note = v
            .add_note(NewNote {
                title: Some("Original".into()),
                body: "Before edit.".into(),
                ..NewNote::default()
            })
            .unwrap();
        let before_file = fs::read_to_string(&note.path).unwrap();
        let before_log = fs::read_to_string(tmp.path().join(LOG)).unwrap();

        set_fail_once(Some(FailPoint::HistoryBackup));
        let err = v.append_note(&note.id, "Should fail.", None).unwrap_err();
        assert!(err.to_string().contains("HistoryBackup"));

        assert_eq!(fs::read_to_string(&note.path).unwrap(), before_file);
        assert_eq!(
            fs::read_to_string(tmp.path().join(LOG)).unwrap(),
            before_log
        );
    }

    #[test]
    fn failed_log_append_rolls_back_all_written_files() {
        let (tmp, v) = test_vault();
        let note = v
            .add_note(NewNote {
                title: Some("Log fail test".into()),
                body: "First line.".into(),
                ..NewNote::default()
            })
            .unwrap();
        let before_file = fs::read_to_string(&note.path).unwrap();
        let before_log = fs::read_to_string(tmp.path().join(LOG)).unwrap();

        set_fail_once(Some(FailPoint::LogAppend));
        let err = v
            .append_note(&note.id, "Must be rolled back.", None)
            .unwrap_err();
        assert!(err.to_string().contains("LogAppend"));

        assert_eq!(fs::read_to_string(&note.path).unwrap(), before_file);
        assert_eq!(
            fs::read_to_string(tmp.path().join(LOG)).unwrap(),
            before_log
        );
        // No dangling pending markers remain after a clean rollback.
        assert_eq!(v.recover_interrupted().unwrap(), RecoveryReport::default());
    }

    #[test]
    fn failure_partway_through_multi_file_op_rolls_back_earlier_files() {
        let (tmp, v) = test_vault();
        let png: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99,
            0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        let refs_before: Vec<_> = fs::read_dir(tmp.path().join("profiles/ui/references"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        let rules_before: Vec<_> = fs::read_dir(tmp.path().join("profiles/ui/rules"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();

        // add_rule with screenshot writes 3 files: image, ref md, rule md.
        // Fail on index 2 (rule md) after index 0 and 1 have been written.
        set_fail_once(Some(FailPoint::ApplyChange(2)));
        let err = v
            .add_rule(AddRule {
                profile: "ui".into(),
                level: Level::Avoid,
                text: "Partial failure rule.".into(),
                why: None,
                user_said: Some("rollback check".into()),
                screenshot: Some(crate::ImageInput::Bytes(png.to_vec())),
            })
            .unwrap_err();
        assert!(err.to_string().contains("ApplyChange(2)"));

        let refs_after: Vec<_> = fs::read_dir(tmp.path().join("profiles/ui/references"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        let rules_after: Vec<_> = fs::read_dir(tmp.path().join("profiles/ui/rules"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(
            refs_after, refs_before,
            "screenshot files must be rolled back"
        );
        assert_eq!(rules_after, rules_before, "rule file must not exist");
    }

    #[test]
    fn rollback_failure_is_surfaced_explicitly_and_retains_journal_marker() {
        let (_tmp, v) = test_vault();
        let note = v
            .add_note(NewNote {
                title: Some("Rollback failure".into()),
                body: "Initial.".into(),
                ..NewNote::default()
            })
            .unwrap();

        // Fail log append AND fail rollback -> error must mention BOTH, and marker stays for recovery.
        set_fail_once(Some(FailPoint::LogAppend));
        let orig = v.find_note(&note.id).unwrap();
        let lock = v.raw_write_lock().unwrap();
        // Trigger a commit where log fails, and right before rollback we inject Rollback failure
        // by exercising rollback_failed_op directly with FailPoint::Rollback.
        let op = new_id();
        let op_dir = v.path(&format!("{HISTORY}/{op}"));
        let hist_file = op_dir.join(&orig.rel);
        let old_bytes = fs::read(&note.path).unwrap();
        atomic_write(&hist_file, &old_bytes).unwrap();
        let marker = op_dir.join(PENDING_MARKER);
        let new_bytes = b"modified bytes".to_vec();
        let pending = PendingOp {
            op: op.clone(),
            action: "test_op".into(),
            time: now_rfc3339(),
            files: vec![FileChange {
                path: orig.rel.clone(),
                existed: true,
                before_sha256: Some(sha256_hex(&old_bytes)),
                after_sha256: Some(sha256_hex(&new_bytes)),
                deleted: false,
            }],
        };
        atomic_write(&marker, &serde_json::to_vec(&pending).unwrap()).unwrap();
        atomic_write(std::path::Path::new(&note.path), &new_bytes).unwrap();

        let change = Change::write(orig.rel.clone(), new_bytes.clone());
        let planned = [PlannedChange {
            change: &change,
            meta: pending.files[0].clone(),
            old_bytes: Some(old_bytes.clone()),
        }];

        set_fail_once(Some(FailPoint::Rollback));
        let err = v.rollback_failed_op(
            &op,
            &op_dir,
            &marker,
            &planned,
            Error::Io("disk full".into()),
        );
        let msg = err.to_string();
        assert!(msg.contains("disk full"), "original error preserved: {msg}");
        assert!(
            msg.contains("rollback also failed"),
            "rollback error surfaced: {msg}"
        );
        assert!(marker.is_file(), "marker kept for subsequent recovery");
        drop(lock);

        // Next recovery cleanly finishes restoring the file and is safe to repeat.
        let rep1 = v.recover_interrupted().unwrap();
        assert_eq!(rep1.rolled_back, 1);
        assert_eq!(fs::read(&note.path).unwrap(), old_bytes);
        let rep2 = v.recover_interrupted().unwrap();
        assert_eq!(rep2, RecoveryReport::default());
    }
}
