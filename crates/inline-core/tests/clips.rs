//! The Clipboard view's kept images: once each, newest first, removable with undo.

use inline_core::Vault;

const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

#[test]
fn copied_images_are_kept_once_and_can_be_removed() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_agent("app");
    assert!(v.clips().is_empty());
    let a = v.keep_clip(PNG).unwrap();
    assert!(a.path.is_file());
    assert!(a.name.ends_with(".png"));
    assert_eq!(&a.at[10..11], "T");
    // The same image again: no second copy.
    let again = v.keep_clip(PNG).unwrap();
    assert_eq!(again, a);
    let mut other = PNG.to_vec();
    other.push(0);
    let b = v.keep_clip(&other).unwrap();
    assert_ne!(b.name, a.name);
    assert_eq!(v.clips().len(), 2);
    // Kept images don't show up as plugins.
    assert!(v.plugins().is_empty());

    v.remove_clip(&a.name).unwrap();
    assert_eq!(v.clips(), vec![b.clone()]);
    v.undo(None).unwrap();
    assert_eq!(v.clips().len(), 2);

    assert!(
        v.keep_clip(b"text")
            .unwrap_err()
            .to_string()
            .contains("isn't an image")
    );
    assert!(
        v.remove_clip("nope.png")
            .unwrap_err()
            .to_string()
            .contains("no kept image")
    );
}

#[test]
fn several_go_at_once_and_come_back_with_one_undo() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_agent("app");
    let names: Vec<String> = (0..3u8)
        .map(|i| {
            let mut one = PNG.to_vec();
            one.push(i);
            v.keep_clip(&one).unwrap().name
        })
        .collect();
    let two = [names[0].as_str(), names[2].as_str()];
    let op = v.remove_clips(&two).unwrap();
    assert_eq!(v.clips().len(), 1);
    // One that isn't there stops all of it.
    assert!(v.remove_clips(&[names[1].as_str(), "nope.png"]).is_err());
    assert_eq!(v.clips().len(), 1);
    assert!(v.remove_clips(&[]).is_err());
    v.undo(Some(&op)).unwrap();
    assert_eq!(v.clips().len(), 3);
}

#[test]
fn copied_pictures_stand_beside_each_other_on_a_board() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_agent("app");
    let names: Vec<String> = (0..6u8)
        .map(|i| {
            let mut one = PNG.to_vec();
            one.push(i);
            v.keep_clip(&one).unwrap().name
        })
        .collect();
    let board = v.new_board("Mech", None, None).unwrap();
    let some = |r: std::ops::Range<usize>| names[r].iter().map(String::as_str).collect::<Vec<_>>();
    let on = v.clips_to_board(&some(0..1), &board.slug).unwrap();
    assert_eq!(on.board.nodes.len(), 1);
    let on = v.clips_to_board(&some(1..6), &board.slug).unwrap();
    let nodes = &on.board.nodes;
    assert_eq!(nodes.len(), 6);
    for (i, a) in nodes.iter().enumerate() {
        assert!(a.item.is_some());
        for b in &nodes[i + 1..] {
            assert!(!a.overlaps(b.x, b.y, b.w, b.h), "{a:?} {b:?}");
        }
    }
    // They're in Saved too, so clearing the copies leaves the board whole.
    assert_eq!(v.saved_items().len(), 6);
    let op = on.op.unwrap();
    v.undo(Some(&op)).unwrap();
    assert_eq!(v.find_board(&board.slug).unwrap().nodes.len(), 1);
}
