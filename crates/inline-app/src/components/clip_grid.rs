//! The Clipboard page: copied pictures newest first under day headings. A click opens one;
//! with Select on, clicks pick, and a bar has what to do with them.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, svg,
};
use inline_core::Target;

use crate::assets;
use crate::components::picture_page::PictureEvent;
use crate::components::things::grid;
use crate::components::{
    ActionMenu, Button, ButtonKind, IndexHandler, MenuItem, float_panel, keyboard_target, motion,
};
use crate::drag_out::{DragsOut, Files};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone, PartialEq)]
pub enum ClipAction {
    /// Shows it big, on a page of its own.
    Open(String),
    /// Clicks pick from here on, or open again.
    Select,
    /// Back from the big one to all of them.
    Back,
    Look(PictureEvent),
    /// A click on a picture, with Shift for all of them up to it.
    Pick(String, bool),
    /// On the picture that's pointed at.
    CopyOne(String),
    DrawOn(String),
    /// On what's picked.
    Boards,
    Copy,
    References,
    Remove,
    /// Lets go of what's picked.
    Done,
    /// Which one in the menu that's open.
    Choose(usize),
    CloseMenu,
    ClearAll,
    /// Shows more of the older ones.
    Older,
}

pub struct ClipTile {
    pub name: String,
    pub path: PathBuf,
    pub when: String,
    pub day: SharedString,
    pub picked: bool,
    /// What a file dragged out of here is called.
    pub title: String,
}

pub type ClipHandler = Rc<dyn Fn(&ClipAction, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ClipGrid {
    palette: Palette,
    tiles: Vec<ClipTile>,
    /// Select is on: a click picks.
    selecting: bool,
    /// How many older ones aren't shown.
    older: usize,
    on: ClipHandler,
}

impl ClipGrid {
    pub fn new(palette: Palette, tiles: Vec<ClipTile>, selecting: bool, on: ClipHandler) -> Self {
        Self {
            palette,
            tiles,
            selecting,
            older: 0,
            on,
        }
    }

    pub fn older(mut self, n: usize) -> Self {
        self.older = n;
        self
    }
}

/// A picture's height, how narrow it gets, and the room between two, in design px.
const TILE_PX: f32 = 166.0;
const TILE_MIN_W_PX: f32 = 250.0;
const TILE_GAP_PX: f32 = 14.0;
/// The ring round a picked one: how thick, and how far outside.
const RING_PX: f32 = 2.0;
const RING_OUT_PX: f32 = 4.0;

impl RenderOnce for ClipGrid {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let width = theme::layout_width(window) - 2.0 * theme::PAGE_EDGE_PX;
        let older = (self.older > 0).then(|| {
            let on = self.on.clone();
            Button::new("clip-older", format!("Show older ({})", self.older), pal)
                .kind(ButtonKind::Quiet)
                .on_click(move |_, w, cx| on(&ClipAction::Older, w, cx))
        });
        let mut days: Vec<(SharedString, Vec<AnyElement>)> = Vec::new();
        // Dragged out, a picked one takes the others along.
        let picked: Rc<Files> = Rc::new(
            self.tiles
                .iter()
                .filter(|t| t.picked)
                .map(|t| (t.path.clone(), t.title.clone()))
                .collect(),
        );
        for t in self.tiles {
            let day = t.day.clone();
            let cell = tile(t, &picked, self.selecting, &self.on, pal, window, cx);
            match days.last_mut() {
                Some((d, cells)) if *d == day => cells.push(cell),
                _ => days.push((day, vec![cell])),
            }
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::r(26.0))
            .children(days.into_iter().map(|(day, cells)| {
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(theme::r(11.0))
                    .child(
                        div()
                            .text_token(theme::BODY_MEDIUM)
                            .text_color(pal.muted)
                            .child(day),
                    )
                    .child(grid(cells, TILE_MIN_W_PX, width, TILE_GAP_PX, false))
            }))
            .children(older.map(|b| div().flex().justify_center().child(b)))
            // Room for the bar over the last row.
            .child(div().h(theme::r(64.0)))
    }
}

