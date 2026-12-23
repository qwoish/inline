//! A picture's own marks, read once and kept until the vault
//! changes, so every place that shows the picture can draw them over it: boards, References,
//! Saved and the viewer. They're drawn, never burnt in, and agents never see them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use inline_core::{Mark, Vault};

/// A picture's marks and its size in pixels, which the marks are measured in.
pub struct Marked {
    pub marks: Vec<Mark>,
    pub size: (u32, u32),
}

thread_local! {
    static VAULT: RefCell<Option<Vault>> = const { RefCell::new(None) };
    static CACHE: RefCell<HashMap<PathBuf, Option<Rc<Marked>>>> = RefCell::new(HashMap::new());
}

/// The vault pictures are looked up in. Forgets what was read before.
pub fn set_vault(v: &Vault) {
    VAULT.with(|c| *c.borrow_mut() = Some(v.clone()));
    forget();
}

/// Forgets every picture's marks, so they're read again (after the vault changes).
pub fn forget() {
    CACHE.with(|c| c.borrow_mut().clear());
}

/// The picture's path from the vault, `/`-separated, if it's in the vault.
pub fn rel_of(path: &Path) -> Option<String> {
    VAULT.with(|v| {
        let v = v.borrow();
        let rel = path.strip_prefix(v.as_ref()?.root()).ok()?;
        Some(rel.to_string_lossy().replace('\\', "/"))
    })
}

/// What it takes to draw a picture with its marks on it, away from the window's thread:
/// the vault, the picture's place in it and the marks. None when it has none.
pub fn to_draw(path: &Path) -> Option<(Vault, String, Vec<Mark>)> {
    let marks = of(path)?.marks.clone();
    let vault = VAULT.with(|v| v.borrow().clone())?;
    Some((vault, rel_of(path)?, marks))
}

/// The picture's marks, or None when it has none.
pub fn of(path: &Path) -> Option<Rc<Marked>> {
    if let Some(hit) = CACHE.with(|c| c.borrow().get(path).cloned()) {
        return hit;
    }
    let found = rel_of(path).and_then(|rel| {
        let marks = VAULT.with(|v| v.borrow().as_ref().map(|v| v.picture_marks(&rel)))?;
        marked(path, marks)
    });
    CACHE.with(|c| c.borrow_mut().insert(path.to_path_buf(), found.clone()));
    found
}

/// What a picture's marks are now, before the vault says so (a board's own drawing).
pub fn put(path: &Path, marks: Vec<Mark>) {
    let m = marked(path, marks);
    CACHE.with(|c| c.borrow_mut().insert(path.to_path_buf(), m));
}

fn marked(path: &Path, marks: Vec<Mark>) -> Option<Rc<Marked>> {
    if marks.is_empty() {
        return None;
    }
    let size = inline_core::image_size(path).ok()?;
    Some(Rc::new(Marked { marks, size }))
}
