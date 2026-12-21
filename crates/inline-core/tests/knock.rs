//! Knock: Inline reads its status through the CLI only while its tray runs, and opens it to
//! answer. A fake knock stands in, so the real one never starts.
#![cfg(windows)]

use std::fs;

#[test]
fn status_is_read_only_while_the_tray_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let fake = tmp.path().join("knock.bat");
    let log = tmp.path().join("calls.txt");
    fs::write(
        &fake,
        format!(
            "@echo off\r\necho %1>>\"{}\"\r\nif \"%1\"==\"status\" echo {{\"ok\":true,\"requests_pending\":1,\"agents\":[{{\"chat\":\"UI-1\",\"title\":\"Screens\"}}]}}\r\nif \"%1\"==\"open\" echo {{\"ok\":true}}\r\n",
            log.display()
        ),
    )
    .unwrap();

    // SAFETY: tests in this file run one at a time on this variable; nothing else reads it.
    unsafe { std::env::set_var("INLINE_TEST_KNOCK_RUNNING", "0") };
    assert_eq!(inline_core::knock_status(&fake).unwrap(), None);
    assert!(
        !log.exists(),
        "knock was asked while its tray wasn't running"
    );

    unsafe { std::env::set_var("INLINE_TEST_KNOCK_RUNNING", "1") };
    let s = inline_core::knock_status(&fake).unwrap().unwrap();
    assert_eq!(s.requests_pending, 1);
    assert_eq!(s.agents[0].chat, "UI-1");
    assert_eq!(
        s.waiting_line().as_deref(),
        Some("1 request is waiting in Knock's bar.")
    );
    inline_core::knock_open(&fake).unwrap();
    assert_eq!(
        fs::read_to_string(&log)
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>(),
        ["status", "open"]
    );

    // The tray it starts keeps running and holds the output open; opening doesn't wait for it.
    let tray = tmp.path().join("tray.bat");
    fs::write(&tray, "@echo off\r\nstart \"\" /b ping -n 9 127.0.0.1\r\n").unwrap();
    let started = std::time::Instant::now();
    inline_core::knock_open(&tray).unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(4));

    let missing = tmp.path().join("nope.exe");
    assert!(
        inline_core::knock_status(&missing)
            .unwrap_err()
            .to_string()
            .contains("Knock isn't at")
    );
    assert_eq!(
        inline_core::knock_exe(Some(&missing.to_string_lossy())),
        None
    );
    assert_eq!(
        inline_core::knock_exe(Some(&fake.to_string_lossy())),
        Some(fake.clone())
    );
}

/// Against a real Knock tray: set `INLINE_REAL_KNOCK` to its knock.exe (and `KNOCK_DATA_DIR`
/// to a throwaway folder that tray uses), then run with `--ignored`.
#[test]
#[ignore = "needs a running Knock tray"]
fn a_real_knock_is_read() {
    let Some(exe) = std::env::var_os("INLINE_REAL_KNOCK") else {
        return;
    };
    let exe = std::path::PathBuf::from(exe);
    let s = inline_core::knock_status(&exe)
        .unwrap()
        .expect("tray running");
    let done = inline_core::knock_finished(&exe)
        .unwrap()
        .expect("tray running");
    println!("status: {s:?}\nfinished: {done:?}");
    assert!(s.requests_pending as usize >= s.input_queue.len());
}
