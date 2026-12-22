//! The page a recording plays on, in the Recorder's own style: the video first and big, its
//! film in a well under it with a red line where you are, and raised keys. Cutting happens on
//! that film: a cut leaves a gap, and a piece that's left out goes dim.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Bounds, CursorStyle, DispatchPhase, ImageSource, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit,
    ParentElement, Pixels, RenderImage, RenderOnce, SharedString, StatefulInteractiveElement,
    Styled, StyledImage, Window, canvas, div, img, prelude::FluentBuilder, relative, svg,
};
use inline_core::{Piece, clock_words};
use inline_ui::assets;

use crate::components::recorder::preview_size;
use crate::components::{keyboard_target, motion, raised, sunk};
use crate::theme::{self, Palette, TextStyled};

/// How many stills the film is made of.
pub const STILLS: usize = 14;
/// The film's height, and the well's room around it.
const FILM: f32 = 60.0;
const FILM_PAD: f32 = 7.0;
/// The gap a cut leaves.
const GAP: f32 = 5.0;
const PIECE_CORNER: f32 = 7.0;
const KEY: f32 = 42.0;
/// Between the video and what's under it, and under that.
const BETWEEN: f32 = 16.0;
const LEAST_HIGH: f32 = 120.0;

#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEvent {
    Play,
    /// The red line is taken there, in seconds, and held.
    Hold(f64),
    LetGo,
    Cut,
    /// Leaves a piece out, or takes it back in.
    Flip(usize),
    /// The mouse is on this piece.
    Point(Option<usize>),
    Undo,
    Sound,
    CopyFrame,
}

pub type PlayerHandler = Rc<dyn Fn(&PlayerEvent, &mut Window, &mut App)>;

#[derive(Clone, Default)]
pub struct PlayerLook {
    pub picture: Option<Arc<RenderImage>>,
    /// The video's own size.
    pub size: (u32, u32),
    /// Why there's no picture.
    pub trouble: Option<String>,
    pub at: f64,
    pub length: f64,
    pub playing: bool,
    pub has_sound: bool,
    pub quiet: bool,
    pub stills: Vec<Option<Arc<RenderImage>>>,
    pub pieces: Vec<Piece>,
    pub can_undo: bool,
    pub pointed: Option<usize>,
    pub held: bool,
    /// How long what stays is.
    pub stays: f64,
}

impl PlayerLook {
    fn leaves_out(&self) -> bool {
        self.pieces.iter().any(|p| !p.kept)
    }

    /// What to do next, in one line under the keys.
    fn hint(&self) -> String {
        if self.leaves_out() {
            format!(
                "{} of {} stays.",
                clock_words(self.stays),
                clock_words(self.length)
            )
        } else if self.pieces.len() > 1 {
            "Point at a piece and drop it, or press Delete for the one under the line.".into()
        } else {
            "B cuts at the red line. Drag the line to where you want it.".into()
        }
    }
}

#[derive(IntoElement)]
pub struct PlayerPage {
    pub palette: Palette,
    pub look: PlayerLook,
    pub on: PlayerHandler,
    pub room: Rc<Room>,
}

/// What the page measured last time it was drawn, in the window's pixels: the video is as big
/// as what's left over, however the keys and the top wrap.
#[derive(Default)]
pub struct Room {
    page: Cell<f32>,
    foot: Cell<f32>,
    /// How big the video came out, in design px.
    pub drawn: Cell<(f32, f32)>,
}

