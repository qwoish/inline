//! Writes, history, the log, crash recovery and undo.
//!
//! Every write holds the per-vault write lock (`.inline/write.lock`) for the whole
//! read-modify-write, then: secret check → previous versions into `.inline/history/<op>/` →
//! journal marker `.pending.json` → atomic writes → synced line in `.inline/log.jsonl` →
//! remove `.pending.json`.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::util::{atomic_write, new_id, now_rfc3339};
use crate::{Error, Result, Vault};

const LOG: &str = ".inline/log.jsonl";
const HISTORY: &str = ".inline/history";

/// How many earlier copies of one board history keeps: undo and the log's recent past always work, and a busy board stops
/// growing history by a whole copy a move. About 10 MB for a 200-picture board.
pub const BOARD_HISTORY_KEEP: usize = 200;
/// History is trimmed on every this-many'th board write, so a move doesn't pay for it.
const BOARD_TRIM_EVERY: u32 = 20;
static BOARD_WRITES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
const LOCK: &str = ".inline/write.lock";
const LOG_LOCK: &str = ".inline/log.lock";
const ACTIVE_JOURNAL: &str = ".inline/write.pending";
const SEED_STATE: &str = ".inline/seed-state";
const PENDING_MARKER: &str = ".pending.json";
const UNRESOLVED_MARKER: &str = ".unresolved.json";

/// Default maximum wait for acquiring a vault's cross-process write lock.
pub(crate) const DEFAULT_LOCK_TIMEOUT: Duration = Duration::from_secs(5);

/// Exclusive per-vault write lock backed by an OS file lock (`std::fs::File::try_lock`).
/// Released automatically on drop or if the holding process exits unexpectedly.
pub(crate) struct WriteLock {
    file: fs::File,
    /// The vault write lock, not the log's: vault files may change while it is held.
    vault: bool,
}

impl Drop for WriteLock {
    fn drop(&mut self) {
        if self.vault {
            crate::notes::clear_read_batch();
        }
        let _ = self.file.unlock();
    }
}

/// One file to write (`Some`) or remove (`None`), by vault-relative path.
pub(crate) struct Change {
    pub rel: String,
    pub bytes: Option<Vec<u8>>,
    expected: Option<FileExpectation>,
}

enum FileExpectation {
    Missing,
    Checksum(String),
}

