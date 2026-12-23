//! What happened in Inline, by day: rows for everything, tiles for what was deleted, and what
//! the user declined.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, svg,
};

use crate::components::things::{corners, grid, grid_cell_px};
use crate::components::{Button, ButtonKind, keyboard_target, motion};
use crate::pictures;
use crate::theme::{self, Palette, TextStyled};

/// What a click asks for, with the line's place in its list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryAction {
    Open(usize),
    /// Undo, put back, do again or let agents save it: the line's own button.
    Does(usize),
}

pub type HistoryActions = Rc<dyn Fn(&HistoryAction, &mut Window, &mut App)>;

/// One change, or one thing that's gone.
pub struct HistoryLine {
    pub at: usize,
    pub key: SharedString,
    pub day: SharedString,
    pub time: SharedString,
    pub icon: &'static str,
    pub picture: Option<PathBuf>,
    /// The whole line in Everything, the name in Deleted.
    pub said: SharedString,
    /// Who did it, or `Undone`.
    pub who: SharedString,
    /// A note's first words, for its tile.
    pub words: SharedString,
    pub button: Option<&'static str>,
    pub opens: bool,
}

const ROW_PX: f32 = 58.0;
const THUMB_W_PX: f32 = 60.0;
const THUMB_H_PX: f32 = 40.0;
const TILE_PX: f32 = 158.0;
const TILE_MIN_W_PX: f32 = 220.0;

fn by_day(lines: Vec<HistoryLine>) -> Vec<(SharedString, Vec<HistoryLine>)> {
    let mut days: Vec<(SharedString, Vec<HistoryLine>)> = Vec::new();
    for l in lines {
        match days.last_mut() {
            Some((d, all)) if *d == l.day => all.push(l),
            _ => days.push((l.day.clone(), vec![l])),
        }
    }
    days
}

fn day(name: SharedString, pal: Palette, body: impl IntoElement) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme::s12())
        .child(
            div()
                .text_token(theme::BODY_MEDIUM)
                .text_color(pal.text)
                .child(name),
        )
        .child(body)
        .into_any_element()
}

/// A plain raised piece the page's rows lie on.
fn card(pal: Palette, window: &Window, rows: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .p(theme::s8())
        .flex()
        .flex_col()
        .rounded(theme::r_card())
        .bg(pal.surface)
        .border(theme::hairline(window))
        .border_color(pal.line)
        .children(rows)
        .into_any_element()
}

/// Everything, a card for each day.
pub fn history_rows(
    lines: Vec<HistoryLine>,
    keyboard: bool,
    on: &HistoryActions,
    pal: Palette,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    by_day(lines)
        .into_iter()
        .map(|(name, lines)| {
            let rows = lines
                .into_iter()
                .map(|l| row(l, keyboard, on, pal, window, cx))
                .collect();
            let card = card(pal, window, rows);
            day(name, pal, card)
        })
        .collect()
}

fn does(
    l: &HistoryLine,
    label: &'static str,
    kind: ButtonKind,
    on: &HistoryActions,
    pal: Palette,
) -> Button {
    let (on, does) = (on.clone(), HistoryAction::Does(l.at));
    Button::new(
        ElementId::Name(format!("history-does-{}", l.key).into()),
        label,
        pal,
    )
    .kind(kind)
    .keyboard()
    .on_click(move |_, w, cx| {
        cx.stop_propagation();
        on(&does, w, cx)
    })
}

fn row(
    l: HistoryLine,
    keyboard: bool,
    on: &HistoryActions,
    pal: Palette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = ElementId::Name(format!("history-{}", l.key).into());
    let (h, on_hover) = motion::hover(id.clone(), window, cx);
    let button = l
        .button
        .map(|label| does(&l, label, ButtonKind::Default, on, pal));
    let shown = if keyboard { 1.0 } else { h };
    let line = theme::hairline(window);
    let thumb = div()
        .relative()
        .flex_none()
        .w(theme::r(THUMB_W_PX))
        .h(theme::r(THUMB_H_PX))
        .rounded(theme::r_ctl())
        .bg(pal.surface_hi)
        .border(line)
        .border_color(pal.line)
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .map(|el| match l.picture {
            Some(p) => el.child(
                div()
                    .absolute()
                    .inset_0()
                    .child(pictures::tile(p, false))
                    .child(corners(
                        theme::mix(pal.surface, pal.surface_hi, h),
                        theme::CTL_R_PX,
                    )),
            ),
            None => el.child(
                svg()
                    .path(l.icon)
                    .size(theme::r(16.0))
                    .text_color(pal.muted),
            ),
        });
    let body = div()
        .id(id)
        .w_full()
        .h(theme::r(ROW_PX))
        .px(theme::s12())
        .flex()
        .items_center()
        .gap(theme::s16())
        .rounded(theme::r_ctl())
        .bg(pal.surface_hi.opacity(h))
        .on_hover(on_hover)
        .child(thumb)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(theme::s16())
                .overflow_hidden()
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_token(theme::BODY_MEDIUM)
                        .text_color(pal.text)
                        .child(l.said),
                )
                .child(
                    div()
                        .flex_none()
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .child(l.who),
                ),
        )
        .children(button.map(|b| div().flex_none().opacity(shown).child(b)))
        .child(
            div()
                .flex_none()
                .min_w(theme::r(54.0))
                .flex()
                .justify_end()
                .text_token(theme::SMALL)
                .text_color(pal.muted)
                .child(l.time),
        );
    if l.opens {
        let (on, open) = (on.clone(), HistoryAction::Open(l.at));
        keyboard_target(body, pal, window)
            .cursor_pointer()
            .on_click(move |_, w, cx| on(&open, w, cx))
            .into_any_element()
    } else {
        body.into_any_element()
    }
}