/// Writes down how tall what it's in is, and draws again when that changed.
fn measures(room: Rc<Room>, which: fn(&Room) -> &Cell<f32>) -> impl IntoElement {
    canvas(
        move |b, window, _| {
            let high = f32::from(b.size.height);
            if (which(&room).replace(high) - high).abs() > 0.5 {
                window.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}

fn share(at: f64, length: f64) -> f32 {
    if length > 0.0 {
        (at / length).clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

/// The moment under the mouse.
fn moment(x: Pixels, film: Bounds<Pixels>, length: f64) -> f64 {
    let along = f32::from(x - film.left()) / f32::from(film.size.width).max(1.0);
    length * along.clamp(0.0, 1.0) as f64
}

impl RenderOnce for PlayerPage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let look = self.look;
        let on = self.on;
        let across = theme::layout_width(window) - 2.0 * theme::PAGE_EDGE_PX;
        let one = f32::from(theme::to_pixels(window, 1.0)).max(0.01);
        let left = (self.room.page.get() - self.room.foot.get()) / one - 2.0 * BETWEEN;
        let high = left.max(LEAST_HIGH);
        let size = if look.size.0 > 0 { look.size } else { (16, 9) };
        let (w, h) = preview_size(size, (across, high));
        self.room.drawn.set((w, h));

        let press = on.clone();
        let video = div()
            .id("player-video")
            .w(theme::r(w))
            .h(theme::r(h))
            .flex_none()
            .rounded(theme::r_panel())
            .bg(pal.well)
            .shadow(pal.shadow_raised(window))
            .flex()
            .items_center()
            .justify_center()
            .map(|el| match (&look.trouble, &look.picture) {
                (Some(why), _) => el.child(
                    div()
                        .px(theme::s24())
                        .text_token(theme::BODY)
                        .text_color(pal.muted)
                        .child(SharedString::from(why.clone())),
                ),
                (None, Some(picture)) => el
                    .on_click(move |_, w, cx| press(&PlayerEvent::Play, w, cx))
                    .child(
                        img(ImageSource::Render(picture.clone()))
                            .size_full()
                            .rounded(theme::r_panel())
                            .object_fit(ObjectFit::Fill),
                    ),
                _ => el,
            });

        let does = |e: PlayerEvent| {
            let on = on.clone();
            move |w: &mut Window, cx: &mut App| on(&e, w, cx)
        };
        let play = Key::new("play", if look.playing { "Pause" } else { "Play" }, pal)
            .icon(if look.playing {
                assets::PAUSE
            } else {
                assets::PLAY
            })
            .least(104.0)
            .letter("Space")
            .on(does(PlayerEvent::Play));
        let time = div()
            .min_w(theme::r(104.0))
            .flex()
            .justify_center()
            .text_token(theme::BODY_MEDIUM)
            .text_color(pal.text)
            .child(SharedString::from(clock_words(look.at)))
            .child(
                div()
                    .text_color(pal.muted)
                    .child(SharedString::from(format!(
                        "\u{a0}of {}",
                        clock_words(look.length)
                    ))),
            );
        let keys = [
            Key::new("cut", "Cut", pal)
                .letter("B")
                .on(does(PlayerEvent::Cut)),
            Key::new("undo", "Undo", pal)
                .off(!look.can_undo)
                .on(does(PlayerEvent::Undo)),
            Key::new(
                "sound",
                match (look.has_sound, look.quiet) {
                    (false, _) => "No sound",
                    (true, true) => "Sound off",
                    (true, false) => "Sound on",
                },
                pal,
            )
            .least(104.0)
            .off(!look.has_sound)
            .on(does(PlayerEvent::Sound)),
            Key::new("frame", "Copy this frame", pal).on(does(PlayerEvent::CopyFrame)),
        ];
        let hint = look.hint();

        let foot = div()
            .relative()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(theme::r(BETWEEN))
            .child(measures(self.room.clone(), |r| &r.foot))
            .when(look.trouble.is_none(), |el| {
                el.child(film(&look, &on, pal, window, cx))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_center()
                            .gap(theme::s12())
                            .child(play)
                            .child(time)
                            .children(keys),
                    )
                    .child(
                        div()
                            .text_token(theme::SMALL_NOTE)
                            .text_color(pal.muted)
                            .child(SharedString::from(hint)),
                    )
            });
        div()
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .px(theme::r(theme::PAGE_EDGE_PX))
            .flex()
            .flex_col()
            .items_center()
            .gap(theme::r(BETWEEN))
            .child(measures(self.room, |r| &r.page))
            .child(video)
            .child(foot)
    }
}

/// The film: stills side by side, cut into its pieces, and the red line.
fn film(
    look: &PlayerLook,
    on: &PlayerHandler,
    pal: Palette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let length = look.length;
    let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::default();
    let n = look.pieces.len();

    let count = look.stills.len().max(1) as f32;
    let stills = div()
        .absolute()
        .inset_0()
        .children(look.stills.iter().enumerate().map(|(i, s)| {
            // Each reaches a little under the next: two edges in one place leave a line of
            // what's behind them.
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(i as f32 / count))
                .right(relative(1.0 - (i as f32 + 1.0) / count))
                .mr(theme::r(-2.0))
                .overflow_hidden()
                .when_some(s.clone(), |el, s| {
                    el.child(
                        img(ImageSource::Render(s))
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    )
                })
        }));

    let half = GAP / 2.0;
    let pieces = look.pieces.iter().enumerate().map(|(i, p)| {
        let (from, to) = (share(p.from, length), share(p.to, length));
        // The two ends of the film aren't cuts.
        let (l, r) = (
            if i == 0 { 0.0 } else { half },
            if i + 1 == n { 0.0 } else { half },
        );
        let ring = half + 1.0;
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(relative(from))
            .right(relative(1.0 - to))
            .when(!p.kept, |el| {
                el.child(div().absolute().inset_0().bg(pal.well.opacity(0.78)))
            })
            .when(l > 0.0, |el| {
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(theme::r(l))
                        .bg(pal.well),
                )
            })
            .when(r > 0.0, |el| {
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .w(theme::r(r))
                        .bg(pal.well),
                )
            })
            // Its corners, in the well's colour over the film.
            .child(
                div()
                    .absolute()
                    .top(theme::r(-ring))
                    .bottom(theme::r(-ring))
                    .left(theme::r(l - ring))
                    .right(theme::r(r - ring))
                    .border(theme::r(ring))
                    .border_color(pal.well)
                    .rounded(theme::r(PIECE_CORNER + ring)),
            )
    });

    let line = div()
        .absolute()
        .top(theme::r(-FILM_PAD))
        .bottom(theme::r(-FILM_PAD))
        .left(relative(share(look.at, length)))
        .ml(theme::r(-1.0))
        .w(theme::r(2.0))
        .rounded(theme::r(1.0))
        .bg(pal.badge)
        .child(
            div()
                .absolute()
                .top(theme::r(-3.0))
                .left(theme::r(-4.0))
                .size(theme::r(10.0))
                .rounded_full()
                .bg(pal.badge),
        );

    // What the piece under the mouse can do, on the piece.
    let key = look
        .pointed
        .filter(|_| n > 1 && !look.held)
        .and_then(|i| look.pieces.get(i).map(|p| (i, *p)))
        .map(|(i, p)| {
            let middle = share((p.from + p.to) / 2.0, length);
            let on = on.clone();
            let id = SharedString::from("player-piece");
            let (t, hover) = motion::hover(id.clone(), window, cx);
            let key = div()
                .id(id)
                .h(theme::r(30.0))
                .px(theme::s12())
                .rounded(theme::r(9.0))
                .flex()
                .items_center()
                .whitespace_nowrap()
                .cursor_pointer()
                .text_token(theme::SMALL_MEDIUM)
                .text_color(pal.text);
            // As wide as the longest of the two, so it can be centred without measuring.
            let wide = 104.0;
            div()
                .absolute()
                .top(theme::r((FILM - 30.0) / 2.0))
                .left(relative(middle))
                .ml(theme::r(-wide / 2.0))
                .w(theme::r(wide))
                .flex()
                .justify_center()
                .child(
                    raised(key, pal, window)
                        .bg(theme::mix(pal.control, pal.control_hi, t))
                        .on_hover(hover)
                        // The film under it isn't pressed too.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, w, cx| on(&PlayerEvent::Flip(i), w, cx))
                        .child(if p.kept { "Drop" } else { "Bring back" }),
                )
        });

    let watch = {
        let (seen, on, held, pointed) = (bounds.clone(), on.clone(), look.held, look.pointed);
        let pieces = look.pieces.clone();
        canvas(
            move |b, _, _| {
                seen.set(b);
                b
            },
            move |b, _, window, _| {
                let (go, pieces) = (on.clone(), pieces.clone());
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let at = moment(e.position.x, b, length);
                    if held && e.pressed_button == Some(MouseButton::Left) {
                        go(&PlayerEvent::Hold(at), w, cx);
                        return;
                    }
                    let on = b.contains(&e.position).then(|| {
                        pieces
                            .iter()
                            .position(|p| at < p.to)
                            .unwrap_or(pieces.len().saturating_sub(1))
                    });
                    if on != pointed {
                        go(&PlayerEvent::Point(on), w, cx);
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, w, cx| {
                    if phase == DispatchPhase::Bubble && held {
                        on(&PlayerEvent::LetGo, w, cx);
                    }
                });
            },
        )
        .absolute()
        .size_full()
    };

    let press = on.clone();
    let film = div()
        .id("player-film")
        .relative()
        .w_full()
        .h(theme::r(FILM))
        .cursor(CursorStyle::PointingHand)
        .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, w, cx| {
            let at = moment(e.position.x, bounds.get(), length);
            press(&PlayerEvent::Hold(at), w, cx);
        })
        .child(
            div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .rounded(theme::r(PIECE_CORNER))
                .child(stills)
                .children(pieces),
        )
        .child(watch)
        .child(line)
        .children(key);
    sunk(
        div()
            .relative()
            .w_full()
            .p(theme::r(FILM_PAD))
            .rounded(theme::r(PIECE_CORNER + FILM_PAD)),
        pal,
        window,
    )
    .child(film)
    .into_any_element()
}

