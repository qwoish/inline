//! The Snip & mark up drawing surface: the picture at the column's width,
//! the marks drawn over it the way the saved file will have them, and the pointer in the
//! picture's own pixels.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ContentMask, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement,
    PathBuilder, Pixels, Point, RenderOnce, SharedString, Styled, StyledImage, TextRun, Window,
    canvas, div, fill, point, px,
};
use inline_core::{HIGHLIGHT_OPACITY, Mark, MarkKind, arrow_head, arrow_shaft_end};

use crate::components::tool_page::read_colour;
use crate::theme::{self, Palette};

pub type PointHandler = Rc<dyn Fn(&(f32, f32), &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct MarkupStage {
    palette: Palette,
    image: PathBuf,
    /// The picture's size in pixels.
    size: (u32, u32),
    marks: Vec<Mark>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// A text field where a text mark is being typed, at its spot in the picture.
    text_overlay: Option<((f32, f32), AnyElement)>,
    on_down: Option<PointHandler>,
    on_drag: Option<PointHandler>,
    on_up: Option<PointHandler>,
}

impl MarkupStage {
    pub fn new(
        palette: Palette,
        image: PathBuf,
        size: (u32, u32),
        marks: Vec<Mark>,
        bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    ) -> Self {
        Self {
            palette,
            image,
            size,
            marks,
            bounds,
            text_overlay: None,
            on_down: None,
            on_drag: None,
            on_up: None,
        }
    }
    pub fn text_overlay(mut self, overlay: Option<((f32, f32), AnyElement)>) -> Self {
        self.text_overlay = overlay;
        self
    }
    pub fn on_down(mut self, f: impl Fn(&(f32, f32), &mut Window, &mut App) + 'static) -> Self {
        self.on_down = Some(Rc::new(f));
        self
    }
    pub fn on_drag(mut self, f: impl Fn(&(f32, f32), &mut Window, &mut App) + 'static) -> Self {
        self.on_drag = Some(Rc::new(f));
        self
    }
    pub fn on_up(mut self, f: impl Fn(&(f32, f32), &mut Window, &mut App) + 'static) -> Self {
        self.on_up = Some(Rc::new(f));
        self
    }
}

/// A window position in the picture's pixels, clamped to the picture.
fn to_image(
    at: Point<Pixels>,
    bounds: &Rc<Cell<Option<Bounds<Pixels>>>>,
    size: (u32, u32),
) -> Option<(f32, f32)> {
    let b = bounds.get()?;
    let w: f32 = b.size.width.into();
    let h: f32 = b.size.height.into();
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let x: f32 = (at.x - b.origin.x).into();
    let y: f32 = (at.y - b.origin.y).into();
    Some((
        (x * size.0 as f32 / w).clamp(0.0, size.0 as f32),
        (y * size.1 as f32 / h).clamp(0.0, size.1 as f32),
    ))
}

fn colour_of(m: &Mark) -> Hsla {
    read_colour(&m.colour).unwrap_or(gpui::red())
}

/// How a picture fills its box, so its marks land where the picture shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// Fills the box and is cut to it.
    Cover,
    /// Fits inside the box whole.
    Contain,
}

