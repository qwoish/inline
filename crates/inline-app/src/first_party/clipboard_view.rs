//! The Clipboard view: every picture you copy is kept, newest first, so an
//! earlier one is never lost. Click the ones you want, then put them on a board, copy them,
//! keep them as references or delete them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, Image, ImageFormat, IntoElement, SharedString,
    Window,
};
use inline_core::{Clip, ImageInput, Vault};
use inline_ui::plugin::{Plugin, PluginContext, PluginInfo, Top, listener};

use super::{allowed, open_in_markup, say, vault_rel};
use crate::assets;
use crate::components::clip_grid::{ClipAction, ClipBar, ClipGrid, ClipHandler, ClipTile};
use crate::components::{Button, ButtonKind, MenuItem, empty_state};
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

/// What the menu over the bar offers.
#[derive(Debug, Clone, PartialEq)]
enum Offer {
    /// Boards by file name, then a new one.
    Boards(Vec<(String, String)>),
    /// Profiles by name, then Saved.
    References(Vec<(String, String)>),
}

pub struct ClipboardPlugin {
    vault: Option<Vault>,
    clips: Vec<Clip>,
    thumbs: HashMap<PathBuf, PathBuf>,
    read_at: Option<u64>,
    /// By name, in the order they were picked.
    picked: Vec<String>,
    menu: Option<Offer>,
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
            picked: Vec::new(),
            menu: None,
        }
    }

    fn wide() -> bool {
        true
    }

    fn top(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Top {
        self.read_again(cx);
        let clear = (!self.clips.is_empty()).then(|| {
            Button::new("clip-clear", "Clear all", theme::palette(cx))
                .kind(ButtonKind::Quiet)
                .on_click(listener(cx, |this, _, _, cx| {
                    this.act(&ClipAction::ClearAll, cx)
                }))
                .into_any_element()
        });
        Top {
            end: clear,
            ..Top::default()
        }
    }

    fn page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.read_again(cx);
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
                when: when_label(&c.at),
                day: day_label(&c.at, &now),
                picked: self.picked.contains(&c.name),
            })
            .collect();
        ClipGrid::new(pal, tiles, self.handler(cx)).into_any_element()
    }

    fn float(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.picked.is_empty() {
            return None;
        }
        let menu = self.menu.as_ref().map(|m| match m {
            Offer::Boards(all) => {
                let mut items: Vec<MenuItem> = all
                    .iter()
                    .map(|(_, t)| MenuItem::new(assets::BOARDS, t.clone()))
                    .collect();
                items.push(MenuItem::new(assets::PLUS, "New board").apart());
                (ClipAction::Boards, items)
            }
            Offer::References(all) => {
                let mut items: Vec<MenuItem> = all
                    .iter()
                    .map(|(_, t)| MenuItem::new(assets::PROFILES, t.clone()))
                    .collect();
                items.push(MenuItem::new(assets::SAVED, "Only in Saved").apart());
                (ClipAction::References, items)
            }
        });
        Some(
            ClipBar {
                palette: theme::palette(cx),
                picked: self.picked.len(),
                menu,
                on: self.handler(cx),
            }
            .into_any_element(),
        )
    }

    fn key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        match key {
            "escape" if self.menu.is_some() => self.act(&ClipAction::CloseMenu, cx),
            "escape" if !self.picked.is_empty() => self.act(&ClipAction::Done, cx),
            "delete" if !self.picked.is_empty() => self.act(&ClipAction::Remove, cx),
            _ => return false,
        }
        true
    }
}

/// How a picture is given to the clipboard, by its file's name.
fn format_of(name: &str) -> ImageFormat {
    match name.rsplit_once('.') {
        Some((_, "jpg")) => ImageFormat::Jpeg,
        Some((_, "gif")) => ImageFormat::Gif,
        Some((_, "webp")) => ImageFormat::Webp,
        _ => ImageFormat::Png,
    }
}

/// `1 picture`, `3 pictures`.
fn pictures(n: usize) -> String {
    format!("{n} picture{}", if n == 1 { "" } else { "s" })
}

