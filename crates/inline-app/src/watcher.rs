//! Live vault folder watcher: watches the vault with a short debounce so rules,
//! projects and requests for review added by agents or `inl` appear in the open window.
//! Inline's own bookkeeping under `.inline/` is ignored.

use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::hotkey_tray::AppEvent;

pub struct VaultWatcher {
    _stop_tx: mpsc::Sender<()>,
}

impl VaultWatcher {
    pub fn spawn(vault_root: PathBuf, event_tx: async_channel::Sender<AppEvent>) -> Self {
        let (stop_tx, stop_rx) = mpsc::channel::<()>();

        thread::spawn(move || {
            let (raw_tx, raw_rx) = mpsc::channel::<notify::Result<Event>>();
            let Ok(mut watcher) = RecommendedWatcher::new(
                move |res| {
                    let _ = raw_tx.send(res);
                },
                notify::Config::default(),
            ) else {
                return;
            };

            let own = vault_root.join(".inline");
            if watcher
                .watch(&vault_root, RecursiveMode::Recursive)
                .is_err()
            {
                return;
            }

            let mut pending: Option<Instant> = None;
            let debounce = Duration::from_millis(120);

            loop {
                if stop_rx.try_recv().is_ok() {
                    break;
                }
                match raw_rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(Ok(ev)) => {
                        if is_relevant(&ev.kind) && ev.paths.iter().any(|p| !p.starts_with(&own)) {
                            pending = Some(Instant::now());
                        }
                    }
                    Ok(Err(_)) => {}
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                if let Some(since) = pending
                    && since.elapsed() >= debounce
                {
                    pending = None;
                    let _ = event_tx.send_blocking(AppEvent::VaultChanged);
                }
            }
        });

        Self { _stop_tx: stop_tx }
    }
}

fn is_relevant(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
    )
}
