//! The Knock page's pieces: the room, where everyone who's here stands
//! as a little animal, a line for each thing one needs from you, and a flat, quieter row for
//! an agent that worked earlier.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::components::figures::{Pose, figure};
use crate::components::{Button, ButtonKind, motion, tooltip_view};
use crate::theme::{self, Palette, TextStyled};

pub type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// How wide one agent's place in the room is at least, and the most in a row.
const PLACE_PX: f32 = 148.0;
const IN_A_ROW: usize = 5;
/// A dot of a figure in the room, on an agent's page, and in the list of earlier ones.
const ROOM_DOT: f32 = 4.5;
pub const PAGE_DOT: f32 = 3.0;
const LIST_DOT: f32 = 2.0;

/// One agent in the room.
pub struct Standing {
    pub name: SharedString,
    /// What it's working on.
    pub doing: SharedString,
    /// The tool and the project.
    pub sub: SharedString,
    pub figure: String,
    pub pose: Pose,
    /// Where it works, shown when you point at it.
    pub tip: Option<SharedString>,
    pub on_open: Option<Click>,
}

/// Everyone who's here now, standing on one floor. More than a row holds
/// stand on a second one.
#[derive(IntoElement)]
pub struct Room {
    pal: Palette,
    who: Vec<Standing>,
    /// Which of its two pictures each one shows.
    beat: usize,
}

impl Room {
    pub fn new(pal: Palette, who: Vec<Standing>, beat: usize) -> Self {
        Self { pal, who, beat }
    }
}

impl RenderOnce for Room {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.pal;
        let night = pal.mode == theme::ThemeMode::Night;
        let room = div()
            .w_full()
            .flex()
            .flex_col()
            .rounded(theme::r(12.0))
            .bg(if night { pal.surface } else { pal.control })
            .shadow(pal.shadow_key(window));
        if self.who.is_empty() {
            return room
                .py(theme::s32())
                .items_center()
                .text_token(theme::BODY)
                .text_color(pal.muted)
                .child("Nobody's here now. An agent shows up when it starts.");
        }
        let space = room_width(window);
        let fits = ((space / PLACE_PX) as usize).clamp(1, IN_A_ROW);
        let mut room = room.pb(theme::s12());
        let mut at = 0;
        let mut left = self.who.into_iter().peekable();
        while left.peek().is_some() {
            let row: Vec<Standing> = left.by_ref().take(fits).collect();
            let wide = space / fits as f32;
            let mut line = div().relative().w_full().flex().justify_center().child(
                // The floor they stand on.
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(theme::r(FLOOR_PX))
                    .h(theme::hairline(window))
                    .bg(pal.line_strong),
            );
            for a in row {
                line = line.child(standing(a, at, self.beat, wide, pal, window, cx));
                at += 1;
            }
            room = room.child(line);
        }
        room
    }
}

/// From the top of a row to the floor: a figure, its bubble, and some air.
const FLOOR_PX: f32 = 142.0;

/// The room's inside width in design px.
fn room_width(window: &Window) -> f32 {
    (theme::layout_width(window) - 2.0 * theme::KNOCK_PAD_PX).min(theme::KNOCK_COLUMN_PX) - 12.0
}

/// Words over two lines at most, each within `wide` design px, with a … when there are more.
/// GPUI cuts a centred last line at both ends instead.
fn two_lines(text: &str, wide: f32, window: &Window) -> Vec<SharedString> {
    let mut first = String::new();
    let mut words = text.split_whitespace().peekable();
    while let Some(w) = words.peek() {
        let with = if first.is_empty() {
            (*w).to_string()
        } else {
            format!("{first} {w}")
        };
        if !first.is_empty() && theme::text_width(&with, theme::SMALL, window) > wide {
            break;
        }
        first = with;
        words.next();
    }
    let rest = words.collect::<Vec<_>>().join(" ");
    [first, rest]
        .into_iter()
        .filter(|l| !l.is_empty())
        .map(|l| theme::cut_to(&l, theme::SMALL, wide, window).into())
        .collect()
}

