//! The Clipboard view: every picture you copy is kept, newest first, so an
//! earlier one is never lost. Pick one to mark it up, copy it again or remove it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, Image, ImageFormat, IntoElement, SharedString,
    Window,
};
use inline_core::{Clip, Vault};
use inline_ui::plugin::{Plugin, PluginContext, PluginInfo, listener};

use super::{allowed, open_in_markup, vault_rel};
use crate::components::clip_grid::{ClipAction, ClipGrid, ClipTile};
use crate::components::empty_state;
use crate::theme;
use crate::thumbs::ThumbCache;

pub const ID: &str = "clipboard";

/// The most pictures the view shows; the rest stay in the folder.
const SHOWN: usize = 90;

static KEEPING: AtomicBool = AtomicBool::new(false);

/// Whether copied pictures are kept now (the plugin is on).
pub fn keeping() -> bool {
    KEEPING.load(Ordering::Relaxed)
}

pub fn set_keeping(on: bool) {
    KEEPING.store(on, Ordering::Relaxed);
}

/// Bumped whenever the vault changes on disk, so the view reads the folder again.
#[derive(Default, Clone, Copy)]
pub struct VaultGeneration(pub u64);

impl gpui::Global for VaultGeneration {}

pub struct ClipboardPlugin {
    vault: Option<Vault>,
    clips: Vec<Clip>,
    thumbs: HashMap<PathBuf, PathBuf>,
    read_at: Option<u64>,
    selected: Option<String>,
    /// A removed picture's bytes, for Undo.
    removed: Option<(String, Vec<u8>)>,
    said: Option<String>,
}

impl Plugin for ClipboardPlugin {
    fn info() -> PluginInfo {
        PluginInfo {
            id: ID,
            name: "Clipboard",
            about: "Keeps every picture you copy, so an earlier one is never lost.",
        }
    }

    fn new(ctx: PluginContext, _cx: &mut Context<Self>) -> Self {
        Self {
            vault: Vault::open(&ctx.vault).ok().map(|v| v.with_agent("app")),
            clips: Vec::new(),
            thumbs: HashMap::new(),
            read_at: None,
            selected: None,
            removed: None,
            said: None,
        }
    }

    fn page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let generation = cx
            .try_global::<VaultGeneration>()
            .copied()
            .unwrap_or_default()
            .0;
        if self.read_at != Some(generation) {
            self.read_at = Some(generation);
            self.read(cx);
        }
        let pal = theme::palette(cx);
        if self.clips.is_empty() {
            return empty_state(
                if keeping() && allowed(cx).clipboard {
                    "Pictures you copy show up here, newest first."
                } else {
                    "Pictures you copy show up here while Inline is watching the clipboard."
                },
                pal,
            );
        }
        let now = chrono_today();
        let tiles: Vec<ClipTile> = self
            .clips
            .iter()
            .take(SHOWN)
            .map(|c| ClipTile {
                name: c.name.clone(),
                thumb: self
                    .thumbs
                    .get(&c.path)
                    .cloned()
                    .unwrap_or_else(|| c.path.clone()),
                when: when_label(&c.at, &now),
                day: day_label(&c.at, &now),
                selected: self.selected.as_deref() == Some(c.name.as_str()),
            })
            .collect();
        let selected_when = self
            .clips
            .iter()
            .find(|c| Some(c.name.as_str()) == self.selected.as_deref())
            .map(|c| format!("Copied {}", when_label(&c.at, &now)));
        ClipGrid::new(pal, tiles)
            .selected(selected_when)
            .said(self.said.clone())
            .can_undo(self.removed.is_some())
            .on_pick(listener(cx, |this, name: &str, _, cx| {
                this.selected = if this.selected.as_deref() == Some(name) {
                    None
                } else {
                    Some(name.to_string())
                };
                this.said = None;
                cx.notify();
            }))
            .on_action(listener(cx, |this, a: &ClipAction, _, cx| this.act(*a, cx)))
            .into_any_element()
    }
}