fn tile(
    t: ClipTile,
    all_picked: &Rc<Files>,
    selecting: bool,
    on: &ClipHandler,
    pal: Palette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = ElementId::Name(format!("clip-{}", t.name).into());
    let (h, on_hover) = motion::hover(id.clone(), window, cx);
    let light = theme::on_picture();
    let line = theme::hairline(window);
    let (pick, name) = (on.clone(), t.name.clone());
    // What a click on these words does to this one picture; the picture isn't picked by it.
    let word = |label: &'static str, does: ClipAction, window: &mut Window, cx: &mut App| {
        let id = ElementId::Name(format!("clip-{label}-{}", t.name).into());
        let (wh, on_hover) = motion::hover(id.clone(), window, cx);
        let on = on.clone();
        div()
            .id(id)
            .px(theme::r(9.0))
            .py(theme::r(4.0))
            .rounded(theme::r_ctl())
            .bg(light.opacity(0.2 * wh))
            .on_hover(on_hover)
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                on(&does, window, cx)
            })
            .child(label)
    };
    let foot = (h > 0.0 && !selecting).then(|| {
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(theme::r(74.0))
            .opacity(h)
            .bg(theme::foot_fade())
            .pl(theme::s12())
            .pr(theme::r(5.0))
            .pb(theme::r(6.0))
            .flex()
            .items_end()
            .text_token(theme::SMALL_MEDIUM)
            .text_color(light)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .py(theme::r(4.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_color(light.opacity(0.82))
                    .child(SharedString::from(t.when.clone())),
            )
            .child(word(
                "Copy",
                ClipAction::CopyOne(t.name.clone()),
                window,
                cx,
            ))
            .child(word(
                "Draw on it",
                ClipAction::DrawOn(t.name.clone()),
                window,
                cx,
            ))
    });
    let tick = selecting
        .then(|| pick_tick(t.picked, pal).opacity(if t.picked { 1.0 } else { 0.6 + 0.4 * h }));
    let alone = (t.path.clone(), t.title.clone());
    let along = t.picked.then(|| all_picked.clone());
    keyboard_target(div().id(id), pal, window)
        .drags_out(move || {
            along
                .as_deref()
                .cloned()
                .unwrap_or_else(|| vec![alone.clone()])
        })
        .relative()
        .w_full()
        .h(theme::r(TILE_PX))
        .cursor_pointer()
        .on_hover(on_hover)
        .on_click(move |ev, window, cx| {
            let m = ev.modifiers();
            // Shift or Ctrl starts picking without Select, as in Explorer.
            let does = if selecting || m.shift || m.control {
                ClipAction::Pick(name.clone(), m.shift)
            } else {
                ClipAction::Open(name.clone())
            };
            pick(&does, window, cx)
        })
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(theme::r_card())
                .bg(pal.surface_hi)
                .overflow_hidden()
                .child(crate::pictures::clip(t.path))
                .children(foot)
                .child(crate::components::things::corners(
                    pal.shell,
                    theme::CARD_PX,
                )),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(theme::r_card())
                .border(line)
                .border_color(theme::mix(pal.line, pal.line_strong, h)),
        )
        .children(tick)
        .when(t.picked, |el| {
            el.child(
                div()
                    .absolute()
                    .inset(theme::r(-RING_OUT_PX))
                    .rounded(theme::r(theme::CARD_PX + RING_OUT_PX))
                    .border(theme::r(RING_PX))
                    .border_color(pal.accent),
            )
        })
        .into_any_element()
}