type Press = Rc<dyn Fn(&mut Window, &mut App)>;

/// A raised key: an icon or not, its word, and the letter on the keyboard that does the same.
#[derive(IntoElement)]
pub(crate) struct Key {
    id: &'static str,
    label: &'static str,
    icon: Option<&'static str>,
    letter: Option<&'static str>,
    least: f32,
    off: bool,
    on: Option<Press>,
    palette: Palette,
}

impl Key {
    pub(crate) fn new(id: &'static str, label: &'static str, palette: Palette) -> Self {
        Self {
            id,
            label,
            icon: None,
            letter: None,
            least: 0.0,
            off: false,
            on: None,
            palette,
        }
    }

    pub(crate) fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub(crate) fn letter(mut self, letter: &'static str) -> Self {
        self.letter = Some(letter);
        self
    }

    /// Wide enough for its longest word, so what's beside it stays put.
    pub(crate) fn least(mut self, px: f32) -> Self {
        self.least = px;
        self
    }

    pub(crate) fn off(mut self, off: bool) -> Self {
        self.off = off;
        self
    }

    pub(crate) fn on(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Key {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let id = SharedString::from(format!("player-{}", self.id));
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let words = if self.off { pal.muted } else { pal.text };
        keyboard_target(div().id(id), pal, window)
            .flex_none()
            .h(theme::r(KEY))
            .min_w(theme::r(self.least))
            .px(theme::r(15.0))
            .rounded(theme::r(11.0))
            .flex()
            .items_center()
            .justify_center()
            .gap(theme::r(9.0))
            .whitespace_nowrap()
            .bg(if self.off {
                pal.raised_big()
            } else {
                theme::mix(pal.raised_big(), pal.control, h)
            })
            .shadow(pal.shadow_raised(window))
            .text_token(theme::BODY_MEDIUM)
            .text_color(words)
            .when_some(self.on.filter(|_| !self.off), |el, on| {
                el.cursor_pointer()
                    .on_hover(on_hover)
                    .on_click(move |_, w, cx| on(w, cx))
            })
            .when_some(self.icon, |el, icon| {
                el.child(
                    svg()
                        .path(icon)
                        .flex_none()
                        .size(theme::r(14.0))
                        .text_color(words),
                )
            })
            .when(!self.label.is_empty(), |el| el.child(self.label))
            .when_some(self.letter, |el, letter| {
                el.child(
                    div()
                        .px(theme::r(6.0))
                        .py(theme::r(1.0))
                        .rounded(theme::r(5.0))
                        .bg(pal.well)
                        .text_token(theme::SMALL_NOTE)
                        .text_color(pal.muted)
                        .child(letter),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    #[test]
    fn the_mouse_finds_its_moment_and_stays_in_the_video() {
        let film = Bounds::new(point(px(100.0), px(0.0)), size(px(400.0), px(60.0)));
        assert_eq!(moment(px(300.0), film, 18.0), 9.0);
        assert_eq!(moment(px(20.0), film, 18.0), 0.0);
        assert_eq!(moment(px(900.0), film, 18.0), 18.0);
    }

    #[test]
    fn the_line_under_the_keys_says_what_to_do_next() {
        let piece = |from, to, kept| Piece { from, to, kept };
        let mut look = PlayerLook {
            length: 18.0,
            stays: 18.0,
            pieces: vec![piece(0.0, 18.0, true)],
            ..Default::default()
        };
        assert!(look.hint().starts_with("B cuts"));
        look.pieces = vec![piece(0.0, 7.0, true), piece(7.0, 18.0, true)];
        assert!(look.hint().contains("Delete"));
        look.pieces[0].kept = false;
        look.stays = 11.0;
        assert_eq!(look.hint(), "0:11 of 0:18 stays.");
    }
}
