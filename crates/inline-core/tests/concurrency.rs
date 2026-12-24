//! Priority 1: Cross-process and multi-threaded write coordination tests.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::process::{Command, Stdio};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

use inline_core::{AddRule, Error, Level, NewNote, NoteFilter, Vault};

fn open_vault(path: &std::path::Path) -> Vault {
    Vault::open(path).unwrap().with_agent("worker")
}

#[test]
fn simultaneous_appends_to_same_note_retain_every_entry() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let v = open_vault(&root);
    let note = v
        .add_note(NewNote {
            title: Some("Shared log".into()),
            body: "Initial body.".into(),
            ..NewNote::default()
        })
        .unwrap();

    // Repeat several rounds with a barrier to force tight contention.
    let rounds = 3;
    let workers = 8;
    for round in 0..rounds {
        let barrier = Arc::new(Barrier::new(workers));
        let mut handles = Vec::new();
        for w in 0..workers {
            let root = root.clone();
            let id = note.id.clone();
            let barrier = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                let vault = Vault::open(&root).unwrap().with_agent(format!("agent-{w}"));
                barrier.wait();
                vault
                    .append_note(&id, &format!("round-{round}-worker-{w}-payload"), None)
                    .unwrap();
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
    }

    let final_note = v.find_note(&note.id).unwrap();
    for round in 0..rounds {
        for w in 0..workers {
            let needle = format!("round-{round}-worker-{w}-payload");
            assert!(
                final_note.body().contains(&needle),
                "lost concurrent append: {needle}"
            );
        }
    }
    assert_eq!(v.note_parts(&final_note).len(), 1 + rounds * workers);

    // Existing history and undo keep working after concurrent writes.
    v.undo(None).unwrap();
    let after_undo = v.find_note(&note.id).unwrap();
    assert_eq!(v.note_parts(&after_undo).len(), rounds * workers);
}

#[test]
fn simultaneous_creations_with_identical_titles_allocate_distinct_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let v = open_vault(&root);

    let workers = 8;
    let barrier = Arc::new(Barrier::new(workers));
    let mut handles = Vec::new();
    for w in 0..workers {
        let root = root.clone();
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let vault = Vault::open(&root).unwrap().with_agent(format!("agent-{w}"));
            barrier.wait();
            let n = vault
                .add_note(NewNote {
                    title: Some("Identical Title".into()),
                    body: format!("Note body from worker {w}."),
                    ..NewNote::default()
                })
                .unwrap();
            let r = vault
                .add_rule(AddRule {
                    profile: "ui".into(),
                    level: Level::Prefer,
                    // The same file name for every worker (the name stops after "check"),
                    // with words of its own, since the same rule twice is refused.
                    text: format!("Identical rule text for the collision check, worker {w}."),
                    why: Some(format!("Reason from worker {w}")),
                    user_said: Some(format!("User said from worker {w}")),
                    screenshot: None,
                })
                .unwrap();
            (n, r)
        }));
    }

    let mut note_paths = HashSet::new();
    let mut rule_paths = HashSet::new();
    for h in handles {
        let (n, r) = h.join().unwrap();
        assert!(
            note_paths.insert(n.path.clone()),
            "duplicate note path: {}",
            n.path
        );
        assert!(
            rule_paths.insert(r.path.clone()),
            "duplicate rule path: {}",
            r.path
        );
    }

    // The user's list: the agents' own notes are private.
    let notes = v.clone().with_agent("app").note_list(NoteFilter::All);
    assert_eq!(notes.len(), workers);
    for w in 0..workers {
        let expected = format!("Note body from worker {w}.");
        assert!(
            v.notes().0.iter().any(|n| n.body().contains(&expected)),
            "missing created note for worker {w}"
        );
    }

    let ui = v.load("ui").unwrap();
    for w in 0..workers {
        let expected = format!("User said from worker {w}");
        assert!(
            ui.rules
                .iter()
                .any(|r| r.doc.get_str("user_said").as_deref() == Some(expected.as_str())),
            "missing created rule for worker {w}"
        );
    }
}