fn standing(
    a: Standing,
    at: usize,
    beat: usize,
    wide: f32,
    pal: Palette,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let id = SharedString::from(format!("room-{}-{at}", a.name));
    let (h, on_hover) = motion::hover(id.clone(), window, cx);
    let opens = a.on_open.is_some();
    // Neighbours don't move as one.
    let second = (beat + at) % 2 == 1;
    let line = |t: SharedString, colour| {
        div()
            .w_full()
            .text_center()
            .text_color(colour)
            .line_clamp(1)
            .text_ellipsis()
            .child(t)
    };
    let el = div()
        .id(id)
        .flex_none()
        .w(theme::r(wide))
        .px(theme::s8())
        .pb(theme::s12())
        .flex()
        .flex_col()
        .items_center()
        .when(opens, |el| {
            el.cursor_pointer()
                .rounded(theme::r(12.0))
                .bg(pal.surface_hi.opacity(h * 0.55))
                .on_hover(on_hover)
        })
        .child(
            div()
                .h(theme::r(FLOOR_PX))
                .flex()
                .items_end()
                .child(figure(&a.figure, a.pose, second, ROOM_DOT, pal)),
        )
        .child(
            line(a.name, pal.text)
                .pt(theme::s12())
                .text_token(theme::BODY_STRONG),
        )
        .child(
            div()
                .w_full()
                .text_center()
                .text_token(theme::SMALL)
                .text_color(pal.ink)
                .children(
                    two_lines(&a.doing, wide - 18.0, window)
                        .into_iter()
                        .map(|t| div().w_full().whitespace_nowrap().child(t)),
                ),
        )
        .child(line(a.sub, pal.muted).text_token(theme::SMALL));
    el.when_some(a.tip, |el, t| {
        el.tooltip(move |_, cx| tooltip_view(t.clone(), None, pal, cx))
    })
    .when_some(a.on_open, |el, f| el.on_click(move |e, w, cx| f(e, w, cx)))
}

/// Something an agent needs from you: who, what, since when, and the button that does it.
#[derive(IntoElement)]
pub struct AskRow {
    pub id: SharedString,
    pub pal: Palette,
    pub name: SharedString,
    pub text: SharedString,
    pub when: SharedString,
    pub button: SharedString,
    pub on: Click,
}

impl RenderOnce for AskRow {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let (pal, on) = (self.pal, self.on);
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(theme::s12())
            .py(theme::s12())
            .border_t(theme::hairline(window))
            .border_color(pal.line)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_token(theme::SMALL_STRONG)
                            .text_color(pal.muted)
                            .child(self.name),
                    )
                    .child(
                        div()
                            .text_token(theme::BODY)
                            .text_color(pal.text)
                            .line_clamp(3)
                            .child(self.text),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(self.when),
            )
            .child(
                Button::new(self.id, self.button, pal)
                    .kind(ButtonKind::Main)
                    .on_click(move |e, w, cx| on(e, w, cx)),
            )
    }
}

/// An agent that worked earlier: flat and quieter, so it's plain it isn't working.
#[derive(IntoElement)]
pub struct PastAgentRow {
    id: SharedString,
    pal: Palette,
    name: String,
    /// Its animal, and whether it said it was done.
    figure: (String, bool),
    what: String,
    when: String,
    first: bool,
    on_open: Option<Click>,
}

impl PastAgentRow {
    pub fn new(
        id: impl Into<SharedString>,
        pal: Palette,
        name: impl Into<String>,
        figure: (String, bool),
        what: impl Into<String>,
        when: impl Into<String>,
        first: bool,
    ) -> Self {
        Self {
            id: id.into(),
            pal,
            name: name.into(),
            figure,
            what: what.into(),
            when: when.into(),
            first,
            on_open: None,
        }
    }
    pub fn on_open(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for PastAgentRow {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.pal;
        let open = self.on_open.clone();
        div()
            .id(self.id.clone())
            .w_full()
            .flex()
            .items_center()
            .gap(theme::s12())
            .py(theme::s8())
            .when(!self.first, |el| {
                el.border_t(theme::hairline(window)).border_color(pal.line)
            })
            .cursor_pointer()
            .hover(|s| s.bg(pal.surface))
            .when_some(open, |el, f| el.on_click(move |e, w, cx| f(e, w, cx)))
            .child(figure(
                &self.figure.0,
                if self.figure.1 {
                    Pose::Finished
                } else {
                    Pose::Gone
                },
                false,
                LIST_DOT,
                pal,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(theme::r(2.0))
                    .child(
                        div()
                            .text_token(theme::BODY_MEDIUM)
                            .text_color(pal.muted)
                            .child(SharedString::from(self.name)),
                    )
                    .when(!self.what.is_empty(), |el| {
                        el.child(
                            div()
                                .text_token(theme::BODY)
                                .text_color(pal.muted.opacity(0.8))
                                .truncate()
                                .child(SharedString::from(self.what)),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(SharedString::from(self.when)),
            )
    }
}
