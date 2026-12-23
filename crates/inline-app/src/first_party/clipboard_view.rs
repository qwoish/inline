//! The Clipboard view: every picture you copy is kept, newest first, so an
//! earlier one is never lost. A click opens one, big and to zoom in on. With Select on, clicks
//! pick, to put them on a board, copy them, keep them as references or delete them.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    AnyElement, ClipboardItem, Context, Image, ImageFormat, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};
use inline_core::{Clip, ImageInput, Vault, size_words};
use inline_ui::plugin::{Plugin, PluginContext, PluginInfo, Top, listener};

use super::{allowed, open_in_markup, say, vault_rel};
use crate::assets;
use crate::components::clip_grid::{
    ClipAction, ClipBar, ClipGrid, ClipHandler, ClipTile, clip_menu,
};
use crate::components::picture_page::{PictureEvent, PicturePage, STEP, Zoom};
use crate::components::{Button, ButtonKind, MenuItem, PageTop, empty_state};
use crate::theme::{self, TextStyled};

pub const ID: &str = "clipboard";

/// How many pictures the page starts with, and adds with Show older. Only those near the
/// screen are read (`pictures::clip`); this is what laying them out costs.
const SHOWN: usize = 300;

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

/// The one picture that's shown big.
struct Big {
    name: String,
    /// Its own size, and its file's.
    size: (u32, u32),
    bytes: u64,
    zoom: Zoom,
    /// Where the mouse was when it was last seen holding it.
    held: Option<Point<Pixels>>,
}

