//! A picture's own marks, and the board a profile's or project's pictures live on
//!.

use std::fs;

use inline_core::{ImageInput, MARK_RED, Mark, MarkKind, NewSaved, NodeKind, Target, Vault};

/// A 1x1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn user(root: &std::path::Path) -> Vault {
    Vault::open(root).unwrap().with_agent("app")
}

fn agent(root: &std::path::Path) -> Vault {
    Vault::open(root).unwrap().with_agent("claude-code")
}

fn circle() -> Mark {
    Mark {
        kind: MarkKind::Circle,
        x1: 0.0,
        y1: 0.0,
        x2: 1.0,
        y2: 1.0,
        colour: MARK_RED.into(),
        width: 4.0,
        text: None,
    }
}

fn saved_picture(v: &Vault, title: &str, about: Option<&str>) -> (String, String) {
    let s = v
        .save_item(NewSaved {
            title: Some(title.into()),
            image: Some(ImageInput::Bytes(PNG.to_vec())),
            about: about.map(str::to_owned),
            share: Some(true),
            ..Default::default()
        })
        .unwrap();
    // Where the picture's file is, as a board finds it.
    let probe = v.new_board(&format!("probe {title}"), None, None).unwrap();
    let (_, things) = v.board_for_caller(&probe.slug).unwrap();
    assert!(things.is_empty());
    v.edit_board(
        &probe.slug,
        vec![inline_core::BoardEdit::Add(inline_core::NewNode::new(
            inline_core::What::Item(s.id.clone()),
        ))],
    )
    .unwrap();
    let (_, things) = v.board_for_caller(&probe.slug).unwrap();
    let path = things.values().next().unwrap().path.clone().unwrap();
    v.remove_board(&probe.slug).unwrap();
    let root = v.root().to_string_lossy().replace('\\', "/");
    let full = path.to_string_lossy().replace('\\', "/");
    (
        s.id,
        full.trim_start_matches(&format!("{root}/")).to_string(),
    )
}

fn file(v: &Vault, rel: &str) -> std::path::PathBuf {
    v.root().join(rel)
}

#[test]
fn a_picture_has_one_set_of_marks_the_original_never_changes_and_agents_cant_mark() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    let (id, rel) = saved_picture(&v, "Arch", None);
    let original = fs::read(file(&v, &rel)).unwrap();
    assert!(v.picture_marks(&rel).is_empty());

    let op = v
        .set_picture_marks(&rel, &[circle()])
        .unwrap()
        .expect("a change");
    assert_eq!(v.picture_marks(&rel), vec![circle()]);
    assert_eq!(fs::read(file(&v, &rel)).unwrap(), original);
    // The same marks again change nothing.
    assert_eq!(v.set_picture_marks(&rel, &[circle()]).unwrap(), None);

    // Agents can't mark pictures, but they see the user's marks
    // in words on a board and in get, and drawn on the picture get sends.
    let a = agent(tmp.path());
    assert!(a.set_picture_marks(&rel, &[]).is_err());
    let b = v.new_board("Refs", None, Some(true)).unwrap();
    v.edit_board(
        &b.slug,
        vec![inline_core::BoardEdit::Add(inline_core::NewNode::new(
            inline_core::What::Item(id.clone()),
        ))],
    )
    .unwrap();
    let text = a.board_text(&b.slug).unwrap();
    assert!(text.contains("Arch"));
    assert!(
        text.contains("The user marked it in red: a circle around 0-100% across and 0-100% down"),
        "{text}"
    );
    let got = a.get_many(&[id.as_str()]).unwrap().remove(0);
    assert!(
        got.text.contains("The user marked it in red: a circle"),
        "{}",
        got.text
    );
    assert_eq!(got.mime.as_deref(), Some("image/png"));
    assert_ne!(got.image.as_deref(), Some(original.as_slice()));

    // Undo takes the marks off again; taking every mark off leaves no file behind.
    v.undo(Some(&op)).unwrap();
    assert!(v.picture_marks(&rel).is_empty());
    v.set_picture_marks(&rel, &[circle()]).unwrap();
    v.set_picture_marks(&rel, &[]).unwrap();
    let dir = file(&v, &rel);
    let dir = dir.parent().unwrap();
    assert!(
        !fs::read_dir(dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".marks.json")),
        "an empty marks file was left behind"
    );
}