/// Picks one more or lets it go; with Shift, everything between it and the last one picked.
fn pick(all: &[String], picked: &mut Vec<String>, name: &str, upto: bool) {
    let at = |n: &str| all.iter().position(|a| a == n);
    let from = picked.last().and_then(|l| at(l)).filter(|_| upto);
    if let (Some(from), Some(to)) = (from, at(name)) {
        for n in &all[from.min(to)..=from.max(to)] {
            if !picked.contains(n) {
                picked.push(n.clone());
            }
        }
    } else if picked.iter().any(|p| p == name) {
        picked.retain(|p| p != name);
    } else {
        picked.push(name.to_string());
    }
}

impl ClipboardPlugin {
    fn handler(&self, cx: &mut Context<Self>) -> ClipHandler {
        Rc::new(listener(cx, |this, a: &ClipAction, _, cx| this.act(a, cx)))
    }

    fn read_again(&mut self, cx: &mut Context<Self>) {
        let generation = cx
            .try_global::<VaultGeneration>()
            .copied()
            .unwrap_or_default()
            .0;
        if self.read_at != Some(generation) {
            self.read_at = Some(generation);
            self.read(cx);
        }
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        self.clips = vault.clips();
        self.picked
            .retain(|p| self.clips.iter().any(|c| c.name == *p));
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

    fn act(&mut self, action: &ClipAction, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        cx.notify();
        match action {
            ClipAction::Pick(name, upto) => {
                let all: Vec<String> = self.clips.iter().map(|c| c.name.clone()).collect();
                pick(&all, &mut self.picked, name, *upto);
                self.menu = None;
            }
            ClipAction::Done => {
                self.picked.clear();
                self.menu = None;
            }
            ClipAction::CloseMenu => self.menu = None,
            ClipAction::DrawOn(name) => {
                if let Some(rel) = self
                    .clip(name)
                    .and_then(|c| vault_rel(vault.root(), &c.path))
                {
                    open_in_markup(&rel, cx);
                }
            }
            ClipAction::CopyOne(name) => self.copy(std::slice::from_ref(name), cx),
            ClipAction::Copy => {
                self.copy(&self.picked.clone(), cx);
                self.picked.clear();
                self.menu = None;
            }
            ClipAction::Boards => {
                self.menu = match self.menu {
                    Some(Offer::Boards(_)) => None,
                    _ => Some(Offer::Boards(boards(&vault))),
                }
            }
            ClipAction::References => {
                self.menu = match self.menu {
                    Some(Offer::References(_)) => None,
                    _ => Some(Offer::References(
                        vault
                            .profile_list()
                            .unwrap_or_default()
                            .into_iter()
                            .map(|p| (p.name, p.title))
                            .collect(),
                    )),
                }
            }
            ClipAction::Remove => {
                let gone: Vec<String> = std::mem::take(&mut self.picked);
                self.menu = None;
                self.remove(&vault, gone, cx);
            }
            ClipAction::ClearAll => {
                let gone = self.clips.iter().map(|c| c.name.clone()).collect();
                self.remove(&vault, gone, cx);
            }
            ClipAction::Choose(i) => {
                if let Some(offer) = self.menu.take() {
                    let done = match offer {
                        Offer::Boards(all) => self.to_board(&vault, all.get(*i)),
                        Offer::References(all) => self.to_references(&vault, all.get(*i)),
                    };
                    match done {
                        Ok((words, undo)) => {
                            self.picked.clear();
                            say(words, undo, cx);
                        }
                        Err(e) => say(e.to_string(), None, cx),
                    }
                }
            }
        }
    }

    fn clip(&self, name: &str) -> Option<&Clip> {
        self.clips.iter().find(|c| c.name == name)
    }

    /// One goes on the clipboard as a picture, several as files.
    fn copy(&self, names: &[String], cx: &mut Context<Self>) {
        let files: Vec<PathBuf> = names
            .iter()
            .filter_map(|n| self.clip(n).map(|c| c.path.clone()))
            .collect();
        if files.is_empty() || !allowed(cx).clipboard {
            return;
        }
        let words = match &files[..] {
            [one] => match std::fs::read(one) {
                Ok(bytes) => {
                    let format = format_of(&names[0]);
                    let image = Image::from_bytes(format, bytes);
                    cx.write_to_clipboard(ClipboardItem::new_image(&image));
                    "Copied again.".to_string()
                }
                Err(e) => format!("Couldn't read it: {e}"),
            },
            all => match crate::clipboard::copy_files(all) {
                Ok(()) => format!("Copied {}.", pictures(all.len())),
                Err(e) => e,
            },
        };
        say(words, None, cx);
    }

    fn remove(&mut self, vault: &Vault, names: Vec<String>, cx: &mut Context<Self>) {
        let all: Vec<&str> = names.iter().map(String::as_str).collect();
        match vault.remove_clips(&all) {
            Ok(op) => {
                self.read(cx);
                say(format!("Deleted {}.", pictures(names.len())), Some(op), cx);
            }
            Err(e) => say(e.to_string(), None, cx),
        }
    }

    /// Onto this board, or a new one. Gives what to say, and the change to undo.
    fn to_board(
        &self,
        vault: &Vault,
        board: Option<&(String, String)>,
    ) -> inline_core::Result<(String, Option<String>)> {
        let (slug, title) = match board {
            Some(b) => b.clone(),
            None => {
                let new = vault.new_board("Copied pictures", None, None)?;
                (new.slug, new.title)
            }
        };
        let names: Vec<&str> = self.picked.iter().map(String::as_str).collect();
        let done = vault.clips_to_board(&names, &slug)?;
        let words = format!("Added {} to {title}.", pictures(names.len()));
        Ok((words, done.op))
    }

    /// Into this profile's references, or only into Saved.
    fn to_references(
        &self,
        vault: &Vault,
        profile: Option<&(String, String)>,
    ) -> inline_core::Result<(String, Option<String>)> {
        let mut last = None;
        for c in self.picked.iter().filter_map(|n| self.clip(n)) {
            last = Some(match profile {
                Some((p, _)) => vault.save_reference(
                    p,
                    &c.title(),
                    None,
                    None,
                    Some(ImageInput::Path(c.path.clone())),
                    None,
                )?,
                None => vault.save_clip(c)?,
            });
        }
        let n = self.picked.len();
        let place = profile.map_or("Saved", |(_, title)| title);
        // Each is a change of its own, so only one can be taken back here.
        let undo = last.filter(|_| n == 1).and_then(|s| s.op);
        Ok((format!("Kept {} in {place}.", pictures(n)), undo))
    }
}

/// Every board by file name, the one changed last first.
fn boards(vault: &Vault) -> Vec<(String, String)> {
    let mut all = vault.boards();
    all.sort_by_key(|b| std::cmp::Reverse(b.modified));
    all.into_iter().map(|b| (b.slug, b.title)).collect()
}

/// Today's date, `YYYY-MM-DD`, in local time.
fn chrono_today() -> String {
    crate::notes_model::local_today()
}

fn local(at: &str) -> Option<crate::platform::LocalTime> {
    crate::model::parse_rfc3339_secs(at).and_then(crate::platform::local_time)
}

/// `14:02`; the day is over its row.
fn when_label(at: &str) -> String {
    local(at).map_or_else(
        || at.to_string(),
        |t| format!("{:02}:{:02}", t.hour, t.minute),
    )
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_picks_and_shift_picks_everything_between() {
        let all: Vec<String> = "abcdef".chars().map(String::from).collect();
        let mut on = Vec::new();
        pick(&all, &mut on, "b", false);
        pick(&all, &mut on, "e", true);
        assert_eq!(on, ["b", "c", "d", "e"]);
        pick(&all, &mut on, "c", false);
        assert_eq!(on, ["b", "d", "e"]);
        // Backwards too, and Shift with nothing picked is a plain click.
        pick(&all, &mut on, "a", true);
        assert_eq!(on.len(), 5);
        let mut none = Vec::new();
        pick(&all, &mut none, "d", true);
        assert_eq!(none, ["d"]);
    }
}
