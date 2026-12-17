//! Inline's own Tier 2 plugins: modules of inline-app that implement
//! the same `Plugin` trait as any built plugin, so the same containment and on/off apply.
//! Their logic lives in inline-core.

use std::path::Path;

use gpui::{App, Global};

pub mod clipboard_view;
pub mod knock_tab;
pub mod markup;
pub mod voice;

/// What the app lets its plugins do in this run (`--no-clipboard`, `--offscreen`).
#[derive(Clone, Copy)]
pub struct Allowed {
    pub clipboard: bool,
    pub file_picker: bool,
}

impl Global for Allowed {}

pub fn allowed(cx: &App) -> Allowed {
    cx.try_global::<Allowed>().copied().unwrap_or(Allowed {
        clipboard: false,
        file_picker: false,
    })
}

/// A page one plugin asks the window to open, with a picture for Snip & mark up.
#[derive(Default)]
pub struct OpenRequest {
    pub page: Option<String>,
    pub picture: Option<String>,
}

impl Global for OpenRequest {}

/// Asks the window to open Snip & mark up on this picture: its path in the vault, or a full
/// path to one elsewhere, which is kept with the copied pictures first.
pub fn open_in_markup(picture: &str, cx: &mut App) {
    cx.set_global(OpenRequest {
        page: Some(markup::ID.to_string()),
        picture: Some(picture.to_string()),
    });
    cx.refresh_windows();
}

/// The page asked for, once.
pub fn take_page(cx: &mut App) -> Option<String> {
    cx.try_global::<OpenRequest>()?;
    cx.global_mut::<OpenRequest>().page.take()
}

/// The picture asked for, once.
pub fn take_picture(cx: &mut App) -> Option<String> {
    cx.try_global::<OpenRequest>()?;
    cx.global_mut::<OpenRequest>().picture.take()
}

/// `C:\vault\plugins\clipboard\data\x.png` as `plugins/clipboard/data/x.png`.
pub fn vault_rel(vault: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(vault).ok()?;
    Some(rel.to_string_lossy().replace('\\', "/"))
}
