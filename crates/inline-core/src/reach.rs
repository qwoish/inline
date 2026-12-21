//! Whether a folder is there, without waiting long for a network share that's off. Windows
//! takes about 8 seconds to say one isn't answering, and a window that waits for that looks
//! frozen. The desktop app sets a patience; `inl` waits for the real answer.

use std::collections::HashMap;
use std::path::{Component, Path, Prefix};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

/// 0: wait as long as Windows does.
static PATIENCE_MS: AtomicU64 = AtomicU64::new(0);
/// How long a share that didn't answer counts as not there before it's tried again.
const AGAIN_AFTER: Duration = Duration::from_secs(30);
/// Shares that didn't answer in time, and when.
static SILENT: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Mutex::default);

/// From now on, a folder on a share that takes longer than this counts as not there.
pub fn set_share_patience(d: Duration) {
    PATIENCE_MS.store(d.as_millis() as u64, Ordering::Relaxed);
}

pub(crate) fn folder_there(path: &Path) -> bool {
    let patience = PATIENCE_MS.load(Ordering::Relaxed);
    match share_of(path) {
        Some(share) if patience > 0 => soon(share, Duration::from_millis(patience), {
            let path = path.to_path_buf();
            move || path.is_dir()
        }),
        _ => path.is_dir(),
    }
}

/// The share or network drive a path is on; None for this machine's own disks.
fn share_of(path: &Path) -> Option<String> {
    let Some(Component::Prefix(p)) = path.components().next() else {
        return None;
    };
    match p.kind() {
        Prefix::UNC(host, share) | Prefix::VerbatimUNC(host, share) => Some(format!(
            "{}/{}",
            host.to_string_lossy().to_lowercase(),
            share.to_string_lossy().to_lowercase()
        )),
        Prefix::Disk(d) | Prefix::VerbatimDisk(d) if is_network_drive(d) => {
            Some(char::from(d).to_ascii_lowercase().to_string())
        }
        _ => None,
    }
}

#[cfg(windows)]
fn is_network_drive(letter: u8) -> bool {
    const DRIVE_REMOTE: u32 = 4;
    let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: a NUL-ended drive root. It's looked up here, not on the network.
    unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) == DRIVE_REMOTE }
}

#[cfg(not(windows))]
fn is_network_drive(_: u8) -> bool {
    false
}

/// The answer if it comes in time. A share that was silent isn't asked again for a while,
/// so a page with many folders on it waits once.
fn soon(share: String, patience: Duration, look: impl FnOnce() -> bool + Send + 'static) -> bool {
    let silent = || SILENT.lock().unwrap_or_else(PoisonError::into_inner);
    if silent()
        .get(&share)
        .is_some_and(|t| t.elapsed() < AGAIN_AFTER)
    {
        return false;
    }
    let (tx, rx) = mpsc::channel();
    let late = share.clone();
    let started = std::thread::Builder::new()
        .name("share".into())
        .spawn(move || {
            let there = look();
            if tx.send(there).is_err() && there {
                // It was only slow, such as a drive waking up. Next time it's asked again.
                SILENT
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&late);
            }
        });
    if started.is_err() {
        return false;
    }
    match rx.recv_timeout(patience) {
        Ok(there) => {
            silent().remove(&share);
            there
        }
        Err(_) => {
            silent().insert(share, Instant::now());
            drop(rx);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_share_is_waited_for_once() {
        let slow = || {
            std::thread::sleep(Duration::from_millis(400));
            true
        };
        let t = Instant::now();
        assert!(!soon("off/x".into(), Duration::from_millis(40), slow));
        assert!(!soon("off/x".into(), Duration::from_millis(40), || true));
        assert!(t.elapsed() < Duration::from_millis(300));
        assert!(soon("on/x".into(), Duration::from_secs(5), || true));
        assert!(!soon("on/x".into(), Duration::from_secs(5), || false));
    }

    #[cfg(windows)]
    #[test]
    fn only_folders_on_a_network_are_hurried() {
        assert_eq!(
            share_of(Path::new(r"\\NAS\Work\a\b")).as_deref(),
            Some("nas/work")
        );
        assert_eq!(
            share_of(Path::new(r"\\?\UNC\nas\work\a")).as_deref(),
            Some("nas/work")
        );
        assert_eq!(share_of(Path::new(r"C:\Users")), None);
        assert_eq!(share_of(Path::new("relative")), None);
        assert!(folder_there(&std::env::temp_dir()));
    }
}