impl Change {
    pub fn write(rel: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Change {
        Change {
            rel: rel.into(),
            bytes: Some(bytes.into()),
            expected: None,
        }
    }

    pub fn delete(rel: impl Into<String>) -> Change {
        Change {
            rel: rel.into(),
            bytes: None,
            expected: None,
        }
    }

    pub fn if_unchanged(mut self, checksum: Option<String>) -> Self {
        self.expected = Some(checksum.map_or(FileExpectation::Missing, FileExpectation::Checksum));
        self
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

#[derive(PartialEq, Eq)]
enum SeedState {
    Untracked,
    Building,
    Ready,
}

enum AppendFailure {
    Reverted(Error),
    Uncertain(Error),
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FailPoint {
    HistoryBackup,
    JournalWrite,
    ApplyChange(usize),
    LogAppend,
    LogPartialAppend,
    LogBeforeSync,
    LogSync,
    LogRepair,
    Rollback,
    RestoreFile(usize),
}

#[cfg(test)]
std::thread_local! {
    static BEFORE_LOG_SYNC: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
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

fn exists(path: &Path) -> Result<bool> {
    path.try_exists().map_err(|e| Error::io(path.display(), e))
}

fn remove_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::io(path.display(), e)),
    }
}

fn relative_path_is_safe(path: &str) -> bool {
    !path.contains(['\\', ':']) && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn validate_pending(op: &str, pending: &PendingOp) -> Result<()> {
    if op != pending.op || !relative_path_is_safe(op) || op.contains('/') {
        return Err(Error::Invalid(
            "journal operation id differs from its directory".into(),
        ));
    }
    let mut paths = HashSet::new();
    for file in &pending.files {
        if !relative_path_is_safe(&file.path)
            || !paths.insert(file.path.to_ascii_lowercase())
            || file.existed != file.before_sha256.is_some()
            || file.deleted == file.after_sha256.is_some()
        {
            return Err(Error::Invalid(format!(
                "invalid journal change for {}",
                file.path
            )));
        }
    }
    Ok(())
}

fn record_unresolved(report: &mut RecoveryReport, marker: &Path, reason: &str) {
    report.skipped_conflicts += 1;
    report
        .warnings
        .push(format!("{}: {reason}", marker.display()));
}

fn require_clean_recovery(report: RecoveryReport) -> Result<()> {
    if report.warnings.is_empty() {
        Ok(())
    } else {
        Err(Error::Conflict(format!(
            "Vault recovery needs attention. Review the affected files and preserve the journal before retrying. {}",
            report.warnings.join("\n")
        )))
    }
}

struct PlannedChange<'a> {
    change: &'a Change,
    meta: FileChange,
    old_bytes: Option<Vec<u8>>,
}

impl Vault {
    /// Acquires the exclusive per-vault OS lock without running recovery (used by recovery itself).
    fn lock_file(&self, rel: &str) -> Result<fs::File> {
        let path = self.path(rel);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| Error::io(dir.display(), e))?;
        }
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| Error::io(path.display(), e))
    }

    fn lock_with_timeout(&self, rel: &str) -> Result<WriteLock> {
        let file = self.lock_file(rel)?;
        let timeout = self.lock_timeout();
        let deadline = Instant::now() + timeout;
        let mut backoff = Duration::from_millis(2);
        loop {
            match file.try_lock() {
                Ok(()) => {
                    let vault = rel == LOCK;
                    if vault {
                        crate::notes::clear_read_batch();
                    }
                    return Ok(WriteLock { file, vault });
                }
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
                    return Err(Error::io(self.path(rel).display(), e));
                }
            }
        }
    }

    fn journal_active(&self) -> Result<bool> {
        exists(&self.path(ACTIVE_JOURNAL))
    }

    fn seed_state(&self) -> Result<SeedState> {
        let path = self.path(SEED_STATE);
        match fs::read(&path) {
            Ok(bytes) if bytes == b"building\n" => Ok(SeedState::Building),
            Ok(bytes) if bytes == b"ready\n" => Ok(SeedState::Ready),
            Ok(_) => Err(Error::Invalid(format!(
                "Invalid seed state in {}.",
                path.display()
            ))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(SeedState::Untracked),
            Err(e) => Err(Error::io(path.display(), e)),
        }
    }

    pub(crate) fn prepare_open(&self) -> Result<()> {
        if self.seed_state()? == SeedState::Ready && !self.journal_active()? {
            return Ok(());
        }
        let lock = self.lock_with_timeout(LOCK)?;
        if self.seed_state()? == SeedState::Untracked || self.journal_active()? {
            require_clean_recovery(self.recover_interrupted_locked(&lock)?)?;
        }
        let seed_state = self.seed_state()?;
        let path = self.path(SEED_STATE);
        if seed_state == SeedState::Ready {
            return Ok(());
        }
        if seed_state == SeedState::Building || !exists(&self.path("profiles"))? {
            atomic_write(&path, b"building\n")?;
            if !self
                .log_entries()?
                .iter()
                .any(|entry| entry.action == "seed" && entry.op.is_some())
            {
                crate::seed::build(self, &lock)?;
            }
        }
        atomic_write(&path, b"ready\n")
    }

    /// Checks the journal on an already open vault before refreshing a live view.
    pub fn check_pending_writes(&self) -> Result<()> {
        if self.journal_active()? {
            self.prepare_open()?;
        }
        Ok(())
    }

    /// Acquires the exclusive per-vault write lock with a bounded wait and recovers any
    /// interrupted prior write before the new operation reads or modifies vault state.
    pub(crate) fn write_lock(&self) -> Result<WriteLock> {
        let lock = self.lock_with_timeout(LOCK)?;
        if self.journal_active()? {
            require_clean_recovery(self.recover_interrupted_locked(&lock)?)?;
        }
        Ok(lock)
    }

    /// Inspects `.inline/history/*/.pending.json` under the vault write lock and safely
    /// recovers any interrupted write operations without overwriting newer work.
    pub fn recover_interrupted(&self) -> Result<RecoveryReport> {
        let lock = self.lock_with_timeout(LOCK)?;
        self.recover_interrupted_locked(&lock)
    }

    fn recover_interrupted_locked(&self, _lock: &WriteLock) -> Result<RecoveryReport> {
        let hist_root = self.path(HISTORY);
        let entries = match fs::read_dir(&hist_root) {
            Ok(entries) => Some(entries),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(Error::io(hist_root.display(), e)),
        };
        let mut pending_dirs = Vec::new();
        let mut report = RecoveryReport::default();
        for entry in entries.into_iter().flatten() {
            let entry = entry.map_err(|e| Error::io(hist_root.display(), e))?;
            let dir = entry.path();
            if !entry
                .file_type()
                .map_err(|e| Error::io(dir.display(), e))?
                .is_dir()
            {
                continue;
            }
            let unresolved = dir.join(UNRESOLVED_MARKER);
            if exists(&unresolved)? {
                record_unresolved(
                    &mut report,
                    &unresolved,
                    "a previous recovery found a conflict",
                );
            }
            let marker = dir.join(PENDING_MARKER);
            if exists(&marker)? {
                pending_dirs.push((entry.file_name().to_string_lossy().into_owned(), marker));
            }
        }
        if !pending_dirs.is_empty() || !report.warnings.is_empty() {
            self.mark_journal_active()?;
        }
        if pending_dirs.is_empty() {
            if report.warnings.is_empty() {
                remove_if_present(&self.path(ACTIVE_JOURNAL))?;
            }
            return Ok(report);
        }
        pending_dirs.sort_by(|a, b| a.0.cmp(&b.0));

        // A complete record that survived an earlier uncertain sync becomes authoritative
        // only after syncing it successfully here. Keep the journal on any I/O failure.
        let log_lock = self.lock_with_timeout(LOG_LOCK)?;
        let log_path = self.path(LOG);
        match fs::OpenOptions::new().write(true).open(&log_path) {
            Ok(file) => file
                .sync_all()
                .map_err(|e| Error::io(log_path.display(), e))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::io(log_path.display(), e)),
        }
        let logged = self.log_entries()?;
        drop(log_lock);

        for (op, marker) in pending_dirs {
            let text = fs::read(&marker).map_err(|e| Error::io(marker.display(), e))?;
            let pending = serde_json::from_slice::<PendingOp>(&text)
                .map_err(|e| Error::Invalid(format!("could not parse marker: {e}")))
                .and_then(|pending| {
                    validate_pending(&op, &pending)?;
                    Ok(pending)
                });
            let outcome = match pending {
                Ok(pending) => {
                    if let Some(entry) = logged
                        .iter()
                        .find(|entry| entry.op.as_ref() == Some(&pending.op))
                    {
                        if entry.action != pending.action || entry.files != pending.files {
                            record_unresolved(
                                &mut report,
                                &marker,
                                "committed log entry differs from the journal",
                            );
                            continue;
                        }
                        self.clear_pending_marker(&marker)?;
                        report.finalized += 1;
                        continue;
                    }
                    // A vault opened by an early build may have an unfinished
                    // seed and only the old per-operation marker.
                    if pending.action == "seed" && self.seed_state()? == SeedState::Untracked {
                        atomic_write(&self.path(SEED_STATE), b"building\n")?;
                    }
                    self.rollback_pending(&pending)
                }
                Err(e) => Err(e),
            };
            match outcome {
                Ok(()) => {
                    self.clear_pending_marker(&marker)?;
                    report.rolled_back += 1;
                }
                Err(e @ (Error::Conflict(_) | Error::Invalid(_))) => {
                    let unresolved = marker.with_file_name(UNRESOLVED_MARKER);
                    if !exists(&unresolved)? {
                        fs::rename(&marker, &unresolved)
                            .map_err(|e| Error::io(marker.display(), e))?;
                    }
                    record_unresolved(&mut report, &unresolved, &e.to_string());
                }
                Err(e) => return Err(e),
            }
        }
        if report.warnings.is_empty() {
            remove_if_present(&self.path(ACTIVE_JOURNAL))?;
        }
        Ok(report)
    }

    fn mark_journal_active(&self) -> Result<()> {
        let path = self.path(ACTIVE_JOURNAL);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(e) => Err(Error::io(path.display(), e)),
        }
    }

    fn clear_pending_marker(&self, marker: &Path) -> Result<()> {
        remove_if_present(marker)?;
        if let Some(dir) = marker.parent() {
            match fs::remove_dir(dir) {
                Ok(()) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::NotFound
                    ) => {}
                Err(e) => return Err(Error::io(dir.display(), e)),
            }
        }
        Ok(())
    }

    fn rollback_pending(&self, pending: &PendingOp) -> Result<()> {
        let mut restores = Vec::new();
        for f in pending.files.iter().rev() {
            let path = self.path(&f.path);
            let current = file_sha256(&path)?;
            if current == f.before_sha256 {
                continue;
            }
            if current != f.after_sha256 {
                return Err(Error::Conflict(format!(
                    "{} contains newer changes",
                    path.display()
                )));
            }
            let backup = if f.existed {
                let hist = self.path(&format!("{HISTORY}/{}/{}", pending.op, f.path));
                let bytes = match fs::read(&hist) {
                    Ok(bytes) => bytes,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        return Err(Error::Conflict(format!(
                            "history backup {} is missing",
                            hist.display()
                        )));
                    }
                    Err(e) => return Err(Error::io(hist.display(), e)),
                };
                if f.before_sha256.as_deref() != Some(sha256_hex(&bytes).as_str()) {
                    return Err(Error::Conflict(format!(
                        "history backup {} has a checksum mismatch",
                        hist.display()
                    )));
                }
                Some(bytes)
            } else {
                None
            };
            restores.push((f, path, backup));
        }
        for (index, (f, path, backup)) in restores.into_iter().enumerate() {
            #[cfg(test)]
            {
                check_fail(FailPoint::Rollback)?;
                check_fail(FailPoint::RestoreFile(index))?;
            }
            let _ = index;
            if file_sha256(&path)? != f.after_sha256 {
                return Err(Error::Conflict(format!(
                    "{} changed during recovery",
                    path.display()
                )));
            }
            match backup {
                Some(bytes) => atomic_write(&path, &bytes)?,
                None => fs::remove_file(&path).map_err(|e| Error::io(path.display(), e))?,
            }
        }
        Ok(())
    }

    pub(crate) fn current_doc_bytes(&self, rel: &str, doc: &crate::Doc) -> Result<String> {
        let path = self.path(rel);
        let raw = fs::read_to_string(&path).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => {
                Error::Conflict(format!("{rel} was removed before the write."))
            }
            _ => Error::io(path.display(), e),
        })?;
        if crate::Doc::parse(&raw).as_ref().ok() != Some(doc) {
            return Err(Error::Conflict(format!("{rel} changed before the write.")));
        }
        Ok(raw)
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
        let mut paths = HashSet::new();
        for c in &changes {
            if !relative_path_is_safe(&c.rel) || !paths.insert(c.rel.to_ascii_lowercase()) {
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
            let old_bytes = match fs::read(&path) {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => return Err(Error::io(path.display(), e)),
            };
            let existed = old_bytes.is_some();
            let before_sha256 = old_bytes.as_deref().map(sha256_hex);
            let changed = match &c.expected {
                Some(FileExpectation::Missing) => existed,
                Some(FileExpectation::Checksum(checksum)) => {
                    before_sha256.as_ref() != Some(checksum)
                }
                None => false,
            };
            if changed {
                return Err(Error::Conflict(format!(
                    "{} changed before the write.",
                    path.display()
                )));
            }
            if c.bytes.is_none() && !existed {
                continue;
            }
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
        self.mark_journal_active()?;
        atomic_write(&marker, &marker_bytes)?;

        // 5. Apply atomic writes / removals. Roll back explicitly on any error.
        for (idx, p) in planned.iter().enumerate() {
            let path = self.path(&p.meta.path);
            let step = file_sha256(&path).and_then(|current| {
                if current != p.meta.before_sha256 {
                    return Err(Error::Conflict(format!(
                        "{} changed before the write.",
                        path.display()
                    )));
                }
                apply_planned_change(idx, &path, p.change.bytes.as_deref())
            });
            if let Err(error) = step {
                return Err(self.rollback_failed_op(&pending, &marker, idx, error));
            }
        }

        // After a synced log line, recovery finalizes this operation instead of rolling it back.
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
        match self.append_log_checked(&entry) {
            Ok(()) => {}
            Err(AppendFailure::Reverted(error)) => {
                return Err(self.rollback_failed_op(&pending, &marker, planned.len(), error));
            }
            Err(AppendFailure::Uncertain(error)) => {
                return Err(Error::Io(format!(
                    "Commit status is uncertain for {op}. The journal is retained for recovery. Reopen the vault before retrying: {error}"
                )));
            }
        }

        self.finish_journal(&marker).map_err(|error| Error::Io(format!(
            "Operation {op} was committed, but its journal cleanup failed. Reopen the vault before retrying: {error}"
        )))?;
        for p in &planned {
            if is_board_file(&p.meta.path)
                && BOARD_WRITES
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                    .is_multiple_of(BOARD_TRIM_EVERY)
            {
                // Best effort: a copy that can't be removed now is removed next time.
                let _ = self.trim_board_history(&p.meta.path, BOARD_HISTORY_KEEP);
            }
        }
        Ok(op)
    }

    /// Removes all but the newest `keep` earlier copies of a board from history. Op ids are
    /// ULIDs, so their folders sort by time. An op still being written is left alone.
    pub(crate) fn trim_board_history(&self, rel: &str, keep: usize) -> Result<usize> {
        let root = self.path(HISTORY);
        let Ok(entries) = fs::read_dir(&root) else {
            return Ok(0);
        };
        let mut ops: Vec<String> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|op| {
                let dir = root.join(op);
                !dir.join(PENDING_MARKER).exists() && dir.join(rel).is_file()
            })
            .collect();
        if ops.len() <= keep {
            return Ok(0);
        }
        ops.sort();
        let old = ops.len() - keep;
        for op in &ops[..old] {
            let dir = root.join(op);
            remove_if_present(&dir.join(rel))?;
            // Then any folders it leaves empty, up to and including the op's own.
            let mut at = dir.join(rel);
            while let Some(parent) = at.parent() {
                if parent.starts_with(&root) && parent != root && fs::remove_dir(parent).is_ok() {
                    at = parent.to_path_buf();
                } else {
                    break;
                }
            }
        }
        Ok(old)
    }

    fn finish_journal(&self, marker: &Path) -> Result<()> {
        self.clear_pending_marker(marker)?;
        remove_if_present(&self.path(ACTIVE_JOURNAL))
    }

    fn rollback_failed_op(
        &self,
        pending: &PendingOp,
        marker: &Path,
        applied: usize,
        orig_err: Error,
    ) -> Error {
        let mut applied_op = pending.clone();
        applied_op.files.truncate(applied);
        match self
            .rollback_pending(&applied_op)
            .and_then(|()| self.finish_journal(marker))
        {
            Ok(()) => orig_err,
            Err(error) => Error::Io(format!(
                "{orig_err}; rollback also failed: {error}. The journal is retained for recovery."
            )),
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

    fn open_log(&self) -> Result<fs::File> {
        let path = self.path(LOG);
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| Error::io(path.display(), e))
    }

    fn append_log_checked(&self, entry: &LogEntry) -> std::result::Result<(), AppendFailure> {
        let prepare = || {
            #[cfg(test)]
            check_fail(FailPoint::LogAppend)?;
            let line = log_line(entry)?;
            let lock = self.lock_with_timeout(LOG_LOCK)?;
            let mut file = self.open_log()?;
            let (length, line) = frame_log_line(&mut file, line).map_err(|e| Error::io(LOG, e))?;
            Ok::<_, Error>((lock, file, length, line))
        };
        let (_lock, mut file, length, line) = prepare().map_err(AppendFailure::Reverted)?;
        #[cfg(test)]
        let fail_repair = check_fail(FailPoint::LogRepair).is_err();
        let append = (|| {
            #[cfg(test)]
            if check_fail(FailPoint::LogPartialAppend).is_err() {
                file.write_all(&line[..line.len() / 2])
                    .map_err(|e| Error::io(LOG, e))?;
                return Err(Error::Io("injected failure at LogPartialAppend".into()));
            }
            file.write_all(&line).map_err(|e| Error::io(LOG, e))?;
            #[cfg(test)]
            {
                if let Some(before_sync) = BEFORE_LOG_SYNC.with(|hook| hook.borrow_mut().take()) {
                    before_sync();
                }
                check_fail(FailPoint::LogBeforeSync)?;
                check_fail(FailPoint::LogSync)?;
                if fail_repair {
                    return Err(Error::Io("injected log sync failure".into()));
                }
            }
            file.sync_all().map_err(|e| Error::io(LOG, e))
        })();
        if let Err(error) = append {
            #[cfg(test)]
            if fail_repair {
                return Err(AppendFailure::Uncertain(Error::Io(format!(
                    "{error}; injected failure repairing the log"
                ))));
            }
            return match file.set_len(length).and_then(|()| file.sync_all()) {
                Ok(()) => Err(AppendFailure::Reverted(error)),
                Err(repair) => Err(AppendFailure::Uncertain(Error::Io(format!(
                    "{error}; log repair failed: {repair}"
                )))),
            };
        }
        Ok(())
    }

    fn append_log_best_effort(&self, entry: &LogEntry) -> Result<()> {
        let lock = self.lock_file(LOG_LOCK)?;
        if lock.try_lock().is_err() {
            return Ok(());
        }
        let mut file = self.open_log()?;
        let (_, line) =
            frame_log_line(&mut file, log_line(entry)?).map_err(|e| Error::io(LOG, e))?;
        file.write_all(&line).map_err(|e| Error::io(LOG, e))
    }

    /// All complete log entries, oldest first. Invalid lines and a torn tail are skipped.
    pub fn log_entries(&self) -> Result<Vec<LogEntry>> {
        let path = self.path(LOG);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(Error::io(path.display(), e)),
        };
        Ok(bytes
            .split_inclusive(|b| *b == b'\n')
            .filter(|line| line.ends_with(b"\n"))
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect())
    }

    /// Restores the previous version of the files an earlier write changed.
    /// `target` is an item id (or a 6+ character prefix) or an op id; with none,
    /// the most recent write that hasn't been undone is undone.
    ///
    /// Validates every affected file before changing anything so a targeted undo
    /// can never silently overwrite newer edits or external modifications.
    pub fn undo(&self, target: Option<&str>) -> Result<crate::UndoResult> {
        let done = self.undo_op(target)?;
        if matches!(
            done.undone_action.as_str(),
            "create_project" | "draft_project"
        ) {
            self.drop_untouched_boards();
        }
        if matches!(done.undone_action.as_str(), "remove" | "discard") {
            self.back_from_declined(&done.items);
        }
        Ok(done)
    }

    /// A list's file without what `entry` did to it, when it was changed since by others too
    /// (`lists.rs`). None when it isn't a list, or when what it was then isn't known.
    fn list_without(
        &self,
        entry: &LogEntry,
        f: &FileChange,
        later: &[LogEntry],
    ) -> Result<Option<Vec<u8>>> {
        if !crate::lists::is_list(&f.path) {
            return Ok(None);
        }
        let copy = |e: &LogEntry, sha: Option<&str>| -> Option<String> {
            let op = e.op.as_deref().filter(|op| relative_path_is_safe(op))?;
            let text = fs::read_to_string(self.path(&format!("{HISTORY}/{op}/{}", f.path))).ok()?;
            (sha == Some(sha256_hex(text.as_bytes()).as_str())).then_some(text)
        };
        // The next change's own copy is what this one left behind.
        let next = later
            .iter()
            .find_map(|e| Some((e, e.files.iter().find(|n| n.path == f.path)?)));
        let Some(after) = next.and_then(|(e, _)| copy(e, f.after_sha256.as_deref())) else {
            return Ok(None);
        };
        let before = match f.existed {
            true => copy(entry, f.before_sha256.as_deref()),
            false => Some(String::new()),
        };
        let now = fs::read_to_string(self.path(&f.path)).ok();
        let (Some(before), Some(now)) = (before, now) else {
            return Ok(None);
        };
        match crate::lists::without(&f.path, &before, &after, &now) {
            Some(Ok(text)) => Ok(Some(text.into_bytes())),
            Some(Err(name)) => Err(Error::Conflict(format!(
                "Can't undo {} ({}): {name} was changed again since. Undo that change first so newer work isn't overwritten.",
                entry.action,
                entry.op.as_deref().unwrap_or("")
            ))),
            None => Ok(None),
        }
    }

    fn undo_op(&self, target: Option<&str>) -> Result<crate::UndoResult> {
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
        // A short id that starts several items' ids is refused, as `get` refuses it, rather
        // than undoing whichever changed last.
        if let Some(w) = want.as_deref().filter(|w| w.len() >= 6) {
            let exact = entries.iter().any(|e| {
                e.op.as_deref().is_some_and(|op| op.eq_ignore_ascii_case(w))
                    || e.items.iter().any(|i| i.eq_ignore_ascii_case(w))
            });
            if !exact {
                let ids: std::collections::BTreeSet<String> = entries
                    .iter()
                    .filter(|e| e.action != "undo")
                    .flat_map(|e| e.items.iter())
                    .map(|i| i.to_ascii_uppercase())
                    .filter(|i| i.starts_with(w))
                    .collect();
                if ids.len() > 1 {
                    return Err(Error::Invalid(format!(
                        "{} items start with {}. Give more of the id.",
                        ids.len(),
                        target.unwrap_or_default().trim()
                    )));
                }
            }
        }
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
        if crate::declined::is_the_user(&entry.agent) {
            self.only_the_user("Undoing what the user did")?;
        }
        let op = entry.op.clone().unwrap_or_default();
        if !relative_path_is_safe(&op)
            || op.contains('/')
            || entry.files.iter().any(|f| !relative_path_is_safe(&f.path))
        {
            return Err(Error::Invalid(
                "Undo record contains an invalid history path.".into(),
            ));
        }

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
            // The later change is only to blame when the file is still as it left it.
            // Otherwise something outside Inline changed it after, and undoing the later
            // change wouldn't help.
            let blame = later.filter(|l| {
                l.files
                    .iter()
                    .rev()
                    .find(|lf| lf.path == f.path)
                    .is_none_or(|lf| {
                        if lf.deleted {
                            cur_hash.is_none()
                        } else {
                            lf.after_sha256.is_none()
                                || lf.after_sha256.as_deref() == cur_hash.as_deref()
                        }
                    })
            });

            if f.deleted {
                if cur_hash.is_some() {
                    return Err(Error::Conflict(match blame {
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
                        // A list only needs the one thing in it to be as this change left it.
                        if let Some(bytes) =
                            self.list_without(entry, f, &entries[entry_idx + 1..])?
                        {
                            changes
                                .push(Change::write(f.path.clone(), bytes).if_unchanged(cur_hash));
                            continue;
                        }
                        return Err(Error::Conflict(match blame {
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
                        return Err(Error::Conflict(match blame {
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
            } else {
                if !f.existed && cur_hash.is_none() && later.is_none() {
                    continue;
                }
                // Old move records only backed up the source, and discard only deleted files.
                let item_remove = entry.action == "remove"
                    && !f.path.ends_with("/profile.md")
                    && f.path
                        .split('/')
                        .any(|part| matches!(part, "rules" | "references" | "memory"));
                let known_deletion = f.existed
                    && (matches!(entry.action.as_str(), "discard" | "move") || item_remove);
                if !known_deletion || cur_hash.is_some() || later.is_some() {
                    return Err(Error::Conflict(format!(
                        "Can't undo {} ({op}): legacy history cannot verify newer work at {}. Keep the current files and review any backup under .inline/history/{op}/ before restoring it to a separate path.",
                        entry.action, f.path
                    )));
                }
            }

            if f.existed {
                let hist = self.path(&format!("{HISTORY}/{op}/{}", f.path));
                let bytes = fs::read(&hist).map_err(|e| {
                    if e.kind() == std::io::ErrorKind::NotFound && is_board_file(&f.path) {
                        return Error::Conflict(format!(
                            "Can't undo {} ({op}): it's older than the last {BOARD_HISTORY_KEEP} changes to this board, and Inline keeps only those.",
                            entry.action
                        ));
                    }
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
                changes.push(Change::write(f.path.clone(), bytes).if_unchanged(cur_hash));
            } else {
                changes.push(Change::delete(f.path.clone()).if_unchanged(cur_hash));
            }
        }

        // Every file it made is gone already: saying "undone" would be a lie while the thing
        // lives on somewhere else.
        if changes.is_empty() {
            return Err(Error::Conflict(format!(
                "There's nothing left of this {} to undo where it was made. If it's still in Inline, it was moved: remove it where it is now.",
                entry.action
            )));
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

fn log_line(entry: &LogEntry) -> Result<Vec<u8>> {
    let mut line = serde_json::to_vec(entry)
        .map_err(|e| Error::Invalid(format!("can't serialize log entry: {e}")))?;
    line.push(b'\n');
    Ok(line)
}

fn frame_log_line(file: &mut fs::File, line: Vec<u8>) -> io::Result<(u64, Vec<u8>)> {
    let length = file.seek(SeekFrom::End(0))?;
    if length == 0 {
        return Ok((length, line));
    }
    file.seek(SeekFrom::End(-1))?;
    let mut tail = [0];
    file.read_exact(&mut tail)?;
    if tail[0] == b'\n' {
        return Ok((length, line));
    }
    // Mark an unterminated record invalid without erasing any existing bytes.
    let mut framed = Vec::with_capacity(2 + line.len());
    framed.extend_from_slice(b"\0\n");
    framed.extend(line);
    Ok((length, framed))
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

fn is_board_file(rel: &str) -> bool {
    rel.starts_with("boards/") && rel.ends_with(".canvas")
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
    fn only_the_vault_lock_drops_a_read_batch() {
        let (_tmp, v) = test_vault();
        let _batch = v.read_batch_with_profiles(&[]);
        assert!(crate::notes::read_batch_items().is_some());

        // A logged read takes the log lock; vault files can't change under it.
        drop(v.lock_with_timeout(LOG_LOCK).unwrap());
        assert!(crate::notes::read_batch_items().is_some());

        drop(v.write_lock().unwrap());
        assert!(crate::notes::read_batch_items().is_none());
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
    fn log_commit_failures_preserve_previous_records_and_visible_files() {
        for fail in [
            FailPoint::LogAppend,
            FailPoint::LogPartialAppend,
            FailPoint::LogBeforeSync,
            FailPoint::LogSync,
        ] {
            let (_tmp, v) = test_vault();
            let note = v
                .add_note(NewNote {
                    body: "Original".into(),
                    ..NewNote::default()
                })
                .unwrap();
            v.log_read("before", Vec::new(), Vec::new(), None);
            let before_log = fs::read(v.path(LOG)).unwrap();
            let before_file = fs::read(&note.path).unwrap();
            if fail != FailPoint::LogAppend && fail != FailPoint::LogPartialAppend {
                let reader = v.clone();
                BEFORE_LOG_SYNC.with(|hook| {
                    *hook.borrow_mut() = Some(Box::new(move || {
                        std::thread::spawn(move || reader.log_read("during", vec![], vec![], None))
                            .join()
                            .unwrap();
                    }))
                });
            }
            set_fail_once(Some(fail));
            assert!(v.append_note(&note.id, "Failed change", None).is_err());
            assert_eq!(fs::read(&note.path).unwrap(), before_file);
            assert_eq!(fs::read(v.path(LOG)).unwrap(), before_log);
            assert!(!v.journal_active().unwrap());
            v.log_read("after", vec![], vec![], None);
            assert_eq!(v.log_entries().unwrap().last().unwrap().action, "after");
        }
    }

    #[test]
    fn uncertain_sync_recovers_complete_log_without_double_applying() {
        let (_tmp, v) = test_vault();
        let note = v
            .add_note(NewNote {
                body: "Original".into(),
                ..NewNote::default()
            })
            .unwrap();
        set_fail_once(Some(FailPoint::LogRepair));
        let error = v.append_note(&note.id, "Survived sync", None).unwrap_err();
        assert!(error.to_string().contains("uncertain"));
        assert!(v.journal_active().unwrap());
        for _ in 0..2 {
            let opened = Vault::open(v.root()).unwrap();
            assert_eq!(
                opened
                    .find_note(&note.id)
                    .unwrap()
                    .body()
                    .matches("Survived sync")
                    .count(),
                1
            );
            assert_eq!(
                opened
                    .log_entries()
                    .unwrap()
                    .iter()
                    .filter(|entry| entry.action == "append_note")
                    .count(),
                1
            );
            assert!(!opened.journal_active().unwrap());
        }
    }

    #[test]
    fn rollback_and_later_writes_refuse_newer_external_work() {
        let (_tmp, v) = test_vault();
        let note = v
            .add_note(NewNote {
                body: "Original".into(),
                ..NewNote::default()
            })
            .unwrap();
        let path = note.path.clone();
        BEFORE_LOG_SYNC.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                fs::write(path, "External edit").unwrap();
            }))
        });
        set_fail_once(Some(FailPoint::LogBeforeSync));
        let err = v.append_note(&note.id, "Failed draft", None).unwrap_err();
        assert!(err.to_string().contains("newer changes"));
        for _ in 0..2 {
            let Err(error) = Vault::open(v.root()) else {
                panic!("accepted unresolved vault");
            };
            assert!(error.to_string().contains("recovery needs attention"));
            assert!(matches!(
                v.add_note(NewNote {
                    body: "Other write".into(),
                    ..NewNote::default()
                }),
                Err(Error::Conflict(_))
            ));
        }
        assert_eq!(fs::read_to_string(note.path).unwrap(), "External edit");
    }

    #[test]
    fn damaged_backups_are_preserved_and_interrupted_recovery_resumes_on_open() {
        for damage in [Some("missing"), Some("wrong checksum"), None] {
            let (_tmp, v) = test_vault();
            let original = b"Original bytes";
            let edited = b"Partial change";
            let op = new_id();
            let history = v.path(&format!("{HISTORY}/{op}"));
            let marker = history.join(PENDING_MARKER);
            let files: Vec<_> = ["notes/test-one.md", "notes/test-two.md"]
                .into_iter()
                .map(|rel| {
                    atomic_write(&v.path(rel), edited).unwrap();
                    atomic_write(&history.join(rel), original).unwrap();
                    FileChange {
                        path: rel.into(),
                        existed: true,
                        before_sha256: Some(sha256_hex(original)),
                        after_sha256: Some(sha256_hex(edited)),
                        deleted: false,
                    }
                })
                .collect();
            let pending = PendingOp {
                op,
                action: "test".into(),
                time: now_rfc3339(),
                files,
            };
            v.mark_journal_active().unwrap();
            atomic_write(&marker, &serde_json::to_vec(&pending).unwrap()).unwrap();
            let first_backup = history.join(&pending.files[0].path);
            match damage {
                Some("missing") => fs::remove_file(first_backup).unwrap(),
                Some(reason) => fs::write(first_backup, reason).unwrap(),
                None => set_fail_once(Some(FailPoint::RestoreFile(1))),
            }
            assert!(Vault::open(v.root()).is_err());
            if damage.is_some() {
                assert!(history.join(UNRESOLVED_MARKER).is_file());
                assert!(Vault::open(v.root()).is_err());
                assert_eq!(fs::read(v.path(&pending.files[1].path)).unwrap(), edited);
            } else {
                assert!(marker.is_file());
                assert_eq!(fs::read(v.path(&pending.files[1].path)).unwrap(), original);
                for _ in 0..2 {
                    Vault::open(v.root()).unwrap();
                    assert!(!marker.exists());
                    assert_eq!(fs::read(v.path(&pending.files[0].path)).unwrap(), original);
                }
            }
        }
    }

    #[test]
    fn torn_log_tail_cannot_eat_later_entries() {
        let (_tmp, v) = test_vault();
        let path = v.path(LOG);
        v.log_read("before", vec![], vec![], None);
        let first = fs::read(&path).unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"{\"torn\": \"\xe2\x80")
            .unwrap();
        v.log_read("after", vec![], vec![], None);
        v.add_note(NewNote {
            body: "Change after a torn log".into(),
            ..NewNote::default()
        })
        .unwrap();
        assert!(fs::read(&path).unwrap().starts_with(&first));
        let actions: Vec<_> = v
            .log_entries()
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect();
        assert_eq!(actions, ["seed", "before", "after", "add_note"]);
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
        fs::create_dir_all(tmp.path().join("profiles/ui/references")).unwrap();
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
        let lock = v.lock_with_timeout(LOCK).unwrap();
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

        set_fail_once(Some(FailPoint::Rollback));
        let err = v.rollback_failed_op(&pending, &marker, 1, Error::Io("disk full".into()));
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