/// The picture's own marks over it, for a box the picture fills as `fit` says, cut to the
/// box. None when it has none.
pub fn marks_over(path: &std::path::Path, fit: Fit) -> Option<AnyElement> {
    let m = crate::marks::of(path)?;
    Some(
        canvas(
            |_, _, _| (),
            move |b, _, window, cx| {
                let (iw, ih) = (m.size.0.max(1) as f32, m.size.1.max(1) as f32);
                let (bw, bh) = (f32::from(b.size.width), f32::from(b.size.height));
                let s = match fit {
                    Fit::Cover => (bw / iw).max(bh / ih),
                    Fit::Contain => (bw / iw).min(bh / ih),
                };
                let origin = point(
                    b.origin.x + px((bw - iw * s) / 2.0),
                    b.origin.y + px((bh - ih * s) / 2.0),
                );
                window.with_content_mask(Some(ContentMask { bounds: b }), |window| {
                    paint_marks(&m.marks, origin, s, window, cx);
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element(),
    )
}

/// The same over a box that shows only this part of the picture, and is filled by it.
pub fn marks_over_part(
    path: &std::path::Path,
    part: Option<inline_core::Crop>,
) -> Option<AnyElement> {
    let Some([x, y, w, h]) = part else {
        return marks_over(path, Fit::Cover);
    };
    let m = crate::marks::of(path)?;
    Some(
        canvas(
            |_, _, _| (),
            move |b, _, window, cx| {
                let (iw, ih) = (m.size.0.max(1) as f32, m.size.1.max(1) as f32);
                let (bw, bh) = (f32::from(b.size.width), f32::from(b.size.height));
                let (pw, ph) = ((w * iw).max(1.0), (h * ih).max(1.0));
                let s = (bw / pw).max(bh / ph);
                let origin = point(
                    b.origin.x + px((bw - pw * s) / 2.0 - x * iw * s),
                    b.origin.y + px((bh - ph * s) / 2.0 - y * ih * s),
                );
                window.with_content_mask(Some(ContentMask { bounds: b }), |window| {
                    paint_marks(&m.marks, origin, s, window, cx);
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element(),
    )
}

/// Paints marks measured in a picture's pixels, its top left at `origin`, `s` screen pixels
/// to one of its own. Text is one line for each line the words have.
pub fn paint_marks(
    marks: &[Mark],
    origin: Point<Pixels>,
    s: f32,
    window: &mut Window,
    cx: &mut App,
) {
    for m in marks {
        if m.kind == MarkKind::Text {
            paint_text_mark(m, origin, s, window, cx);
        } else {
            paint_mark(m, origin, s, window);
        }
    }
}

fn paint_text_mark(m: &Mark, origin: Point<Pixels>, s: f32, window: &mut Window, cx: &mut App) {
    let size = (m.width * s).max(1.0);
    let mut font = gpui::font(theme::SANS);
    font.weight = FontWeight::SEMIBOLD;
    let text = m.text.clone().unwrap_or_default();
    for (i, line) in text.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let run = TextRun {
            len: line.len(),
            font: font.clone(),
            color: colour_of(m),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window.text_system().shape_line(
            SharedString::from(line.to_string()),
            px(size),
            &[run],
            None,
        );
        let at = point(
            origin.x + px(m.x1 * s),
            origin.y + px(m.y1 * s + i as f32 * size * 1.25),
        );
        let _ = shaped.paint(at, px(size * 1.25), window, cx);
    }
}

/// Paints one mark; text marks are drawn as elements instead.
fn paint_mark(m: &Mark, origin: Point<Pixels>, s: f32, window: &mut Window) {
    let at = |x: f32, y: f32| point(origin.x + px(x * s), origin.y + px(y * s));
    let colour = colour_of(m);
    let stroke = px((m.width * s).max(1.0));
    let (l, t) = (m.x1.min(m.x2), m.y1.min(m.y2));
    let (r, b) = (m.x1.max(m.x2), m.y1.max(m.y2));
    match m.kind {
        MarkKind::Line | MarkKind::Arrow => {
            let end = if m.kind == MarkKind::Arrow {
                arrow_shaft_end(m)
            } else {
                (m.x2, m.y2)
            };
            let mut p = PathBuilder::stroke(stroke);
            p.move_to(at(m.x1, m.y1));
            p.line_to(at(end.0, end.1));
            if let Ok(path) = p.build() {
                window.paint_path(path, colour);
            }
            if m.kind == MarkKind::Arrow {
                let [tip, a, c] = arrow_head(m);
                let mut h = PathBuilder::fill();
                h.move_to(at(tip.0, tip.1));
                h.line_to(at(a.0, a.1));
                h.line_to(at(c.0, c.1));
                h.close();
                if let Ok(path) = h.build() {
                    window.paint_path(path, colour);
                }
            }
        }
        MarkKind::Box => {
            let mut p = PathBuilder::stroke(stroke);
            p.add_polygon(&[at(l, t), at(r, t), at(r, b), at(l, b)], true);
            if let Ok(path) = p.build() {
                window.paint_path(path, colour);
            }
        }
        MarkKind::Circle => {
            // An ellipse from four cubic curves.
            let (cx, cy) = ((l + r) / 2.0, (t + b) / 2.0);
            let (rx, ry) = ((r - l) / 2.0, (b - t) / 2.0);
            let k = 0.552_284_8_f32;
            let mut p = PathBuilder::stroke(stroke);
            p.move_to(at(cx + rx, cy));
            p.cubic_bezier_to(
                at(cx, cy + ry),
                at(cx + rx, cy + k * ry),
                at(cx + k * rx, cy + ry),
            );
            p.cubic_bezier_to(
                at(cx - rx, cy),
                at(cx - k * rx, cy + ry),
                at(cx - rx, cy + k * ry),
            );
            p.cubic_bezier_to(
                at(cx, cy - ry),
                at(cx - rx, cy - k * ry),
                at(cx - k * rx, cy - ry),
            );
            p.cubic_bezier_to(
                at(cx + rx, cy),
                at(cx + k * rx, cy - ry),
                at(cx + rx, cy - k * ry),
            );
            p.close();
            if let Ok(path) = p.build() {
                window.paint_path(path, colour);
            }
        }
        MarkKind::Highlight => {
            let rect = Bounds::from_corners(at(l, t), at(r, b));
            window.paint_quad(fill(rect, colour.opacity(HIGHLIGHT_OPACITY)));
        }
        MarkKind::Text => {}
    }
}

impl RenderOnce for MarkupStage {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let size = self.size;
        let marks = Rc::new(self.marks);
        let cell = self.bounds.clone();
        // Text marks need the scale; last frame's width is close enough while laying out.
        let scale = cell
            .get()
            .map(|b| f32::from(b.size.width) / size.0.max(1) as f32)
            .unwrap_or(1.0);

        let shown_w = cell
            .get()
            .map(|b| f32::from(b.size.width))
            .unwrap_or_else(|| (size.0 as f32).min(960.0));
        let paint_marks = marks.clone();
        let mut stage = div()
            .id("markup-stage")
            .relative()
            .w_full()
            .min_w_0()
            .max_w(px(size.0 as f32))
            .rounded(theme::r_card())
            .overflow_hidden()
            .border(theme::hairline(window))
            .border_color(pal.line_strong)
            .cursor_crosshair()
            // The height follows the width the stage had last frame, so the picture's own
            // size never pushes the column wider.
            .h(px(shown_w * size.1 as f32 / size.0.max(1) as f32))
            .child(
                crate::pictures::show(self.image)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .object_fit(ObjectFit::Fill),
            )
            .child(
                canvas(
                    move |b, window, _| {
                        // A new width means a new height: draw again at the right one.
                        if cell.get().map(|old| old.size.width) != Some(b.size.width) {
                            window.on_next_frame(|window, _| window.refresh());
                        }
                        cell.set(Some(b));
                        b
                    },
                    move |b, _, window, _| {
                        let s = f32::from(b.size.width) / size.0.max(1) as f32;
                        for m in paint_marks.iter() {
                            paint_mark(m, b.origin, s, window);
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            );
        for m in marks.iter().filter(|m| m.kind == MarkKind::Text) {
            stage = stage.child(
                div()
                    .absolute()
                    .left(px(m.x1 * scale))
                    .top(px(m.y1 * scale))
                    .text_size(px(m.width * scale))
                    .line_height(px(m.width * scale * 1.25))
                    .font_family(theme::SANS)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(colour_of(m))
                    // Wraps at the picture's edge, as the saved version does.
                    .w(px((size.0 as f32 - m.x1).max(m.width) * scale))
                    .child(SharedString::from(m.text.clone().unwrap_or_default())),
            );
        }
        if let Some(((x, y), el)) = self.text_overlay {
            stage = stage.child(
                div()
                    .absolute()
                    .left(px(x * scale))
                    .top(px(y * scale))
                    // A click in the words moves the cursor; it doesn't start another mark.
                    .occlude()
                    .child(el),
            );
        }
        let b = self.bounds.clone();
        if let Some(f) = self.on_down {
            stage = stage.on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, w, cx| {
                if let Some(p) = to_image(ev.position, &b, size) {
                    f(&p, w, cx);
                }
            });
        }
        let b = self.bounds.clone();
        if let Some(f) = self.on_drag {
            stage = stage.on_mouse_move(move |ev: &MouseMoveEvent, w, cx| {
                if ev.dragging()
                    && let Some(p) = to_image(ev.position, &b, size)
                {
                    f(&p, w, cx);
                }
            });
        }
        if let Some(f) = self.on_up {
            let b1 = self.bounds.clone();
            let f1 = f.clone();
            stage = stage
                .on_mouse_up(MouseButton::Left, move |ev: &MouseUpEvent, w, cx| {
                    if let Some(p) = to_image(ev.position, &b1, size) {
                        f1(&p, w, cx);
                    }
                })
                .on_mouse_up_out(MouseButton::Left, {
                    let b = self.bounds.clone();
                    move |ev: &MouseUpEvent, w, cx| {
                        if let Some(p) = to_image(ev.position, &b, size) {
                            f(&p, w, cx);
                        }
                    }
                });
        }
        stage
    }
}