impl ClipboardPlugin {
    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        self.clips = vault.clips();
        let sources: Vec<PathBuf> = self
            .clips
            .iter()
            .take(SHOWN)
            .map(|c| c.path.clone())
            .collect();
        let task = cx.background_spawn(async move { ThumbCache::default().ensure_all(&sources) });
        cx.spawn(async move |this, cx| {
            let thumbs = task.await;
            let _ = this.update(cx, |this, cx| {
                this.thumbs = thumbs;
                cx.notify();
            });
        })
        .detach();
    }

    fn act(&mut self, action: ClipAction, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        if action == ClipAction::Undo {
            if let Some((_, bytes)) = self.removed.take() {
                match vault.keep_clip(&bytes) {
                    Ok(_) => self.said = Some("Put back.".into()),
                    Err(e) => self.said = Some(e.to_string()),
                }
                self.read(cx);
            }
            cx.notify();
            return;
        }
        let Some(clip) = self
            .clips
            .iter()
            .find(|c| Some(c.name.as_str()) == self.selected.as_deref())
            .cloned()
        else {
            return;
        };
        match action {
            ClipAction::MarkUp => {
                if let Some(rel) = vault_rel(vault.root(), &clip.path) {
                    open_in_markup(&rel, cx);
                }
            }
            ClipAction::Copy => match std::fs::read(&clip.path) {
                Ok(bytes) => {
                    if allowed(cx).clipboard {
                        let format = match clip.name.rsplit_once('.') {
                            Some((_, "jpg")) => ImageFormat::Jpeg,
                            Some((_, "gif")) => ImageFormat::Gif,
                            Some((_, "webp")) => ImageFormat::Webp,
                            _ => ImageFormat::Png,
                        };
                        cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
                            format, bytes,
                        )));
                    }
                    // The line above the pictures is the picked one's until it's let go.
                    self.selected = None;
                    self.removed = None;
                    self.said = Some("Copied again.".into());
                }
                Err(e) => self.said = Some(format!("Couldn't read it: {e}")),
            },
            ClipAction::Remove => {
                let bytes = std::fs::read(&clip.path).unwrap_or_default();
                match vault.remove_clip(&clip.name) {
                    Ok(()) => {
                        self.removed = Some((clip.name.clone(), bytes));
                        self.selected = None;
                        self.said = Some("Removed.".into());
                        self.read(cx);
                    }
                    Err(e) => self.said = Some(e.to_string()),
                }
            }
            ClipAction::Undo => {}
        }
        cx.notify();
    }
}

/// Today's date, `YYYY-MM-DD`, in local time.
fn chrono_today() -> String {
    crate::notes_model::local_today()
}

fn local(at: &str) -> Option<crate::platform::LocalTime> {
    crate::model::parse_rfc3339_secs(at).and_then(crate::platform::local_time)
}

/// `at 14:02` today, else `11 Dec, 14:02`.
fn when_label(at: &str, today: &str) -> String {
    match local(at) {
        Some(t) if date_of(t) == today => format!("at {:02}:{:02}", t.hour, t.minute),
        Some(t) => crate::notes_model::day_and_time(t, crate::notes_model::local_now()),
        None => at.to_string(),
    }
}

fn date_of(t: crate::platform::LocalTime) -> String {
    format!("{:04}-{:02}-{:02}", t.year, t.month, t.day)
}

/// Today, Yesterday, or the day, for the headings between tiles.
fn day_label(at: &str, today: &str) -> SharedString {
    let Some(t) = local(at) else {
        return "Earlier".into();
    };
    let date = date_of(t);
    if date == today {
        "Today".into()
    } else if date == crate::notes_model::local_date_in(-1) {
        "Yesterday".into()
    } else {
        crate::notes_model::remind_label(&date).into()
    }
}
