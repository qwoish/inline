//! What happened when Inline stopped unexpectedly.
//!
//! The app's panic hook calls [`record`], which adds what happened to `crash.log` in the
//! cache and leaves a mark. The next start calls [`take_unseen`], which removes the mark and
//! returns the log once, so Inline says so a single time. The log is kept short: when it
//! grows past [`MAX_LOG_BYTES`] only its newest part is kept.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const CRASH_LOG: &str = "crash.log";
const UNSEEN: &str = "crash.unseen";
pub const MAX_LOG_BYTES: usize = 256 * 1024;

/// Adds one report to `dir\crash.log`. `stopped` says Inline itself stopped, so the next
/// start should say so; a contained plugin panic is logged without that. Never panics: it
/// runs inside a panic.
pub fn record(dir: &Path, version: &str, what: &str, now_secs: u64, stopped: bool) {
    let _ = fs::create_dir_all(dir);
    let log = dir.join(CRASH_LOG);
    let entry = format!(
        "--- {} · Inline {version} · {} {}\n{}\n\n",
        crate::util::rfc3339(now_secs),
        std::env::consts::OS,
        std::env::consts::ARCH,
        what.trim_end()
    );
    let old = fs::read(&log).unwrap_or_default();
    let mut text = old;
    text.extend_from_slice(entry.as_bytes());
    if text.len() > MAX_LOG_BYTES {
        let cut = text.len() - MAX_LOG_BYTES;
        // Start at a report, not in the middle of one.
        let from = find(&text[cut..], b"--- ").map_or(cut, |i| cut + i);
        text.drain(..from);
    }
    if let Ok(mut f) = fs::File::create(&log) {
        let _ = f.write_all(&text);
        let _ = f.sync_all();
    }
    if stopped {
        let _ = fs::write(dir.join(UNSEEN), b"");
    }
}

/// The crash log, once, if Inline stopped unexpectedly since this was last asked.
pub fn take_unseen(dir: &Path) -> Option<PathBuf> {
    let mark = dir.join(UNSEEN);
    if !mark.exists() {
        return None;
    }
    let _ = fs::remove_file(&mark);
    let log = dir.join(CRASH_LOG);
    log.exists().then_some(log)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir()
            .join("inline-crash-test")
            .join(format!("{name} Åsa {}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_crash_is_said_once_at_the_next_start() {
        let d = dir("once");
        assert_eq!(take_unseen(&d), None);
        record(&d, "0.11.0", "a plugin panicked", 1, false);
        assert_eq!(take_unseen(&d), None);
        record(
            &d,
            "0.11.0",
            "panicked at main_window.rs:10: oh no",
            1_766_327_405,
            true,
        );
        let log = take_unseen(&d).expect("said");
        let text = fs::read_to_string(&log).expect("log");
        assert!(text.contains("Inline 0.11.0"), "{text}");
        assert!(text.contains("2025-12-21T14:30:05Z"), "{text}");
        assert!(text.contains("oh no"), "{text}");
        assert_eq!(take_unseen(&d), None);
    }

    #[test]
    fn the_log_keeps_only_its_newest_reports() {
        let d = dir("short");
        let big = "x".repeat(40 * 1024);
        for i in 0..20 {
            record(&d, "0.11.0", &format!("report {i}\n{big}"), i, true);
        }
        let text = fs::read_to_string(d.join(CRASH_LOG)).expect("log");
        assert!(text.len() <= MAX_LOG_BYTES);
        assert!(text.starts_with("--- "));
        assert!(text.contains("report 19"));
        assert!(!text.contains("report 0\n"));
    }
}
