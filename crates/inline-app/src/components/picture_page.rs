//! One picture on a page of its own, made like the player's: the picture first and as big as
//! there's room, raised keys under it. The wheel goes in where the mouse is, a drag moves it.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    App, Bounds, CursorStyle, DispatchPhase, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement, Pixels, Point,
    RenderOnce, ScrollDelta, ScrollWheelEvent, SharedString, Styled, StyledImage, Window, canvas,
    div, img, prelude::FluentBuilder, px,
};
use inline_ui::assets;

use crate::components::player::Key;
use crate::theme::{self, Palette, TextStyled};

/// As far in as it goes: eight screen pixels to one of the picture's.
const MOST: f32 = 8.0;
/// One press of + or −, and one line of the wheel, as on a board.
pub const STEP: f32 = 1.25;
const LINE: f32 = 0.047;
/// Between the picture and the keys, and under them.
const BETWEEN: f32 = 16.0;

/// How far in, and where. Sizes and places are the window's pixels, places from the middle.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Zoom {
    /// Screen pixels to one of the picture's. `None` shows the whole picture.
    by: Option<f32>,
    /// Where the picture's middle is.
    middle: (f32, f32),
}

impl Zoom {
    /// The whole picture; a small one isn't blown up.
    fn whole(size: (f32, f32), room: (f32, f32)) -> f32 {
        (room.0 / size.0.max(1.0))
            .min(room.1 / size.1.max(1.0))
            .clamp(0.001, 1.0)
    }

    pub fn scale(&self, size: (f32, f32), room: (f32, f32)) -> f32 {
        self.by.unwrap_or_else(|| Self::whole(size, room))
    }

    pub fn is_in(&self) -> bool {
        self.by.is_some()
    }

    /// In or out, with what's under `at` staying there.
    pub fn go(&mut self, by: f32, at: (f32, f32), size: (f32, f32), room: (f32, f32)) {
        let (was, whole) = (self.scale(size, room), Self::whole(size, room));
        let now = (was * by).min(MOST);
        if now <= whole {
            *self = Self::default();
            return;
        }
        let k = now / was;
        self.by = Some(now);
        self.middle = (
            at.0 - (at.0 - self.middle.0) * k,
            at.1 - (at.1 - self.middle.1) * k,
        );
        self.keep(size, room);
    }

    pub fn slide(&mut self, by: (f32, f32), size: (f32, f32), room: (f32, f32)) {
        self.middle.0 += by.0;
        self.middle.1 += by.1;
        self.keep(size, room);
    }

    /// The whole picture, or its own size with what's under `at` staying there.
    pub fn flip(&mut self, at: (f32, f32), size: (f32, f32), room: (f32, f32)) {
        if self.is_in() {
            *self = Self::default();
        } else {
            let whole = Self::whole(size, room);
            let to = if whole < 0.95 { 1.0 } else { 2.0 };
            self.go(to / whole, at, size, room);
        }
    }

