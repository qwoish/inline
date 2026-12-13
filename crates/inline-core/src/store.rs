//! Writes, history, the log and undo.
//!
//! Every write: secret check → previous version into `.inline/history/<op>/` →
//! atomic write → one line in `.inline/log.jsonl`.

use std::fs;
use std::io::Write;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::util::{atomic_write, new_id, now_rfc3339};
use crate::{Error, Result, Vault};

const LOG: &str = ".inline/log.jsonl";
const HISTORY: &str = ".inline/history";
const LOCK: &str = ".inline/write.lock";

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

impl Vault {
    /// Acquires the exclusive per-vault write lock with a bounded wait.
    /// Protects the full read-modify-write sequence across processes and threads.
    pub(crate) fn write_lock(&self) -> Result<WriteLock> {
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
        // 1. Secret check on everything that is text.
        for c in &changes {
            if let Some(bytes) = &c.bytes
                && let Ok(text) = std::str::from_utf8(bytes)
                && let Some(kind) = crate::secrets::find(text)
            {
                return Err(Error::Secret(kind));
            }
        }
        let op = new_id();
        let mut files: Vec<FileChange> = Vec::new();
        if let Err(e) = self.apply_changes(&op, &changes, &mut files) {
            // Put back what this op already changed, so a failed write leaves nothing half done.
            for f in files.iter().rev() {
                let path = self.path(&f.path);
                if f.existed {
                    let hist = self.path(&format!("{HISTORY}/{op}/{}", f.path));
                    let _ = fs::copy(&hist, &path);
                } else {
                    let _ = fs::remove_file(&path);
                }
            }
            return Err(e);
        }
        // 4. The log line.
        self.append_log(&LogEntry {
            time: now_rfc3339(),
            agent: self.agent().to_string(),
            action: action.to_string(),
            op: Some(op.clone()),
            profiles,
            items,
            files,
            undoes,
            query: None,
        });
        Ok(op)
    }

    fn apply_changes(
        &self,
        op: &str,
        changes: &[Change],
        files: &mut Vec<FileChange>,
    ) -> Result<()> {
        for c in changes {
            if c.rel.split('/').any(|p| p == ".." || p.is_empty()) {
                return Err(Error::Invalid(format!("bad path {}", c.rel)));
            }
            let path = self.path(&c.rel);
            let existed = path.is_file();
            if c.bytes.is_none() && !existed {
                continue;
            }
            // 2. The previous version goes into history.
            if existed {
                let hist = self.path(&format!("{HISTORY}/{op}/{}", c.rel));
                if let Some(dir) = hist.parent() {
                    fs::create_dir_all(dir).map_err(|e| Error::io(dir.display(), e))?;
                }
                fs::copy(&path, &hist).map_err(|e| Error::io(path.display(), e))?;
            }
            // 3. Atomic write, or removal.
            let done = match &c.bytes {
                Some(bytes) => atomic_write(&path, bytes),
                None => fs::remove_file(&path).map_err(|e| Error::io(path.display(), e)),
            };
            if existed || done.is_ok() {
                files.push(FileChange {
                    path: c.rel.clone(),
                    existed,
                });
            }
            done?;
        }
        Ok(())
    }

    /// Logs a read (start, load_profile, search, get). Never fails the caller.
    pub(crate) fn log_read(
        &self,
        action: &str,
        profiles: Vec<String>,
        items: Vec<String>,
        query: Option<String>,
    ) {
        self.append_log(&LogEntry {
            time: now_rfc3339(),
            agent: self.agent().to_string(),
            action: action.to_string(),
            profiles,
            items,
            query,
            ..LogEntry::default()
        });
    }

    fn append_log(&self, entry: &LogEntry) {
        let path = self.path(LOG);
        let Ok(mut line) = serde_json::to_string(entry) else {
            return;
        };
        line.push('\n');
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = f.write_all(line.as_bytes());
        }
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
        let pick = entries.iter().rev().find(|e| {
            let Some(op) = e.op.as_deref() else {
                return false;
            };
            if e.files.is_empty() || undone.contains(&op) {
                return false;
            }
            match &want {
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
            }
        });
        let Some(entry) = pick else {
            return Err(Error::NotFound(match target {
                Some(t) => format!("No change to {t} that can be undone."),
                None => "Nothing to undo.".into(),
            }));
        };
        let op = entry.op.clone().unwrap_or_default();
        let mut changes = Vec::new();
        for f in entry.files.iter().rev() {
            if f.existed {
                let hist = self.path(&format!("{HISTORY}/{op}/{}", f.path));
                let bytes = fs::read(&hist).map_err(|e| Error::io(hist.display(), e))?;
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
