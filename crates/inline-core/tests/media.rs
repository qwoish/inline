//! A video's preview: its length and a strip of frames, made once with ffmpeg.
#![cfg(windows)]

use std::process::Command;

#[test]
fn a_video_gives_its_length_and_frames() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("ffmpeg isn't installed; skipped");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary; nothing else reads the variable.
    unsafe { std::env::set_var("INLINE_CACHE", tmp.path().join("cache")) };
    let video = tmp.path().join("test.mp4");
    let made = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=3:size=320x180:rate=10",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&video)
        .status()
        .unwrap();
    assert!(made.success());
    let p = inline_core::video_preview(&video).unwrap();
    assert!((p.seconds - 3.0).abs() < 0.2, "{}", p.seconds);
    assert_eq!(p.frames.len(), 12);
    assert!(p.frames.iter().all(|f| f.is_file()));
    // The second time comes from the cache.
    let t = std::time::Instant::now();
    assert_eq!(inline_core::video_preview(&video).unwrap(), p);
    assert!(t.elapsed().as_millis() < 200);
    let not_video = tmp.path().join("x.mp4");
    std::fs::write(&not_video, b"hello").unwrap();
    assert!(inline_core::video_preview(&not_video).is_err());
}