/// What's gone, as itself: a picture or a note's words, with its name under it.
#[allow(clippy::too_many_arguments)]
pub fn history_wall(
    lines: Vec<HistoryLine>,
    width_px: f32,
    keyboard: bool,
    on: &HistoryActions,
    pal: Palette,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let cell_px = grid_cell_px(TILE_MIN_W_PX, width_px, theme::PAPER_GAP_PX);
    by_day(lines)
        .into_iter()
        .map(|(name, lines)| {
            let cells = lines
                .into_iter()
                .map(|l| tile(l, cell_px, keyboard, on, pal, window, cx))
                .collect();
            let wall = grid(cells, TILE_MIN_W_PX, width_px, theme::PAPER_GAP_PX, false);
            day(name, pal, wall)
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn tile(
    l: HistoryLine,
    width_px: f32,
    keyboard: bool,
    on: &HistoryActions,
    pal: Palette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = ElementId::Name(format!("history-{}", l.key).into());
    let (h, on_hover) = motion::hover(id.clone(), window, cx);
    let button = l
        .button
        .map(|label| does(&l, label, ButtonKind::Main, on, pal));
    let shown = if keyboard { 1.0 } else { h };
    let line = theme::hairline(window);
    // A note says its own name on its paper, so under it is what it is.
    let (face, name): (AnyElement, SharedString) = match l.picture {
        Some(p) => (
            div()
                .absolute()
                .inset_0()
                .child(pictures::tile(p, false))
                .child(corners(pal.shell, theme::CARD_PX))
                .into_any_element(),
            l.said,
        ),
        None if l.words.is_empty() => (
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    svg()
                        .path(l.icon)
                        .size(theme::r(22.0))
                        .text_color(pal.muted),
                )
                .into_any_element(),
            l.said,
        ),
        None => (
            div()
                .absolute()
                .inset_0()
                .p(theme::s20())
                .overflow_hidden()
                .flex()
                .flex_col()
                .gap(theme::s8())
                .when(!l.said.is_empty(), |el| {
                    el.child(
                        div()
                            .text_token(theme::BODY_MEDIUM)
                            .text_color(pal.text)
                            .child(l.said),
                    )
                })
                .child(
                    div()
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .child(l.words),
                )
                .into_any_element(),
            l.who,
        ),
    };
    let time_px = theme::text_width(&l.time, theme::SMALL_MEDIUM, window);
    let name = theme::cut_to(
        &name,
        theme::SMALL_MEDIUM,
        (width_px - time_px - 14.0).max(0.0),
        window,
    );
    div()
        .id(id)
        .w_full()
        .flex()
        .flex_col()
        .gap(theme::s8())
        .on_hover(on_hover)
        .child(
            div()
                .relative()
                .w_full()
                .h(theme::r(TILE_PX))
                .rounded(theme::r_card())
                .bg(pal.surface)
                .overflow_hidden()
                .child(face)
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(theme::r_card())
                        .border(line)
                        .border_color(theme::mix(pal.line, pal.line_strong, h)),
                )
                .children(button.map(|b| {
                    div()
                        .absolute()
                        .top(theme::s8())
                        .right(theme::s8())
                        .opacity(shown)
                        .child(b)
                })),
        )
        .child(
            div()
                .w_full()
                .flex()
                .justify_between()
                .gap(theme::s12())
                .text_token(theme::SMALL_MEDIUM)
                .child(div().whitespace_nowrap().text_color(pal.text).child(name))
                .child(div().flex_none().text_color(pal.muted).child(l.time)),
        )
        .into_any_element()
}

/// What was declined: its words, where it was meant for, and the way back.
pub fn history_declined(
    lines: Vec<HistoryLine>,
    on: &HistoryActions,
    pal: Palette,
    window: &mut Window,
) -> Vec<AnyElement> {
    by_day(lines)
        .into_iter()
        .map(|(name, lines)| {
            let rows = lines
                .into_iter()
                .map(|l| {
                    let button = l
                        .button
                        .map(|label| does(&l, label, ButtonKind::Default, on, pal));
                    div()
                        .w_full()
                        .px(theme::s12())
                        .py(theme::s12())
                        .flex()
                        .items_center()
                        .gap(theme::s16())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(theme::s4())
                                .child(
                                    div()
                                        .text_token(theme::BODY)
                                        .text_color(pal.text)
                                        .child(l.said),
                                )
                                .child(
                                    div()
                                        .text_token(theme::SMALL)
                                        .text_color(pal.muted)
                                        .child(l.who),
                                ),
                        )
                        .children(button.map(|b| div().flex_none().child(b)))
                        .into_any_element()
                })
                .collect();
            let card = card(pal, window, rows);
            day(name, pal, card)
        })
        .collect()
}