#[test]
fn concurrent_changes_to_same_profile_and_initial_seed_stay_consistent() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();

    // Race initial Vault::open / seeding from 6 threads simultaneously.
    let seed_workers = 6;
    let seed_barrier = Arc::new(Barrier::new(seed_workers));
    let mut seed_handles = Vec::new();
    for _ in 0..seed_workers {
        let root = root.clone();
        let barrier = Arc::clone(&seed_barrier);
        seed_handles.push(thread::spawn(move || {
            barrier.wait();
            Vault::open(&root).unwrap();
        }));
    }
    for h in seed_handles {
        h.join().unwrap();
    }

    let v = open_vault(&root);
    let seed_ops: Vec<_> = v
        .log_entries()
        .unwrap()
        .into_iter()
        .filter(|e| e.action == "seed")
        .collect();
    assert_eq!(seed_ops.len(), 1, "vault must be seeded exactly once");

    // Now run concurrent mutations touching the same profile (`ui`): links on profile.md,
    // new rules, new memories, and new references.
    let workers = 6;
    let barrier = Arc::new(Barrier::new(workers));
    let mut handles = Vec::new();
    for w in 0..workers {
        let root = root.clone();
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let vault = Vault::open(&root).unwrap().with_agent(format!("w-{w}"));
            barrier.wait();
            vault
                .add_link(
                    "profile:ui",
                    &format!("url:https://example.com/item-{w}"),
                    Some(&format!("why-{w}")),
                )
                .unwrap();
            vault
                .save_memory("ui", &format!("Concurrent memory {w}"), None)
                .unwrap();
        }));
    }
    for h in handles {
        h.join().unwrap();
    }

    let links = v.link_list("profile:ui").unwrap();
    for w in 0..workers {
        let target = format!("url:https://example.com/item-{w}");
        assert!(
            links.links.iter().any(|l| l.to.to_string() == target),
            "lost concurrent link {target}"
        );
    }
    let ui = v.load("ui").unwrap();
    for w in 0..workers {
        let title = format!("Concurrent memory {w}");
        assert!(
            ui.memory.iter().any(|m| m.title() == title),
            "lost concurrent memory {title}"
        );
    }
}

#[test]
fn unrelated_vaults_do_not_block_each_other_and_busy_lock_times_out() {
    let tmp_a = tempfile::tempdir().unwrap();
    let tmp_b = tempfile::tempdir().unwrap();
    let va = open_vault(tmp_a.path()).with_lock_timeout(Duration::from_millis(120));
    let vb = open_vault(tmp_b.path()).with_lock_timeout(Duration::from_millis(120));

    // Hold Vault A's OS write lock explicitly.
    let lock_path = tmp_a.path().join(".inline").join("write.lock");
    let held = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .unwrap();
    held.try_lock().unwrap();

    // Vault B writes immediately without being blocked by Vault A's lock.
    let t0 = Instant::now();
    vb.add_note(NewNote {
        title: Some("Independent Vault B".into()),
        body: "Should write freely.".into(),
        ..NewNote::default()
    })
    .unwrap();
    assert!(
        t0.elapsed() < Duration::from_secs(2),
        "unrelated vault should not wait on vault A"
    );

    // Vault A returns an actionable Busy error after bounded wait.
    let t1 = Instant::now();
    let err = va
        .add_note(NewNote {
            title: Some("Blocked Vault A".into()),
            body: "Should time out.".into(),
            ..NewNote::default()
        })
        .unwrap_err();
    assert!(
        matches!(err, Error::Busy(_)),
        "expected Error::Busy, got {err:?}"
    );
    assert!(t1.elapsed() >= Duration::from_millis(100));
    assert!(t1.elapsed() < Duration::from_secs(2));

    // Releasing the lock lets Vault A write immediately.
    held.unlock().unwrap();
    drop(held);
    va.add_note(NewNote {
        title: Some("Unblocked Vault A".into()),
        body: "Now succeeds.".into(),
        ..NewNote::default()
    })
    .unwrap();
}

#[test]
fn lock_recovers_immediately_after_holder_process_is_killed() {
    let tmp = tempfile::tempdir().unwrap();
    let v = open_vault(tmp.path()).with_lock_timeout(Duration::from_millis(150));
    let lock_path = tmp.path().join(".inline").join("write.lock");
    let ready_path = tmp.path().join("holder-ready");

    // Spawn an independent OS process (PowerShell) that acquires an exclusive FileStream lock
    // on `.inline/write.lock`, writes a ready file, and sleeps until we kill it.
    let script = format!(
        "$fs = [System.IO.File]::Open('{}', [System.IO.FileMode]::OpenOrCreate, [System.IO.FileAccess]::ReadWrite, [System.IO.FileShare]::ReadWrite); \
         $fs.Lock(0, [Int64]::MaxValue); \
         [System.IO.File]::WriteAllText('{}', 'locked'); \
         Start-Sleep -Seconds 30",
        lock_path.display().to_string().replace('\'', "''"),
        ready_path.display().to_string().replace('\'', "''"),
    );
    let mut child = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn lock holder process");

    // Wait for the child to acquire the lock.
    let start = Instant::now();
    while !ready_path.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "child process never acquired lock"
        );
        thread::sleep(Duration::from_millis(25));
    }

    // While child holds lock, writing times out with Error::Busy.
    let err = v
        .add_note(NewNote {
            title: Some("During lock".into()),
            body: "Should be blocked.".into(),
            ..NewNote::default()
        })
        .unwrap_err();
    assert!(matches!(err, Error::Busy(_)), "expected Busy, got {err:?}");

    // Kill child unexpectedly without releasing lock cleanly.
    child.kill().unwrap();
    let _ = child.wait();

    // Windows releases the OS lock immediately; next write succeeds cleanly.
    let saved = v
        .add_note(NewNote {
            title: Some("After crash".into()),
            body: "Lock recovered.".into(),
            ..NewNote::default()
        })
        .unwrap();
    assert!(
        fs::read_to_string(&saved.path)
            .unwrap()
            .contains("Lock recovered.")
    );
}
