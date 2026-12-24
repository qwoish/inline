use std::fs;
use std::path::Path;

use inline_core::{AddRule, ImageInput, Level, PhotoKind, Vault};

/// A 1x1 PNG.
const PNG_A: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// A second distinct 1x1 PNG (black pixel).
const PNG_B: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x60, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x01, 0xE5, 0x27, 0xDE, 0xFC, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

fn vault() -> (tempfile::TempDir, Vault) {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_agent("app");
    (tmp, v)
}

#[test]
fn add_photo_writes_rule_with_screenshot_and_remove_can_be_undone() {
    let (_tmp, v) = vault();
    let saved = v
        .add_photo(
            "ui",
            false,
            ImageInput::Bytes(PNG_A.to_vec()),
            "Too many tiny grey badges.",
        )
        .unwrap();
    assert_eq!(saved.kind, "rule");
    assert_eq!(saved.status, None);
    let shot_id = saved.screenshot.clone().expect("screenshot ref id");

    let item = v.find_item(&saved.id).unwrap();
    assert_eq!(item.level(), Some(Level::Avoid));
    assert_eq!(item.text(), "Too many tiny grey badges.");
    assert_eq!(
        item.doc.get_str("user_said").as_deref(),
        Some("Too many tiny grey badges.")
    );
    assert_eq!(
        item.doc.get_str("screenshot").as_deref(),
        Some(shot_id.as_str())
    );

    let photos = v.gallery("ui").unwrap();
    assert_eq!(photos.len(), 1);
    assert_eq!(photos[0].kind, PhotoKind::Disliked);
    assert_eq!(photos[0].id, shot_id);
    assert_eq!(photos[0].item_id, saved.id);
    assert!(photos[0].image_path.is_file());

    // Removing the photo removes rule, screenshot ref and image; Undo restores all three.
    let img_path = photos[0].image_path.clone();
    let removed = v.remove_item(&photos[0].item_id).unwrap();
    assert!(v.gallery("ui").unwrap().is_empty());
    assert!(!img_path.exists());
    assert!(!Path::new(&saved.path).exists());

    v.undo(removed.op.as_deref()).unwrap();
    let restored = v.gallery("ui").unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].id, shot_id);
    assert!(img_path.is_file());
    assert_eq!(fs::read(&img_path).unwrap(), PNG_A);
}

#[test]
fn profile_line_lists_counts_and_ids_and_multi_get_returns_every_image() {
    let (_tmp, v) = vault();
    let main_before = v.load_profile("main").unwrap();

    // Disliked: avoid + never
    let avoid = v
        .add_photo(
            "ui",
            false,
            ImageInput::Bytes(PNG_A.to_vec()),
            "Busy sidebar",
        )
        .unwrap();
    let never = v
        .add_rule(AddRule {
            profile: "ui".into(),
            level: Level::Never,
            text: "Never hang dates in a side column.".into(),
            why: None,
            user_said: Some("looks like tags".into()),
            screenshot: Some(ImageInput::Bytes(PNG_B.to_vec())),
        })
        .unwrap();
    // Liked: prefer + always
    let prefer = v
        .add_photo(
            "ui",
            true,
            ImageInput::Bytes(PNG_B.to_vec()),
            "Big calm cards",
        )
        .unwrap();
    let always = v
        .add_rule(AddRule {
            profile: "ui".into(),
            level: Level::Always,
            text: "Keep one left edge.".into(),
            why: None,
            user_said: Some("clean left edge".into()),
            screenshot: Some(ImageInput::Bytes(PNG_A.to_vec())),
        })
        .unwrap();
    // Proposed rule with screenshot: excluded from agent text line
    let proposed = v
        .clone()
        .with_agent("codex")
        .add_rule(AddRule {
            profile: "ui".into(),
            level: Level::Avoid,
            text: "Agent suggestion.".into(),
            why: None,
            user_said: None,
            screenshot: Some(ImageInput::Bytes(PNG_A.to_vec())),
        })
        .unwrap();
    // Reference with image
    let reference = v
        .save_reference(
            "ui",
            "Part D Home",
            Some("Calm cards"),
            None,
            Some(ImageInput::Bytes(PNG_B.to_vec())),
            None,
        )
        .unwrap();

    let id_avoid = avoid.screenshot.unwrap();
    let id_never = never.screenshot.unwrap();
    let id_prefer = prefer.screenshot.unwrap();
    let id_always = always.screenshot.unwrap();
    let id_proposed = proposed.screenshot.unwrap();
    let id_ref = reference.id;

    let ui_text = v.load_profile("ui").unwrap();
    let expected_line =
        "Photos: 2 disliked, 2 liked, 1 reference. Open the few that fit the work, not all.";
    // Each picture's id is there once, on the line of what it belongs to.
    for id in [&id_avoid, &id_never, &id_prefer, &id_always, &id_ref] {
        assert_eq!(ui_text.matches(id.as_str()).count(), 1, "{id}");
    }
    assert!(
        ui_text.ends_with(&format!("\n{expected_line}\n")),
        "unexpected ui text:\n{ui_text}"
    );
    assert!(
        !ui_text.contains(&id_proposed),
        "proposed rule screenshots must stay out of agent text"
    );

    // Main has no photos, so it stays byte-for-byte identical.
    assert_eq!(v.load_profile("main").unwrap(), main_before);

    // Multi-id get returns every item and every image in one call.
    let ids = [id_avoid, id_never, id_prefer, id_always, id_ref];
    let got = v.get_many(&ids).unwrap();
    assert_eq!(got.len(), 5);
    assert_eq!(got[0].image.as_deref(), Some(PNG_A));
    assert!(got[0].text.contains("Busy sidebar"));
    assert_eq!(got[1].image.as_deref(), Some(PNG_B));
    assert!(got[1].text.contains("looks like tags"));
    assert_eq!(got[2].image.as_deref(), Some(PNG_B));
    assert!(got[2].text.contains("Big calm cards"));
    assert_eq!(got[3].image.as_deref(), Some(PNG_A));
    assert!(got[3].text.contains("clean left edge"));
    assert_eq!(got[4].image.as_deref(), Some(PNG_B));
    assert!(got[4].text.contains("Part D Home"));
}

#[test]
fn covers_come_from_references_never_dislikes_and_a_parent_borrows() {
    let (tmp, v) = vault();
    let liked = |p: &str, png: &[u8]| {
        v.add_photo(p, true, ImageInput::Bytes(png.to_vec()), "Like this.")
            .unwrap()
    };
    v.add_photo("ui", false, ImageInput::Bytes(PNG_A.to_vec()), "Not this.")
        .unwrap();
    v.new_profile("games", "Games.", None, &[]).unwrap();
    v.new_profile("games/roblox", "Roblox.", None, &[]).unwrap();
    let all = |v: &Vault| {
        let names = v.profile_names().unwrap();
        let profiles: Vec<_> = names.iter().map(|n| v.load(n).unwrap()).collect();
        v.covers(&profiles, &v.saved_items())
    };
    assert!(all(&v).is_empty(), "a dislike never stands for a place");

    liked("ui", PNG_B);
    liked("games/roblox", PNG_A);
    let found = all(&v);
    assert_eq!(found["profile:ui"].pictures.len(), 1);
    assert!(!found["profile:ui"].borrowed);
    let games = &found["profile:games"];
    assert!(games.borrowed);
    assert_eq!(games.pictures, found["profile:games/roblox"].pictures);
    drop(tmp);
}
