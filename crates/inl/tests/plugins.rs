//! The plugins shipped in the repository's `plugins/` folder: each passes the check and
//! runs, through `inl` as an agent would use it.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn inl(tmp: &Path, args: &[&str]) -> Output {
    user_inl()
        .env("INLINE_VAULT", tmp.join("vault"))
        .env("INLINE_CACHE", tmp.join("cache"))
        .env("TMP", tmp)
        .env("TEMP", tmp)
        .current_dir(tmp)
        .args(args)
        .output()
        .expect("run inl")
}

fn ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
}

fn add_all(tmp: &Path) -> Vec<String> {
    let mut ids = Vec::new();
    for e in std::fs::read_dir(repo().join("plugins")).unwrap() {
        let path = e.unwrap().path();
        if path.join("plugin.md").is_file() {
            ok(inl(tmp, &["plugin", "add", path.to_str().unwrap()]));
            ids.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    ids.sort();
    ids
}

#[test]
fn shipped_plugins_pass_the_check_and_convert() {
    let tmp = tempfile::tempdir().unwrap();
    let t = tmp.path();
    let ids = add_all(t);
    assert_eq!(
        ids,
        [
            "colour-codes",
            "image-size",
            "text-encoding",
            "units",
            "video"
        ]
    );
    let check = ok(inl(t, &["plugin", "check"]));
    assert!(!check.contains("Problem:"), "{check}");

    let run = |args: &[&str]| {
        let mut all = vec!["plugin", "run"];
        all.extend_from_slice(args);
        ok(inl(t, &all))
    };
    assert_eq!(
        run(&["colour-codes", "convert", "colour=rgb(59, 79, 216)"]),
        "Hex #3b4fd8\nRGB rgb(59, 79, 216)\nHSL hsl(232, 67%, 54%)\n"
    );
    assert_eq!(
        run(&["units", "convert", "what=5 ft in cm"]),
        "5 ft = 152.4 cm\n"
    );
    assert_eq!(
        run(&["units", "convert", "what=70 F to C"]),
        "70 F = 21.1111 C\n"
    );
    assert_eq!(
        run(&["text-encoding", "convert", "text=héllo", "how=To Base64"]),
        "aMOpbGxv\n"
    );
    assert_eq!(
        run(&[
            "text-encoding",
            "convert",
            "text=aMOpbGxv",
            "how=From Base64"
        ]),
        "héllo\n"
    );

    // A 3×2 PNG made smaller: saved next to it, never over it.
    let png = t.join("dot.png");
    let drawn = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!(
            "Add-Type -AssemblyName System.Drawing; $b = New-Object System.Drawing.Bitmap 3, 2; $b.Save('{}', [System.Drawing.Imaging.ImageFormat]::Png)",
            png.display()
        ))
        .output()
        .unwrap();
    assert!(drawn.status.success() && png.is_file());
    let pic = format!("picture={}", png.display());
    let mut size = inl(
        t,
        &[
            "plugin",
            "run",
            "image-size",
            "resize",
            &pic,
            "scale=3×",
            "--preview",
        ],
    );
    assert!(
        size.status.success(),
        "{}",
        String::from_utf8_lossy(&size.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&size.stdout).trim(),
        "3 × 2 → 9 × 6"
    );
    size = inl(
        t,
        &[
            "plugin",
            "run",
            "image-size",
            "resize",
            &pic,
            "scale=½×",
            "--preview",
        ],
    );
    assert_eq!(
        String::from_utf8_lossy(&size.stdout).trim(),
        "3 × 2 → 2 × 1"
    );
    let out = run(&["image-size", "resize", &pic]);
    let made = out.lines().last().unwrap();
    assert!(made.ends_with("dot@2x.png"), "{out}");
    assert!(Path::new(made).is_file());
    assert!(
        out.starts_with("Saved next to the original. 6 × 4"),
        "{out}"
    );

    let err = inl(t, &["plugin", "run", "units", "convert", "what=5 kg in cm"]);
    assert!(!err.status.success());
    assert!(
        String::from_utf8_lossy(&err.stderr).contains("one can't become the other"),
        "{}",
        String::from_utf8_lossy(&err.stderr)
    );
}

#[test]
fn video_converts_when_ffmpeg_is_installed() {
    let Ok(probe) = Command::new("ffmpeg").arg("-version").output() else {
        eprintln!("ffmpeg isn't installed; skipped");
        return;
    };
    assert!(probe.status.success());
    let tmp = tempfile::tempdir().unwrap();
    let t = tmp.path();
    add_all(t);
    let clip = t.join("clip.mp4");
    let made = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-n",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg("testsrc=duration=2:size=320x240:rate=10")
        .args([
            "-f",
            "lavfi",
            "-i",
            "sine=duration=2",
            "-shortest",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&clip)
        .output()
        .unwrap();
    assert!(made.status.success());
    let video = format!("video={}", clip.display());
    for (args, ext) in [
        (vec!["make", "trim=0.5-1.5"], "gif"),
        (vec!["make", "trim=0:00-0:01", "kind=mp4"], "mp4"),
        (vec!["audio"], "mp3"),
    ] {
        let mut all = vec!["plugin", "run", "video", args[0], &video];
        all.extend(&args[1..]);
        let out = ok(inl(t, &all));
        let file = out.lines().last().unwrap();
        assert!(file.ends_with(ext), "{out}");
        assert!(Path::new(file).is_file(), "{out}");
    }
}

/// `inl` as the user runs it: a test has no terminal, so it says so.
fn user_inl() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_inl"));
    c.env("INLINE_TEST_PERSON", "1");
    c
}