#[test]
fn a_profiles_board_starts_laid_out_and_later_pictures_wait_in_to_place() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    let liked = v
        .add_photo("ui", true, ImageInput::Bytes(PNG.to_vec()), "Calm greys.")
        .unwrap()
        .screenshot
        .unwrap();
    let disliked = v
        .add_photo("ui", false, ImageInput::Bytes(PNG.to_vec()), "Tiny badges.")
        .unwrap()
        .screenshot
        .unwrap();
    let target = Target::Profile("ui".into());
    let b = v.place_board(&target).unwrap();
    assert_eq!(b.about.as_deref(), Some("profile:ui"));
    assert!(b.shared);
    assert!(b.tray.is_empty());
    let pics: Vec<_> = b
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Picture)
        .collect();
    assert_eq!(pics.len(), 2);
    for id in [&liked, &disliked] {
        assert!(pics.iter().any(|n| n.item.as_deref() == Some(id.as_str())));
    }
    // Each group is named, and nothing overlaps.
    let words: Vec<&str> = b
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Text)
        .map(|n| n.text.as_str())
        .collect();
    assert_eq!(words, ["You don't", "You like"]);
    for (i, a) in b.nodes.iter().enumerate() {
        for o in &b.nodes[i + 1..] {
            assert!(
                !a.overlaps(o.x, o.y, o.w, o.h),
                "{} overlaps {}",
                a.id,
                o.id
            );
        }
    }

    // The same board comes back, and a picture added since waits in To place.
    let again = v.place_board(&target).unwrap();
    assert_eq!(again.slug, b.slug);
    assert_eq!(again.nodes.len(), b.nodes.len());
    let later = v
        .add_photo("ui", true, ImageInput::Bytes(PNG.to_vec()), "Wide margins.")
        .unwrap()
        .screenshot
        .unwrap();
    let after = v.place_board(&target).unwrap();
    assert_eq!(after.nodes.len(), b.nodes.len());
    assert_eq!(after.tray.len(), 1);
    assert_eq!(after.tray[0].item, later);
    // Asking again doesn't put it there twice.
    assert_eq!(v.place_board(&target).unwrap().tray.len(), 1);
    // A picture the user takes off the board stays off; it isn't sent back to To place.
    let gone = after
        .nodes
        .iter()
        .find(|n| n.item.as_deref() == Some(liked.as_str()))
        .unwrap()
        .id
        .clone();
    v.edit_board(&b.slug, vec![inline_core::BoardEdit::Remove { id: gone }])
        .unwrap();
    let back = v.place_board(&target).unwrap();
    assert_eq!(back.tray.len(), 1);
    assert!(
        !back
            .nodes
            .iter()
            .any(|n| n.item.as_deref() == Some(liked.as_str()))
    );
    // What agents read of the board says nothing of it.
    let text = agent(tmp.path()).board_text(&b.slug).unwrap();
    assert!(!text.contains("seen"), "{text}");
    // Only the user opens it this way.
    assert!(agent(tmp.path()).place_board(&target).is_err());
}

#[test]
fn a_projects_board_holds_the_pictures_saved_about_it() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    fs::create_dir_all(tmp.path().join("projects")).unwrap();
    fs::write(
        tmp.path().join("projects/night-market.md"),
        "---\ntitle: Night market\npurpose: A game.\n---\n",
    )
    .unwrap();
    let (a, _) = saved_picture(&v, "Lanterns", Some("project:night-market"));
    let (b, _) = saved_picture(&v, "Stalls", Some("project:night-market"));
    saved_picture(&v, "Elsewhere", None);
    let board = v
        .place_board(&Target::Project("night-market".into()))
        .unwrap();
    assert_eq!(board.title, "Night market pictures");
    let items: Vec<&str> = board
        .nodes
        .iter()
        .filter_map(|n| n.item.as_deref())
        .collect();
    assert_eq!(items, [a.as_str(), b.as_str()]);
    // One group has no name over it.
    assert!(board.nodes.iter().all(|n| n.kind == NodeKind::Picture));
}
