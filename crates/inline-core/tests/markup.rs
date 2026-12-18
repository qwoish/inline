//! Snip & mark up: marks are flattened into new versions beside the original, which is
//! never changed, and every version's marks are kept.
#![cfg(windows)]

use std::fs;
use std::path::Path;
use std::process::Command;

use inline_core::{MARK_RED, Mark, MarkKind, Vault};

fn vault(tmp: &Path) -> Vault {
    Vault::open(tmp.join("vault"))
        .unwrap()
        .with_agent("tester")
        .with_cache_root(tmp.join("cache"))
}

fn powershell(script: &str) -> String {
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A white 200 × 100 image, as a JPEG so drawing on it needs the 32-bit copy.
fn white_image(path: &Path) {
    powershell(&format!(
        "Add-Type -AssemblyName System.Drawing; $b = New-Object System.Drawing.Bitmap 200,100; \
         $g = [System.Drawing.Graphics]::FromImage($b); $g.Clear([System.Drawing.Color]::White); \
         $b.Save('{}', [System.Drawing.Imaging.ImageFormat]::Jpeg); $g.Dispose(); $b.Dispose()",
        path.display()
    ));
}

/// The pixel at (x, y) as `R,G,B`.
fn pixel(path: &Path, x: u32, y: u32) -> String {
    powershell(&format!(
        "Add-Type -AssemblyName System.Drawing; $b = New-Object System.Drawing.Bitmap '{}'; \
         $c = $b.GetPixel({x},{y}); \"$($b.Width)x$($b.Height) $($c.R),$($c.G),$($c.B)\"; $b.Dispose()",
        path.display()
    ))
}

fn mark(kind: MarkKind, x1: f32, y1: f32, x2: f32, y2: f32) -> Mark {
    Mark {
        kind,
        x1,
        y1,
        x2,
        y2,
        colour: MARK_RED.into(),
        width: 6.0,
        text: None,
    }
}

#[test]
fn versions_sit_beside_an_untouched_original() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    let dir = v.root().join("notes").join("bug");
    fs::create_dir_all(&dir).unwrap();
    let original = dir.join("shot.jpg");
    white_image(&original);
    let before = fs::read(&original).unwrap();

    assert!(v.markup("notes/bug/shot.jpg").unwrap().versions.is_empty());
    let first = v
        .save_markup(
            "notes/bug/shot.jpg",
            &[
                mark(MarkKind::Line, 10.0, 50.0, 190.0, 50.0),
                mark(MarkKind::Box, 150.0, 10.0, 190.0, 30.0),
            ],
        )
        .unwrap();
    assert_eq!(first, dir.join("shot.v1.png"));
    assert_eq!(fs::read(&original).unwrap(), before, "the original changed");
    // The line is red across the middle; the corner is still white.
    assert_eq!(pixel(&first, 100, 50), "200x100 229,72,77");
    let corner = pixel(&first, 2, 95);
    assert!(corner.ends_with("255,255,255"), "{corner}");

    let text = Mark {
        text: Some("Here".into()),
        width: 20.0,
        ..mark(MarkKind::Text, 20.0, 60.0, 0.0, 0.0)
    };
    let second = v
        .save_markup(
            r"notes\bug\shot.jpg",
            &[mark(MarkKind::Highlight, 0.0, 0.0, 40.0, 40.0), text],
        )
        .unwrap();
    assert_eq!(second, dir.join("shot.v2.png"));
    // The highlight tints white toward red without hiding what's under it.
    let tinted = pixel(&second, 5, 5);
    assert!(
        !tinted.ends_with("255,255,255") && !tinted.ends_with("229,72,77"),
        "{tinted}"
    );

    let m = v.markup("notes/bug/shot.jpg").unwrap();
    assert_eq!(m.original, "shot.jpg");
    let files: Vec<&str> = m.versions.iter().map(|x| x.file.as_str()).collect();
    assert_eq!(files, ["shot.v1.png", "shot.v2.png"]);
    assert_eq!(m.versions[0].marks.len(), 2);
    assert_eq!(m.versions[1].marks[1].text.as_deref(), Some("Here"));
    assert!(dir.join("shot.marks.json").is_file());
    assert_eq!(fs::read(&original).unwrap(), before);
}

#[test]
fn bad_requests_are_said_plainly() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    fs::create_dir_all(v.root()).unwrap();
    let original = v.root().join("a.jpg");
    white_image(&original);
    let line = [mark(MarkKind::Line, 0.0, 0.0, 10.0, 10.0)];
    let err = |r: inline_core::Result<std::path::PathBuf>| r.unwrap_err().to_string();

    assert!(err(v.save_markup("../a.jpg", &line)).contains("isn't a path inside the vault"));
    assert!(err(v.save_markup("C:/a.jpg", &line)).contains("isn't a path inside the vault"));
    assert!(err(v.save_markup("missing.png", &line)).contains("There's no image"));
    assert!(err(v.save_markup("a.jpg", &[])).contains("no marks"));
    let mut blue = line[0].clone();
    blue.colour = "blue".into();
    assert!(err(v.save_markup("a.jpg", &[blue])).contains("isn't a colour"));
    let wordless = mark(MarkKind::Text, 1.0, 1.0, 1.0, 1.0);
    assert!(err(v.save_markup("a.jpg", &[wordless])).contains("needs words"));
    let saved = v.save_markup("a.jpg", &line).unwrap();
    assert!(err(v.save_markup("a.v1.png", &line)).contains("is a saved version"));
    assert!(saved.is_file());
    // A file that isn't an image can't be marked up, and nothing is left behind.
    fs::write(v.root().join("not.png"), b"hello").unwrap();
    assert!(err(v.save_markup("not.png", &line)).contains("couldn't read the image"));
    assert!(!v.root().join("not.v1.png").exists());
}

#[test]
fn two_pictures_with_one_name_keep_their_own_marks() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    white_image(&v.root().join("a.jpg"));
    fs::copy(v.root().join("a.jpg"), v.root().join("a.jpeg")).unwrap();
    let line = [mark(MarkKind::Line, 0.0, 0.0, 10.0, 10.0)];
    let both = [line[0].clone(), line[0].clone()];
    v.save_markup("a.jpg", &line).unwrap();
    assert!(v.markup("a.jpeg").unwrap().versions.is_empty());
    v.save_markup("a.jpeg", &both).unwrap();
    assert_eq!(v.markup("a.jpg").unwrap().versions[0].marks.len(), 1);
    let second = v.markup("a.jpeg").unwrap();
    assert_eq!(second.versions.len(), 1);
    assert_eq!(second.versions[0].marks.len(), 2);
    assert_eq!(second.versions[0].file, "a.v2.png");
}
