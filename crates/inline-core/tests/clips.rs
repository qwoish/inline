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
