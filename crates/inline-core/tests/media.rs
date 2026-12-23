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

    // As a reference it's kept with a picture of its frames, and goes where that goes.
    let root = tmp.path().join("vault");
    let v = inline_core::Vault::open(&root).unwrap();
    let new = |file: &std::path::Path| inline_core::NewReference {
        profile: "animation".into(),
        title: "Swing: slow start".into(),
        file: Some(inline_core::ImageInput::Path(file.into())),
        user_said: Some("the wind up is so weighty".into()),
        ..Default::default()
    };
    if !root.join("profiles/animation").is_dir() {
        v.new_profile("animation", "How things move.", None, &[])
            .unwrap();
    }
    if !root.join("profiles/3d").is_dir() {
        v.new_profile("3d", "Models.", None, &[]).unwrap();
    }
    assert!(v.add_reference(new(&not_video)).is_err());
    let saved = v.add_reference(new(&video)).unwrap();
    let there = |profile: &str, ext: &str| {
        root.join(format!(
            "profiles/{profile}/references/swing-slow-start.{ext}"
        ))
        .is_file()
    };
    for ext in ["md", "jpg", "mp4"] {
        assert!(there("animation", ext), "{ext}");
    }
    let got = v.get(&saved.id).unwrap();
    assert!(got.text.contains("A clip of 3.0 seconds"), "{}", got.text);
    assert!(got.text.contains("The clip itself: "), "{}", got.text);
    assert!(got.text.contains("the wind up is so weighty"));
    assert_eq!(got.mime.as_deref(), Some("image/jpeg"));
    let photo = &v.gallery("animation").unwrap()[0];
    assert!(photo.clip.as_ref().unwrap().is_file());
    v.move_item(&saved.id, "3d").unwrap();
    for ext in ["md", "jpg", "mp4"] {
        assert!(there("3d", ext) && !there("animation", ext), "{ext}");
    }
    assert!(v.gallery("3d").unwrap()[0].clip.is_some());
    let gone = v.remove_item(&saved.id).unwrap();
    for ext in ["md", "jpg", "mp4"] {
        assert!(!there("3d", ext), "{ext}");
    }
    v.undo(gone.op.as_deref()).unwrap();
    assert!(there("3d", "mp4"));
}
