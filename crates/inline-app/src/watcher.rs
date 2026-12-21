//! Live vault folder watcher: watches the vault with a short debounce so rules,
//! projects and requests for review added by agents or `inl` appear in the open window.
//! Inline's own bookkeeping under `.inline/` is ignored. `activity/` (messages and previews)
//! never reloads the vault: it sends its own, lighter event, so
//! only messages and previews are read again.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use notify::event::ModifyKind;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::hotkey_tray::AppEvent;

/// Errors closer together than this count as one burst.
const ERROR_QUIET: Duration = Duration::from_secs(5);
/// Listening files beat every 30 seconds each; the app hears of them at most this often.
const LISTEN_QUIET: Duration = Duration::from_secs(5);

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
            let activity = vault_root.join(inline_core::ACTIVITY_DIR);
            if watcher
                .watch(&vault_root, RecursiveMode::Recursive)
                .is_err()
            {
                return;
            }

            let mut pending: Option<Instant> = None;
            let mut activity_pending: Option<Instant> = None;
            let mut said_listening: Option<Instant> = None;
            let mut listening_held = false;
            let listening = activity.join("listening");
            let mut last_error: Option<Instant> = None;
            let debounce = Duration::from_millis(120);

            loop {
                if stop_rx.try_recv().is_ok() {
                    break;
                }
                // Wake often only while a change waits for its debounce.
                if said_listening.is_some_and(|at| at.elapsed() >= LISTEN_QUIET) {
                    said_listening = None;
                    if std::mem::take(&mut listening_held) {
                        activity_pending = Some(Instant::now());
                    }
                }
                let wait = if pending.is_some() || activity_pending.is_some() || listening_held {
                    Duration::from_millis(50)
                } else {
                    Duration::from_secs(1)
                };
                match raw_rx.recv_timeout(wait) {
                    Ok(Ok(ev)) => {
                        if is_relevant(&ev, &own) {
                            if !only_under(&ev, &activity) {
                                pending = Some(Instant::now());
                            } else if !only_under(&ev, &listening) || said_listening.is_none() {
                                // Messages and previews: only they are read again. A
                                // listening file's beat says so at most every few seconds.
                                activity_pending = Some(Instant::now());
                            } else {
                                // Held back, not lost: a wait that ended must still show.
                                listening_held = true;
                            }
                        }
                    }
                    // A watcher error may mean lost events: reload to be sure, once per
                    // burst, so an error that keeps repeating can't keep reloading.
                    Ok(Err(_)) => {
                        let now = Instant::now();
                        if last_error.is_none_or(|at| now.duration_since(at) >= ERROR_QUIET) {
                            pending = Some(now);
                        }
                        last_error = Some(now);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                if let Some(since) = pending
                    && since.elapsed() >= debounce
                {
                    pending = None;
                    let _ = event_tx.send_blocking(AppEvent::VaultChanged);
                }
                if let Some(since) = activity_pending
                    && since.elapsed() >= debounce
                {
                    activity_pending = None;
                    said_listening = Some(Instant::now());
                    let _ = event_tx.send_blocking(AppEvent::ActivityChanged);
                }
            }
        });

        Self { _stop_tx: stop_tx }
    }
}

/// A change to vault content outside `.inline/`, or lost events. Reading a folder can update its access
/// time, which Windows reports as a plain modify of the folder: that is not a change. Real
/// changes inside a folder also arrive for the files themselves, and renames of a folder
/// keep their own kind.
fn is_relevant(ev: &Event, own: &Path) -> bool {
    // The system dropped events (its buffer overflowed): anything may have changed.
    if ev.need_rescan() {
        return true;
    }
    let content = match ev.kind {
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_)) => {
            true
        }
        EventKind::Modify(_) => ev.paths.iter().any(|p| !p.is_dir()),
        _ => false,
    };
    content && ev.paths.iter().any(|p| !p.starts_with(own))
}

/// Every path of the event is inside `dir`, and no events were lost.
fn only_under(ev: &Event, dir: &Path) -> bool {
    !ev.need_rescan() && !ev.paths.is_empty() && ev.paths.iter().all(|p| p.starts_with(dir))
}

#[cfg(test)]
mod tests {
    use notify::event::{CreateKind, DataChange, RenameMode};

    use super::*;

    #[test]
    fn folder_reads_are_not_vault_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let own = root.join(".inline");
        let rules = root.join("profiles/ui/rules");
        std::fs::create_dir_all(&rules).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        let rule = rules.join("calm.md");
        std::fs::write(&rule, "Keep it calm.\n").unwrap();
        let event = |kind, path: &Path| Event::new(kind).add_path(path.to_path_buf());

        // Windows reports a folder's access-time update as a plain modify of the folder.
        assert!(!is_relevant(
            &event(EventKind::Modify(ModifyKind::Any), &rules),
            &own
        ));
        assert!(is_relevant(
            &event(EventKind::Modify(ModifyKind::Any), &rule),
            &own
        ));
        assert!(is_relevant(
            &event(EventKind::Modify(ModifyKind::Data(DataChange::Any)), &rule),
            &own
        ));
        assert!(is_relevant(
            &event(EventKind::Modify(ModifyKind::Name(RenameMode::To)), &rules),
            &own
        ));
        assert!(is_relevant(
            &event(EventKind::Create(CreateKind::Any), &rules),
            &own
        ));
        // A deleted file no longer exists, so it can't be mistaken for a folder.
        assert!(is_relevant(
            &event(EventKind::Modify(ModifyKind::Any), &rules.join("gone.md")),
            &own
        ));
        assert!(!is_relevant(
            &event(EventKind::Modify(ModifyKind::Any), &own.join("log.jsonl")),
            &own
        ));
        // Lost events always reload.
        assert!(is_relevant(
            &Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan),
            &own
        ));
    }

    #[test]
    fn messages_and_previews_never_reload_the_vault() {
        let root = Path::new("C:/vault");
        let activity = root.join("activity");
        let msg = Event::new(EventKind::Create(CreateKind::File))
            .add_path(activity.join("messages/01ABC.md"));
        assert!(only_under(&msg, &activity));
        let note = Event::new(EventKind::Create(CreateKind::File))
            .add_path(activity.join("messages/01ABC.md"))
            .add_path(root.join("notes/a.md"));
        assert!(!only_under(&note, &activity));
        assert!(!only_under(
            &Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan),
            &activity
        ));
    }
}
