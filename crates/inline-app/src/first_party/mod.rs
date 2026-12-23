//! Inline's own Tier 2 plugins: modules of inline-app that implement
//! the same `Plugin` trait as any built plugin, so the same containment and on/off apply.
//! Their logic lives in inline-core.

use std::path::Path;

use gpui::{App, Global};

pub mod accounts;
pub mod clipboard_view;
pub mod colours;
pub mod ghost;
pub mod knock_tab;
pub mod markup;
pub mod pc;
pub mod recorder;
pub mod skills;
pub mod unmade;
pub mod voice;

/// What the app lets its plugins do in this run (`--no-clipboard`, `--offscreen`).
#[derive(Clone, Copy)]
pub struct Allowed {
    pub clipboard: bool,
    pub file_picker: bool,
    /// Capturing the screen, and windows of a plugin's own.
    pub screen: bool,
}

impl Global for Allowed {}

pub fn allowed(cx: &App) -> Allowed {
    cx.try_global::<Allowed>().copied().unwrap_or(Allowed {
        clipboard: false,
        file_picker: false,
        screen: false,
    })
}

/// The keys that do something from any app, for the pages that name them.
#[derive(Default, Clone, PartialEq)]
pub struct Keys {
    pub colour: Option<String>,
    pub ghost: Option<String>,
}

impl Global for Keys {}

/// A page one plugin asks the window to open, with a picture for Snip & mark up.
#[derive(Default)]
pub struct OpenRequest {
    pub page: Option<String>,
    pub picture: Option<String>,
    /// Any place in Inline, written as an address.
    pub place: Option<String>,
    /// A copied picture to draw on, by its file name.
    pub draw: Option<String>,
}

impl Global for OpenRequest {}

/// Asks the window to put a copied picture on the board Drawings, with the pen ready.
pub fn draw_on(clip: &str, cx: &mut App) {
    cx.default_global::<OpenRequest>().draw = Some(clip.to_string());
    cx.refresh_windows();
}

/// The picture to draw on that was asked for, once.
pub fn take_draw(cx: &mut App) -> Option<String> {
    cx.try_global::<OpenRequest>()?;
    cx.global_mut::<OpenRequest>().draw.take()
}

/// Asks the window to open Snip & mark up on this picture: its path in the vault, or a full
/// path to one elsewhere, which is kept with the copied pictures first.
pub fn open_in_markup(picture: &str, cx: &mut App) {
    cx.set_global(OpenRequest {
        page: Some(markup::ID.to_string()),
        picture: Some(picture.to_string()),
        place: None,
        draw: None,
    });
    cx.refresh_windows();
}

/// Asks the window to go to an address.
pub fn open_place(address: String, cx: &mut App) {
    cx.default_global::<OpenRequest>().place = Some(address);
    cx.refresh_windows();
}

/// The address asked for, once.
pub fn take_place(cx: &mut App) -> Option<String> {
    cx.try_global::<OpenRequest>()?;
    cx.global_mut::<OpenRequest>().place.take()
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

/// Sentences plugins want said, each with the change its Undo takes back.
#[derive(Default)]
struct Said(Vec<(String, Option<String>)>);

impl Global for Said {}

/// Says something at the foot of the window, with Undo when it was a change to the vault.
pub fn say(words: String, undo: Option<String>, cx: &mut App) {
    cx.default_global::<Said>().0.push((words, undo));
    cx.refresh_windows();
}

/// What plugins want said, once.
pub fn take_said(cx: &mut App) -> Vec<(String, Option<String>)> {
    if cx.has_global::<Said>() {
        std::mem::take(&mut cx.global_mut::<Said>().0)
    } else {
        Vec::new()
    }
}

/// `C:\vault\plugins\clipboard\data\x.png` as `plugins/clipboard/data/x.png`.
pub fn vault_rel(vault: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(vault).ok()?;
    Some(rel.to_string_lossy().replace('\\', "/"))
}