/// Picks one more or lets it go; with Shift, everything between it and the last one picked.
pub fn pick(all: &[String], picked: &mut Vec<String>, name: &str, upto: bool) {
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

/// In a picture's corner while picking: a tick when it's picked, else a ring to tick.
pub fn pick_tick(picked: bool, pal: Palette) -> gpui::Div {
    div()
        .absolute()
        .top(theme::r(9.0))
        .right(theme::r(9.0))
        .size(theme::r(24.0))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .map(|el| {
            if picked {
                el.bg(pal.accent).child(
                    svg()
                        .path(assets::CHECK)
                        .size(theme::r(13.0))
                        .text_color(pal.on_accent),
                )
            } else {
                el.bg(theme::over_photo())
                    .border(theme::r(1.5))
                    .border_color(theme::on_picture().opacity(0.85))
            }
        })
}

/// The boards or profiles to choose from, over the button that asked.
pub fn clip_menu(
    items: Vec<MenuItem>,
    on: &ClipHandler,
    pal: Palette,
    window: &Window,
) -> AnyElement {
    let on = on.clone();
    let choose: IndexHandler = Rc::new(move |i: &usize, w, cx| on(&ClipAction::Choose(*i), w, cx));
    div()
        .id("clip-menu")
        .mb(theme::s8())
        .max_h(theme::r(430.0))
        .overflow_y_scroll()
        .occlude()
        .rounded(theme::r_panel())
        .shadow(pal.shadow_float(window))
        .child(ActionMenu::new("clip-menu-items", pal, items).on_select(choose))
        .into_any_element()
}

/// The places a picture can be kept in as a reference, for a menu: projects, then profiles.
/// `also` says a project only gets a copy, in a menu that moves things.
pub fn reference_items(places: &[(Target, String)], also: bool) -> Vec<MenuItem> {
    let project = |t: &Target| matches!(t, Target::Project(_));
    let mut before = None;
    places
        .iter()
        .map(|(to, title)| {
            let item = match to {
                Target::Project(_) if also => {
                    MenuItem::new(assets::PROJECTS, format!("Also in {title}"))
                }
                Target::Project(_) => MenuItem::new(assets::PROJECTS, title.clone()),
                _ => MenuItem::new(assets::PROFILES, title.clone()),
            };
            let new_kind = before
                .replace(project(to))
                .is_some_and(|b| b != project(to));
            if new_kind { item.apart() } else { item }
        })
        .collect()
}

/// What's done with the pictures picked, floating over the foot of the page, with the menu
/// one of its buttons opens.
#[derive(IntoElement)]
pub struct ClipBar {
    pub palette: Palette,
    pub picked: usize,
    /// What it says while nothing is picked.
    pub hint: &'static str,
    /// What's picked can go on a board.
    pub board: bool,
    /// The words on the button that keeps it as a reference, when it can be one.
    pub keep: Option<&'static str>,
    pub remove: &'static str,
    /// The boards, projects or profiles to choose from, and which button it belongs to.
    pub menu: Option<(ClipAction, Vec<MenuItem>)>,
    pub on: ClipHandler,
}

impl RenderOnce for ClipBar {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let on = self.on;
        let does = |a: ClipAction| {
            let on = on.clone();
            move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut App| on(&a, w, cx)
        };
        let open = self.menu.as_ref().map(|(a, _)| a.clone());
        let button = |id: &'static str, label: &'static str, kind: ButtonKind, a: ClipAction| {
            Button::new(id, label, pal)
                .kind(kind)
                .selected(open.as_ref() == Some(&a))
                .on_click(does(a))
        };
        let menu = self
            .menu
            .map(|(_, items)| clip_menu(items, &on, pal, window));
        let has_menu = menu.is_some();
        let roomy = theme::layout_width(window) > 860.0;
        let bar = float_panel(pal, window)
            .id("clip-bar")
            // The wheel still turns the page behind it.
            .block_mouse_except_scroll()
            .p(theme::r(6.0))
            .pl(theme::s16())
            .flex()
            .items_center()
            .gap(theme::r(6.0))
            .text_token(theme::BODY_MEDIUM)
            .text_color(pal.text)
            .child(
                div()
                    .mr(theme::s12())
                    .whitespace_nowrap()
                    .child(SharedString::from(match self.picked {
                        0 => self.hint.to_string(),
                        n => format!("{n} picked"),
                    })),
            )
            // Said where it's needed: nothing else on the page shows that you can.
            .when(self.picked > 0 && roomy, |el| {
                el.child(
                    div()
                        .mr(theme::s12())
                        .whitespace_nowrap()
                        .text_color(pal.muted)
                        .child(match self.picked {
                            1 => "Drag it into any app",
                            _ => "Drag one and they all come along",
                        }),
                )
            })
            .when(self.picked > 0, |el| {
                el.when(self.board, |el| {
                    el.child(button(
                        "clip-board",
                        "Add to board",
                        ButtonKind::Main,
                        ClipAction::Boards,
                    ))
                })
                .child(button(
                    "clip-copy",
                    "Copy",
                    ButtonKind::Default,
                    ClipAction::Copy,
                ))
                .when_some(self.keep, |el, words| {
                    el.child(button(
                        "clip-reference",
                        words,
                        ButtonKind::Default,
                        ClipAction::References,
                    ))
                })
                .child(button(
                    "clip-remove",
                    self.remove,
                    ButtonKind::Quiet,
                    ClipAction::Remove,
                ))
            })
            .child(button(
                "clip-done",
                "Cancel",
                ButtonKind::Quiet,
                ClipAction::Done,
            ));
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_end()
            .pb(theme::r(26.0))
            // A press anywhere else closes the menu first.
            .when(has_menu, |el| {
                let on = on.clone();
                el.child(
                    div()
                        .id("clip-menu-layer")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_click(move |_, w, cx| on(&ClipAction::CloseMenu, w, cx)),
                )
            })
            .children(menu)
            .child(bar)
    }
}