    /// No edge comes further in than the room's own.
    fn keep(&mut self, size: (f32, f32), room: (f32, f32)) {
        let s = self.scale(size, room);
        let over = |full: f32, room: f32| ((full * s - room) / 2.0).max(0.0);
        let (x, y) = (over(size.0, room.0), over(size.1, room.1));
        self.middle = (self.middle.0.clamp(-x, x), self.middle.1.clamp(-y, y));
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PictureEvent {
    /// This much further in, at this place from the middle.
    Zoom(f32, (f32, f32)),
    Whole,
    Flip((f32, f32)),
    /// The picture is held here in the window, then moved to there, then let go.
    Hold(Point<Pixels>),
    Drag(Point<Pixels>),
    LetGo,
    /// The one after it, or before.
    Turn(bool),
    DrawOn,
    Boards,
    References,
}

pub type PictureHandler = Rc<dyn Fn(&PictureEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct PicturePage {
    pub palette: Palette,
    pub path: PathBuf,
    /// Shown until the picture itself is read.
    pub thumb: Option<PathBuf>,
    /// The picture's own size.
    pub size: (u32, u32),
    pub zoom: Zoom,
    pub held: bool,
    /// Whether there's one before it, and after.
    pub around: (bool, bool),
    /// How big the room for it was, last time it was drawn.
    pub room: Rc<Cell<(f32, f32)>>,
    pub on: PictureHandler,
}

fn from_middle(at: Point<Pixels>, b: Bounds<Pixels>) -> (f32, f32) {
    let m = b.center();
    (f32::from(at.x - m.x), f32::from(at.y - m.y))
}

impl RenderOnce for PicturePage {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let on = self.on;
        let size = (self.size.0 as f32, self.size.1 as f32);
        let room = self.room.get();
        let s = self.zoom.scale(size, room);
        let (w, h) = (size.0 * s, size.1 * s);
        let left = (room.0 - w) / 2.0 + self.zoom.middle.0;
        let top = (room.1 - h) / 2.0 + self.zoom.middle.1;
        let zoomed = self.zoom.is_in();
        let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::default();

        let layer = |path: PathBuf| {
            img(path)
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(w))
                .h(px(h))
                .when(!zoomed, |el| el.rounded(theme::r_card()))
                .object_fit(ObjectFit::Fill)
        };
        let watch = {
            let (measured, seen, held, on) =
                (self.room.clone(), bounds.clone(), self.held, on.clone());
            canvas(
                move |b, window, _| {
                    seen.set(b);
                    let now = (f32::from(b.size.width), f32::from(b.size.height));
                    if measured.replace(now) != now {
                        window.request_animation_frame();
                    }
                },
                move |_, _, window, _| {
                    let go = on.clone();
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                        if phase == DispatchPhase::Bubble && held {
                            if e.pressed_button == Some(MouseButton::Left) {
                                go(&PictureEvent::Drag(e.position), w, cx);
                            } else {
                                go(&PictureEvent::LetGo, w, cx);
                            }
                        }
                    });
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, w, cx| {
                        if phase == DispatchPhase::Bubble && held {
                            on(&PictureEvent::LetGo, w, cx);
                        }
                    });
                },
            )
            .absolute()
            .size_full()
        };
        let (wheel, press) = (on.clone(), on.clone());
        let (under, at) = (bounds.clone(), bounds);
        let stage = div()
            .id("picture-stage")
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .rounded(theme::r_panel())
            .bg(pal.well)
            .cursor(match (zoomed, self.held) {
                (false, _) => CursorStyle::Arrow,
                (true, false) => CursorStyle::OpenHand,
                (true, true) => CursorStyle::ClosedHand,
            })
            .on_scroll_wheel(move |e: &ScrollWheelEvent, w, cx| {
                let turned = match e.delta {
                    ScrollDelta::Lines(l) => l.y * LINE,
                    ScrollDelta::Pixels(p) => f32::from(p.y) * 0.0014,
                };
                cx.stop_propagation();
                if turned != 0.0 {
                    let at = from_middle(e.position, under.get());
                    wheel(&PictureEvent::Zoom(turned.exp(), at), w, cx);
                }
            })
            .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, w, cx| {
                if e.click_count == 2 {
                    let at = from_middle(e.position, at.get());
                    press(&PictureEvent::Flip(at), w, cx);
                } else {
                    press(&PictureEvent::Hold(e.position), w, cx);
                }
            })
            .child(watch)
            .when(room.0 > 0.0 && size.0 > 0.0, |el| {
                el.children(self.thumb.map(layer)).child(layer(self.path))
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(theme::r_panel())
                    .border(theme::hairline(window))
                    .border_color(pal.line),
            );

        let does = |e: PictureEvent| {
            let on = on.clone();
            move |w: &mut Window, cx: &mut App| on(&e, w, cx)
        };
        let middle = (0.0, 0.0);
        let group = || div().flex().items_center().gap(theme::s8());
        let turn = group()
            .child(
                Key::new("before", "", pal)
                    .icon(assets::CHEVRON_LEFT)
                    .off(!self.around.0)
                    .on(does(PictureEvent::Turn(false))),
            )
            .child(
                Key::new("after", "", pal)
                    .icon(assets::CHEVRON_RIGHT)
                    .off(!self.around.1)
                    .on(does(PictureEvent::Turn(true))),
            );
        let zoom = group()
            .child(
                Key::new("out", "\u{2212}", pal)
                    .off(!zoomed)
                    .on(does(PictureEvent::Zoom(1.0 / STEP, middle))),
            )
            .child(
                div()
                    .w(theme::r(58.0))
                    .flex()
                    .justify_center()
                    .text_token(theme::BODY_MEDIUM)
                    .text_color(pal.text)
                    .child(SharedString::from(format!("{} %", (s * 100.0).round()))),
            )
            .child(
                Key::new("in", "+", pal)
                    .off(s >= MOST)
                    .on(does(PictureEvent::Zoom(STEP, middle))),
            )
            .child(
                Key::new("whole", "Fit", pal)
                    .letter("0")
                    .off(!zoomed)
                    .on(does(PictureEvent::Whole)),
            );
        let acts = group()
            .child(Key::new("draw", "Draw on it", pal).on(does(PictureEvent::DrawOn)))
            .child(Key::new("board", "Add to board", pal).on(does(PictureEvent::Boards)))
            .child(Key::new("keep", "Keep as reference", pal).on(does(PictureEvent::References)));
        div()
            .w_full()
            .flex_1()
            .min_h_0()
            .px(theme::r(theme::PAGE_EDGE_PX))
            .pb(theme::r(BETWEEN + 4.0))
            .flex()
            .flex_col()
            .gap(theme::r(BETWEEN))
            .child(stage)
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap(theme::s16())
                    .child(turn)
                    .child(zoom)
                    .child(acts),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: (f32, f32) = (1000.0, 500.0);

    #[test]
    fn a_big_picture_fits_and_a_small_one_keeps_its_size() {
        let z = Zoom::default();
        assert_eq!(z.scale((2000.0, 1000.0), ROOM), 0.5);
        assert_eq!(z.scale((300.0, 200.0), ROOM), 1.0);
    }

    #[test]
    fn going_in_keeps_what_is_under_the_mouse() {
        let size = (2000.0, 1000.0);
        let mut z = Zoom::default();
        // This spot of the picture, from its middle in its own pixels.
        let spot = |z: &Zoom, at: (f32, f32)| {
            let s = z.scale(size, ROOM);
            ((at.0 - z.middle.0) / s, (at.1 - z.middle.1) / s)
        };
        let at = (200.0, -100.0);
        let was = spot(&z, at);
        z.go(3.0, at, size, ROOM);
        let now = spot(&z, at);
        assert!((was.0 - now.0).abs() < 0.01 && (was.1 - now.1).abs() < 0.01);
        assert_eq!(z.scale(size, ROOM), 1.5);
        // Out past the whole picture is the whole picture, in the middle.
        z.go(0.1, at, size, ROOM);
        assert_eq!(z, Zoom::default());
    }

    #[test]
    fn a_drag_stops_at_the_pictures_edge() {
        let size = (2000.0, 1000.0);
        let mut z = Zoom::default();
        z.slide((50.0, 50.0), size, ROOM);
        assert_eq!(z.middle, (0.0, 0.0));
        z.flip((0.0, 0.0), size, ROOM);
        assert_eq!(z.scale(size, ROOM), 1.0);
        z.slide((9999.0, -9999.0), size, ROOM);
        assert_eq!(z.middle, (500.0, -250.0));
        z.flip((0.0, 0.0), size, ROOM);
        assert!(!z.is_in());
        z.go(100.0, (0.0, 0.0), size, ROOM);
        assert_eq!(z.scale(size, ROOM), MOST);
    }
}