pub struct ClipboardPlugin {
    vault: Option<Vault>,
    clips: Vec<Clip>,
    /// A day or a time typed after Ctrl+F: only those show.
    words: String,
    /// How many the page shows.
    shown: usize,
    read_at: Option<u64>,
    /// By name, in the order they were picked.
    picked: Vec<String>,
    /// Select is on: a click picks.
    selecting: bool,
    big: Option<Big>,
    room: Rc<Cell<(f32, f32)>>,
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
            words: String::new(),
            shown: SHOWN,
            read_at: None,
            picked: Vec::new(),
            selecting: false,
            big: None,
            room: Rc::default(),
            menu: None,
        }
    }

    fn wide() -> bool {
        true
    }

    fn top(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Top {
        self.read_again(cx);
        let pal = theme::palette(cx);
        let end = (!self.clips.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(theme::s12())
                .child(
                    Button::new("clip-clear", "Clear all", pal)
                        .kind(ButtonKind::Quiet)
                        .on_click(listener(cx, |this, _, _, cx| {
                            this.act(&ClipAction::ClearAll, cx)
                        })),
                )
                .child(
                    Button::new(
                        "clip-select",
                        if self.selecting { "Done" } else { "Select" },
                        pal,
                    )
                    .icon(assets::CHECK)
                    .selected(self.selecting)
                    .keyboard()
                    .on_click(listener(cx, |this, _, _, cx| {
                        this.act(&ClipAction::Select, cx)
                    })),
                )
                .into_any_element()
        });
        Top {
            end,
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
            .shown_clips()
            .take(self.shown)
            .map(|c| ClipTile {
                name: c.name.clone(),
                path: c.path.clone(),
                when: when_label(&c.at),
                day: day_label(&c.at, &now),
                picked: self.picked.contains(&c.name),
            })
            .collect();
        ClipGrid::new(pal, tiles, self.selecting, self.handler(cx))
            .older(self.shown_clips().count().saturating_sub(self.shown))
            .into_any_element()
    }

    fn float(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.big.is_none() && !self.selecting {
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
        if self.big.is_some() {
            return self.big_page(menu.map(|(_, items)| items), window, cx);
        }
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

    fn find(&mut self, words: &str, cx: &mut Context<Self>) -> Option<usize> {
        self.words = words.to_string();
        cx.notify();
        Some(self.shown_clips().count())
    }

    fn key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        match key {
            "escape" if self.menu.is_some() => self.act(&ClipAction::CloseMenu, cx),
            "escape" if self.big.is_some() => self.act(&ClipAction::Back, cx),
            "escape" if self.selecting => self.act(&ClipAction::Done, cx),
            "delete" if !self.wanted().is_empty() => self.act(&ClipAction::Remove, cx),
            "ctrl-c" if !self.wanted().is_empty() => self.act(&ClipAction::Copy, cx),
            _ if self.big.is_some() => {
                let look = match key {
                    "left" => PictureEvent::Turn(false),
                    "right" => PictureEvent::Turn(true),
                    "0" => PictureEvent::Whole,
                    "+" | "=" => PictureEvent::Zoom(STEP, (0.0, 0.0)),
                    "-" => PictureEvent::Zoom(1.0 / STEP, (0.0, 0.0)),
                    _ => return false,
                };
                self.look(&look, cx);
            }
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
    /// The ones the page has now: all of them, or those of the day or time typed.
    fn shown_clips(&self) -> impl Iterator<Item = &Clip> {
        let now = chrono_today();
        self.clips.iter().filter(move |c| {
            self.words.is_empty()
                || crate::components::find_bar::matches(
                    &self.words,
                    &format!("{} {}", day_label(&c.at, &now), when_label(&c.at)),
                )
        })
    }

    fn handler(&self, cx: &mut Context<Self>) -> ClipHandler {
        Rc::new(listener(cx, |this, a: &ClipAction, _, cx| this.act(a, cx)))
    }

    /// What an action is for: the big picture, or the ones picked.
    fn wanted(&self) -> Vec<String> {
        match &self.big {
            Some(b) => vec![b.name.clone()],
            None => self.picked.clone(),
        }
    }

    fn open(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(path) = self.clip(name).map(|c| c.path.clone()) else {
            return;
        };
        match image::image_dimensions(&path) {
            Ok(size) => {
                self.menu = None;
                self.big = Some(Big {
                    name: name.to_string(),
                    size,
                    bytes: path.metadata().map_or(0, |m| m.len()),
                    zoom: Zoom::default(),
                    held: None,
                });
            }
            Err(e) => say(format!("Couldn't read it: {e}"), None, cx),
        }
    }

    /// Where the big one is among those shown.
    fn place(&self) -> Option<usize> {
        let name = &self.big.as_ref()?.name;
        self.clips.iter().position(|c| c.name == *name)
    }

    fn look(&mut self, e: &PictureEvent, cx: &mut Context<Self>) {
        cx.notify();
        let room = self.room.get();
        let Some(big) = &mut self.big else {
            return;
        };
        let size = (big.size.0 as f32, big.size.1 as f32);
        match e {
            PictureEvent::Zoom(by, at) => big.zoom.go(*by, *at, size, room),
            PictureEvent::Flip(at) => {
                big.held = None;
                big.zoom.flip(*at, size, room);
            }
            PictureEvent::Whole => big.zoom = Zoom::default(),
            PictureEvent::Hold(at) => big.held = big.zoom.is_in().then_some(*at),
            PictureEvent::Drag(to) => {
                if let Some(from) = big.held.replace(*to) {
                    let by = *to - from;
                    big.zoom
                        .slide((f32::from(by.x), f32::from(by.y)), size, room);
                }
            }
            PictureEvent::LetGo => big.held = None,
            PictureEvent::Turn(on) => {
                let to = self
                    .place()
                    .and_then(|i| if *on { Some(i + 1) } else { i.checked_sub(1) })
                    .and_then(|i| self.clips.get(i))
                    .map(|c| c.name.clone());
                if let Some(name) = to {
                    self.open(&name, cx);
                }
            }
            PictureEvent::DrawOn => {
                let name = big.name.clone();
                self.act(&ClipAction::DrawOn(name), cx);
            }
            PictureEvent::Boards => self.act(&ClipAction::Boards, cx),
            PictureEvent::References => self.act(&ClipAction::References, cx),
        }
    }

    /// The big picture over the page, as a page of its own.
    fn big_page(
        &self,
        menu: Option<Vec<MenuItem>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let big = self.big.as_ref()?;
        let clip = self.clip(&big.name)?;
        let at = self.place()?;
        let pal = theme::palette(cx);
        let on = self.handler(cx);
        let does = |a: ClipAction| {
            let on = on.clone();
            move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut gpui::App| on(&a, w, cx)
        };
        let quiet = |id: &'static str, label: &'static str| {
            Button::new(id, label, pal)
                .kind(ButtonKind::Quiet)
                .keyboard()
        };
        let day = day_label(&clip.at, &chrono_today());
        let about = format!(
            "{} \u{d7} {} \u{b7} {}",
            big.size.0,
            big.size.1,
            size_words(big.bytes)
        );
        let shown = clip.path.clone();
        let top = PageTop::new(pal, format!("{day}, {}", when_label(&clip.at)))
            .before(quiet("clip-back", "\u{2190} Clipboard").on_click(does(ClipAction::Back)))
            .beside(
                div()
                    .text_token(theme::BODY)
                    .text_color(pal.muted)
                    .child(about),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(theme::s12())
                    .child(quiet("clip-big-remove", "Delete").on_click(does(ClipAction::Remove)))
                    .child(
                        quiet("clip-big-show", "Show in folder").on_click(move |_, _, cx| {
                            if allowed(cx).file_picker
                                && let Err(e) = crate::platform::select_in_explorer(&shown)
                            {
                                say(e, None, cx);
                            }
                        }),
                    )
                    .child(quiet("clip-big-copy", "Copy").on_click(does(ClipAction::Copy))),
            );
        let look = on.clone();
        let page = PicturePage {
            palette: pal,
            path: clip.path.clone(),
            size: big.size,
            zoom: big.zoom,
            held: big.held.is_some(),
            around: (at > 0, at + 1 < self.clips.len()),
            room: self.room.clone(),
            on: Rc::new(move |e: &PictureEvent, w, cx| look(&ClipAction::Look(e.clone()), w, cx)),
        };
        let close = does(ClipAction::CloseMenu);
        Some(
            div()
                .id("clip-big")
                .absolute()
                .inset_0()
                .occlude()
                .bg(pal.shell)
                .rounded_tl(theme::r_page())
                .flex()
                .flex_col()
                .child(top)
                .child(page)
                .when_some(menu, |el, items| {
                    el.child(
                        div()
                            .id("clip-menu-layer")
                            .absolute()
                            .inset_0()
                            .occlude()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_end()
                            .pb(theme::r(70.0))
                            .on_click(close)
                            .child(clip_menu(items, &on, pal, window)),
                    )
                })
                .into_any_element(),
        )
    }

    fn read_again(&mut self, cx: &mut Context<Self>) {
        let generation = cx
            .try_global::<VaultGeneration>()
            .copied()
            .unwrap_or_default()
            .0;
        if self.read_at != Some(generation) {
            self.read_at = Some(generation);
            self.read();
        }
    }

    fn read(&mut self) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        self.clips = vault.clips();
        self.picked
            .retain(|p| self.clips.iter().any(|c| c.name == *p));
        if self.place().is_none() {
            self.big = None;
        }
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
                self.selecting = true;
                self.menu = None;
            }
            ClipAction::Done => self.done(),
            ClipAction::Select if self.selecting => self.done(),
            ClipAction::Select => self.selecting = true,
            ClipAction::Open(name) => self.open(name, cx),
            ClipAction::Back => {
                self.big = None;
                self.menu = None;
            }
            ClipAction::Look(e) => self.look(e, cx),
            ClipAction::Older => self.shown += SHOWN,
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
                self.copy(&self.wanted(), cx);
                self.done();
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
                let gone = self.wanted();
                // The big one makes way for the next, or the one before it.
                let next = self.place().and_then(|i| {
                    let near = self
                        .clips
                        .get(i + 1)
                        .or_else(|| self.clips.get(i.checked_sub(1)?));
                    near.map(|c| c.name.clone())
                });
                self.done();
                self.remove(&vault, gone, cx);
                if let Some(name) = next {
                    self.open(&name, cx);
                }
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
                            self.done();
                            say(words, undo, cx);
                        }
                        Err(e) => say(e.to_string(), None, cx),
                    }
                }
            }
        }
    }

    /// Lets go of what's picked, and Select with it.
    fn done(&mut self) {
        self.picked.clear();
        self.selecting = false;
        self.menu = None;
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
                self.read();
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
        let wanted = self.wanted();
        let names: Vec<&str> = wanted.iter().map(String::as_str).collect();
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
        let wanted = self.wanted();
        for c in wanted.iter().filter_map(|n| self.clip(n)) {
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
        let n = wanted.len();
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
