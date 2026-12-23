//! How a board's shapes, lines and words are drawn (Excalidraw's look), and the panel that
//! picks it.

use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, Context, FillOptions, FillRule, Hsla, InteractiveElement,
    IntoElement, ParentElement, PathBuilder, PathStyle, Pixels, Point, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, svg,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::{Align, BoardEdit, Dash, Fill, Font, Ink, NodeKind, TextSize, Width};

use super::rough::{self, Op, Opts, Pt, Rough, Sketch};
use super::{BoardEvent, BoardView, Tool, more};
use crate::assets;
use crate::components::{float_panel, plain_input};
use crate::theme::{self, Palette, TextStyled};

use crate::theme::board as unit;

/// The font family for a board font.
pub fn family(font: Font) -> &'static str {
    match font {
        Font::Hand => unit::HAND,
        Font::Normal => unit::NORMAL,
        Font::Code => unit::CODE,
        Font::Sans => theme::SANS,
    }
}

/// About how wide a character is, against the size, for guessing where words wrap.
fn char_width(font: Font) -> f32 {
    match font {
        Font::Hand => 0.56,
        Font::Normal => 0.52,
        Font::Code => 0.6,
        Font::Sans => 0.52,
    }
}

/// How tall words are at width `w`, estimated, in board units.
pub fn text_height(text: &str, w: f32, ink: &Ink) -> f32 {
    let size = ink.size.units();
    let per_line = (w / (size * char_width(ink.font))).max(1.0);
    let lines: f32 = text
        .split('\n')
        .map(|l| (l.chars().count() as f32 / per_line).ceil().max(1.0))
        .sum();
    lines * size * unit::LINE_HEIGHT
}

/// How tall so many lines are, in board units.
pub fn lines_height(lines: usize, ink: &Ink) -> f32 {
    lines as f32 * ink.size.units() * unit::LINE_HEIGHT
}

/// How wide words want to be before they wrap, in board units.
pub fn text_width(text: &str, ink: &Ink, cx: &App) -> f32 {
    let size = ink.size.units();
    let system = cx.text_system();
    let font = system.resolve_font(&gpui::font(family(ink.font)));
    let wide = |c: char| {
        system
            .advance(font, px(size), c)
            .map(|a| f32::from(a.width))
            .unwrap_or(size * char_width(ink.font))
    };
    text.lines()
        .map(|l| l.chars().map(wide).sum::<f32>())
        .fold(0.0, f32::max)
}

/// The fill's colour and its pencil lines' colour, when it has a fill.
pub fn fill_colours(ink: &Ink, pal: &Palette) -> Option<(Hsla, Hsla)> {
    let t = ink.bg.as_deref()?;
    Some((theme::board_wash(pal, t), theme::board_hatch(pal, t)))
}

/// The stroke's and words' colour. A highlighter is yellow until you pick another, and you
/// see through it.
pub fn ink_colour(ink: &Ink, pal: &Palette) -> Hsla {
    let own = ink.color.as_deref();
    if ink.highlight {
        return theme::board_ink(pal, own.or(Some("3"))).opacity(unit::HIGHLIGHT);
    }
    theme::board_ink(pal, own)
}

/// A node's hand-drawn shape, from its own corner, in board units.
pub fn node_sketch(
    kind: NodeKind,
    ink: &Ink,
    w: f32,
    h: f32,
    points: &[(f32, f32)],
    seed: u32,
) -> Sketch {
    let width = ink.width.units();
    let o = Opts::excalidraw(width, ink.rough, ink.dash == Dash::Solid).for_size(w, h, false);
    let mut r = Rough::new(o, seed);
    let mut s = Sketch::default();
    let outline = match kind {
        NodeKind::Box => {
            let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)];
            if ink.round {
                let radius = (w.min(h) * 0.25).min(32.0);
                r.round_polygon(&corners, radius, &mut s.stroke)
            } else {
                r.polyline(&corners, true, &mut s.stroke);
                corners.to_vec()
            }
        }
        NodeKind::Diamond => {
            let corners = [(w / 2.0, 0.0), (w, h / 2.0), (w / 2.0, h), (0.0, h / 2.0)];
            if ink.round {
                let radius = (w.min(h) * 0.125).min(32.0);
                r.round_polygon(&corners, radius, &mut s.stroke)
            } else {
                r.polyline(&corners, true, &mut s.stroke);
                corners.to_vec()
            }
        }
        NodeKind::Circle => {
            r.o.curve_fitting = 1.0;
            r.ellipse(w, h, &mut s.stroke)
        }
        NodeKind::Drawing => {
            let (bw, bh) = points
                .iter()
                .fold((0f32, 0f32), |(a, b), p| (a.max(p.0), b.max(p.1)));
            let sx = if bw > 0.5 { w / bw } else { 1.0 };
            let sy = if bh > 0.5 { h / bh } else { 1.0 };
            let pts: Vec<Pt> = points.iter().map(|p| (p.0 * sx, p.1 * sy)).collect();
            s.ink_fill.push(rough::pen_outline(&pts, pen_size(ink)));
            return s;
        }
        _ => return s,
    };
    if ink.bg.is_some() {
        match ink.fill {
            Fill::None => {}
            Fill::Solid => s.fill.push(r.solid(&outline)),
            Fill::Hachure | Fill::Cross => {
                r.hachure(&outline, ink.fill == Fill::Cross, &mut s.hatch)
            }
        }
    }
    s
}

/// How wide the pen draws at each stroke width, as Excalidraw's 4.25 × the width, and four
/// times that for the highlighter.
pub fn pen_size(ink: &Ink) -> f32 {
    ink.width.units() * if ink.highlight { 17.0 } else { 4.25 }
}

/// A hand-drawn line or arrow through points, in board units.
pub fn line_sketch(points: &[Pt], ink: &Ink, seed: u32) -> Sketch {
    let mut s = Sketch::default();
    let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
        return s;
    };
    let (x0, y0, x1, y1) = points
        .iter()
        .fold((first.0, first.1, first.0, first.1), |a, p| {
            (a.0.min(p.0), a.1.min(p.1), a.2.max(p.0), a.3.max(p.1))
        });
    let width = ink.width.units();
    let o = Opts::excalidraw(width, ink.rough, ink.dash == Dash::Solid).for_size(
        x1 - x0,
        y1 - y0,
        true,
    );
    let mut r = Rough::new(o, seed);
    if points.len() == 2 {
        r.double_line(first, last, &mut s.stroke);
    } else {
        r.curve(points, &mut s.stroke);
    }
    if ink.head {
        // The head points along the line's last stretch.
        let tail = points
            .iter()
            .rev()
            .find(|p| (p.0 - last.0).hypot(p.1 - last.1) > 12.0)
            .copied()
            .unwrap_or(first);
        // Heads are drawn solid, as Excalidraw does.
        r.o.multi = true;
        for side in rough::arrow_head(tail, last, width) {
            r.double_line(side, last, &mut s.heads);
        }
    }
    s
}

/// Paints a sketch. `at` turns a sketch point into a window point; `k` is window px per
/// board unit.
pub fn paint(
    s: &Sketch,
    at: &dyn Fn(Pt) -> Point<Pixels>,
    k: f32,
    ink: &Ink,
    stroke: Hsla,
    fill: Option<(Hsla, Hsla)>,
    window: &mut Window,
) {
    let non_zero = || PathStyle::Fill(FillOptions::default().with_fill_rule(FillRule::NonZero));
    let polygon = |pts: &[Pt]| {
        let mut p = PathBuilder::fill().with_style(non_zero());
        let pts: Vec<Point<Pixels>> = pts.iter().map(|&q| at(q)).collect();
        p.add_polygon(&pts, true);
        p.build().ok()
    };
    if let Some((fill, hatch)) = fill {
        for area in &s.fill {
            if let Some(p) = polygon(area) {
                window.paint_path(p, fill);
            }
        }
        if !s.hatch.is_empty() {
            let w = (ink.width.units() / 2.0 * k).max(0.5);
            if let Some(p) = ops_path(&s.hatch, at, PathBuilder::stroke(px(w))) {
                window.paint_path(p, hatch);
            }
        }
    }
    let mut w = ink.width.units();
    let dash: Option<[f32; 2]> = match ink.dash {
        Dash::Solid => None,
        Dash::Dashed => Some([8.0, 8.0 + w]),
        Dash::Dotted => Some([1.5, 6.0 + w]),
    };
    if dash.is_some() {
        // Excalidraw draws a dashed or dotted line half a unit heavier.
        w += 0.5;
    }
    let width = px((w * k).max(0.75));
    if !s.stroke.is_empty() {
        let mut b = PathBuilder::stroke(width);
        if let Some([on, off]) = dash {
            b = b.dash_array(&[px(on * k), px(off * k)]);
        }
        if let Some(p) = ops_path(&s.stroke, at, b) {
            window.paint_path(p, stroke);
        }
    }
    if !s.heads.is_empty()
        && let Some(p) = ops_path(&s.heads, at, PathBuilder::stroke(width))
    {
        window.paint_path(p, stroke);
    }
    for area in &s.ink_fill {
        if let Some(p) = polygon(area) {
            window.paint_path(p, stroke);
        }
    }
}

fn ops_path(
    ops: &[Op],
    at: &dyn Fn(Pt) -> Point<Pixels>,
    mut b: PathBuilder,
) -> Option<gpui::Path<Pixels>> {
    for op in ops {
        match *op {
            Op::Move(p) => b.move_to(at(p)),
            Op::Line(p) => b.line_to(at(p)),
            Op::Curve(c1, c2, e) => b.cubic_bezier_to(at(e), at(c1), at(c2)),
        }
    }
    b.build().ok()
}

/// What a kind of thing can be set to, in the panel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Shows {
    pub stroke: bool,
    pub fill: bool,
    pub width: bool,
    pub dash: bool,
    pub rough: bool,
    pub edges: bool,
    pub words: bool,
    /// How big the words are: a frame's name has that and no font.
    pub size: bool,
    pub align: bool,
    pub head: bool,
    /// Pen or highlighter.
    pub pen: bool,
}

impl Shows {
    fn or(self, o: Shows) -> Shows {
        Shows {
            stroke: self.stroke || o.stroke,
            fill: self.fill || o.fill,
            width: self.width || o.width,
            dash: self.dash || o.dash,
            rough: self.rough || o.rough,
            edges: self.edges || o.edges,
            words: self.words || o.words,
            size: self.size || o.size,
            align: self.align || o.align,
            head: self.head || o.head,
            pen: self.pen || o.pen,
        }
    }
    fn any(self) -> bool {
        self != Shows::default()
    }
}

/// What the panel offers for a kind of node; None when it isn't drawn with ink.
pub fn shows_for(kind: NodeKind) -> Option<Shows> {
    let shape = Shows {
        stroke: true,
        fill: true,
        width: true,
        dash: true,
        rough: true,
        words: true,
        size: true,
        ..Shows::default()
    };
    Some(match kind {
        NodeKind::Box | NodeKind::Diamond => Shows {
            edges: true,
            ..shape
        },
        NodeKind::Circle => shape,
        NodeKind::Arrow => Shows {
            stroke: true,
            width: true,
            dash: true,
            rough: true,
            head: true,
            ..Shows::default()
        },
        NodeKind::Drawing => Shows {
            stroke: true,
            width: true,
            ..Shows::default()
        },
        NodeKind::Text => Shows {
            stroke: true,
            words: true,
            size: true,
            align: true,
            ..Shows::default()
        },
        NodeKind::Frame => Shows {
            size: true,
            ..Shows::default()
        },
        _ => return None,
    })
}

fn shows_for_tool(tool: Tool) -> Shows {
    // A new shape has no words yet, so it doesn't offer their font.
    let bare = |k| Shows {
        words: false,
        size: false,
        ..shows_for(k).unwrap_or_default()
    };
    match tool {
        Tool::Select => Shows::default(),
        Tool::Text => shows_for(NodeKind::Text).unwrap_or_default(),
        Tool::Box => bare(NodeKind::Box),
        Tool::Diamond => bare(NodeKind::Diamond),
        Tool::Circle => bare(NodeKind::Circle),
        Tool::Arrow | Tool::Line => shows_for(NodeKind::Arrow).unwrap_or_default(),
        Tool::Pen => Shows {
            pen: true,
            ..shows_for(NodeKind::Drawing).unwrap_or_default()
        },
    }
}

/// One change the panel makes.
#[derive(Debug, Clone)]
pub enum Pick {
    Color(Option<String>),
    Bg(Option<String>),
    Fill(Fill),
    Width(Width),
    Dash(Dash),
    Rough(u8),
    Round(bool),
    Font(Font),
    Size(TextSize),
    Align(Align),
    Head(bool),
    /// The highlighter (true) or the pen.
    Marker(bool),
}

impl Pick {
    /// Whether this kind of thing has it at all.
    fn fits(&self, s: Shows) -> bool {
        match self {
            Pick::Color(_) => s.stroke,
            Pick::Bg(_) | Pick::Fill(_) => s.fill,
            Pick::Width(_) => s.width,
            Pick::Dash(_) => s.dash,
            Pick::Rough(_) => s.rough,
            Pick::Round(_) => s.edges,
            Pick::Font(_) => s.words,
            Pick::Size(_) => s.size,
            Pick::Align(_) => s.align,
            Pick::Head(_) => s.head,
            Pick::Marker(_) => false,
        }
    }

    pub fn apply(&self, ink: &mut Ink) {
        match self.clone() {
            Pick::Color(c) => ink.color = c,
            Pick::Bg(c) => ink.bg = c,
            Pick::Fill(f) => ink.fill = f,
            Pick::Width(w) => ink.width = w,
            Pick::Dash(d) => ink.dash = d,
            Pick::Rough(r) => ink.rough = r,
            Pick::Round(r) => ink.round = r,
            Pick::Font(f) => ink.font = f,
            Pick::Size(s) => ink.size = s,
            Pick::Align(a) => ink.align = a,
            Pick::Head(h) => ink.head = h,
            Pick::Marker(m) => ink.highlight = m,
        }
    }
}

/// A sketch kept with what it was drawn from, so a shape is worked out once.
pub struct Kept {
    pub key: (NodeKind, u32, u32, Ink, usize),
    pub sketch: Rc<Sketch>,
}

impl BoardView {
    /// A node's sketch, worked out again only when its size or ink changed.
    pub(super) fn sketch_of(&self, n: &inline_core::BoardNode, w: f32, h: f32) -> Rc<Sketch> {
        let key = (
            n.kind,
            w.to_bits(),
            h.to_bits(),
            n.ink.clone(),
            n.points.len(),
        );
        let mut kept = self.sketches.borrow_mut();
        if let Some(k) = kept.get(&n.id)
            && k.key == key
        {
            return k.sketch.clone();
        }
        let sketch = Rc::new(node_sketch(
            n.kind,
            &n.ink,
            w,
            h,
            &n.points,
            rough::seed_of(&n.id),
        ));
        kept.insert(
            n.id.clone(),
            Kept {
                key,
                sketch: sketch.clone(),
            },
        );
        sketch
    }

    /// What the panel shows: the selection's, else the tool's; and the ink it starts from.
    fn panel_state(&self) -> Option<(Shows, Ink)> {
        if self.drag.is_some() || self.pen.is_some() {
            return None;
        }
        let b = self.board.as_ref()?;
        if self.tool != Tool::Select {
            let shows = shows_for_tool(self.tool);
            return shows.any().then(|| (shows, self.next_for(self.tool)));
        }
        let mut shows = Shows::default();
        let mut first: Option<Ink> = None;
        if let Some(e) = self
            .edge
            .as_ref()
            .and_then(|e| b.edges.iter().find(|x| x.id == *e))
        {
            shows = shows.or(shows_for(NodeKind::Arrow).unwrap_or_default());
            first = Some(e.ink.clone());
        }
        let free = |n: &&inline_core::BoardNode| self.sel.contains(&n.id) && !n.locked;
        for n in b.nodes.iter().filter(free) {
            if let Some(mut s) = shows_for(n.kind) {
                if !matches!(n.kind, NodeKind::Text | NodeKind::Frame) && n.text.trim().is_empty() {
                    s.words = false;
                    s.size = false;
                }
                shows = shows.or(s);
                first.get_or_insert_with(|| n.ink.clone());
            }
        }
        Some((shows, first?)).filter(|(s, _)| s.any())
    }

    /// The panel changed something: the selection takes it, and so does what comes next.
    pub(super) fn pick(&mut self, pick: Pick, cx: &mut Context<Self>) {
        if let Pick::Marker(on) = pick {
            self.highlighter = on;
            cx.notify();
            return;
        }
        let Some(b) = self.board.as_mut() else {
            return;
        };
        let mut edits = Vec::new();
        if self.tool == Tool::Text && matches!(pick, Pick::Size(_)) {
            self.size_picked = true;
        }
        if self.tool == Tool::Select {
            let free = |n: &&mut inline_core::BoardNode| self.sel.contains(&n.id) && !n.locked;
            for n in b.nodes.iter_mut().filter(free) {
                if !shows_for(n.kind).is_some_and(|s| pick.fits(s)) {
                    continue;
                }
                let mut ink = n.ink.clone();
                pick.apply(&mut ink);
                if ink == n.ink {
                    continue;
                }
                if let Pick::Size(size) = pick {
                    // A text's box grows with its words.
                    for e in more::sized(n, size) {
                        if let BoardEdit::Place { w, h, .. } = &e {
                            n.w = w.map_or(n.w, |w| w as i64);
                            n.h = h.map_or(n.h, |h| h as i64);
                        }
                        edits.push(e);
                    }
                } else {
                    edits.push(BoardEdit::Ink {
                        id: n.id.clone(),
                        ink: ink.clone(),
                    });
                }
                n.big = n.kind != NodeKind::Frame && ink.size.units() >= 28.0;
                n.color = ink.color.clone();
                n.ink = ink;
            }
            if let Some(e) = self
                .edge
                .as_ref()
                .and_then(|id| b.edges.iter_mut().find(|x| x.id == *id))
            {
                let mut ink = e.ink.clone();
                pick.apply(&mut ink);
                if ink != e.ink {
                    e.ink = ink.clone();
                    edits.push(BoardEdit::Ink {
                        id: e.id.clone(),
                        ink,
                    });
                }
            }
        }
        // What you pick is how the next thing starts, as in Excalidraw; whether a line has
        // a head belongs to the Arrow and Line tools.
        let mut next = self.next.clone();
        if !matches!(pick, Pick::Head(_)) {
            pick.apply(&mut next);
        }
        if next != self.next {
            self.next = next.clone();
            edits.push(BoardEdit::Next { ink: next });
        }
        if !edits.is_empty() {
            self.save(edits, true, cx);
        }
        cx.notify();
    }

    /// The words selected aren't all one size.
    fn mixed_sizes(&self) -> bool {
        let Some(b) = self.board.as_ref().filter(|_| self.tool == Tool::Select) else {
            return false;
        };
        let mut sizes = b
            .nodes
            .iter()
            .filter(|n| self.sel.contains(&n.id) && !n.locked)
            .filter(|n| match n.kind {
                NodeKind::Text | NodeKind::Frame => true,
                k => k.takes_words() && k != NodeKind::Arrow && !n.text.trim().is_empty(),
            })
            .map(|n| n.ink.size);
        let first = sizes.next();
        sizes.any(|s| Some(s) != first)
    }

    /// Keeps the number beside S, M, L and XL as it is on the board, unless it's being typed.
    pub(super) fn sync_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.panel_state().filter(|(s, _)| s.size);
        let Some((_, ink)) = state else {
            if self.size_typing && self.drag.is_none() {
                self.end_size(false, window, cx);
            }
            return;
        };
        if self.size_field.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx));
            let sub =
                cx.subscribe_in(
                    &input,
                    window,
                    |this, _, ev: &InputEvent, window, cx| match ev {
                        InputEvent::Focus => {
                            this.size_typing = true;
                            cx.notify();
                        }
                        InputEvent::Blur | InputEvent::PressEnter { .. } => {
                            this.end_size(true, window, cx)
                        }
                        InputEvent::Change => {}
                    },
                );
            self.size_field = Some((input, sub));
        }
        if self.size_typing {
            return;
        }
        let shown = if self.mixed_sizes() {
            String::new()
        } else {
            format!("{}", ink.size.units())
        };
        if let Some((field, _)) = &self.size_field
            && field.read(cx).value() != shown.as_str()
        {
            field.update(cx, |f, cx| f.set_value(shown, window, cx));
        }
    }

    /// The number in the panel is done: the words take it, when it's a size.
    pub(super) fn end_size(&mut self, keep: bool, _window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.size_typing) {
            return;
        }
        let typed = self
            .size_field
            .as_ref()
            .map(|(f, _)| f.read(cx).value().to_string())
            .unwrap_or_default();
        if keep && let Some(size) = TextSize::parse(&typed) {
            self.pick(Pick::Size(size), cx);
        }
        cx.emit(BoardEvent::Refocus);
        cx.notify();
    }

    /// The panel at the board's left, as Excalidraw's: how the selection, or the next thing
    /// drawn, looks.
    pub(super) fn ink_panel(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (shows, ink) = self.panel_state()?;
        let pal = self.pal;
        let mut parts: Vec<AnyElement> = Vec::new();
        let swatch =
            |id: String, colour: Option<Hsla>, on: bool, pick: Pick, cx: &mut Context<Self>| {
                div()
                    .id(SharedString::from(id))
                    .size(theme::r(26.0))
                    .flex_shrink_0()
                    .rounded(theme::r(6.0))
                    .border(theme::r(2.0))
                    .border_color(if on {
                        pal.accent
                    } else {
                        pal.accent.opacity(0.0)
                    })
                    .p(theme::r(2.0))
                    .cursor_pointer()
                    .child(
                        div()
                            .size_full()
                            .rounded(theme::r(4.0))
                            .border_1()
                            .border_color(pal.line_strong)
                            .when_some(colour, |el, c| el.bg(c))
                            .when(colour.is_none(), |el| {
                                el.flex().items_center().justify_center().child(
                                    svg()
                                        .path(assets::CLOSE)
                                        .size(theme::r(12.0))
                                        .text_color(pal.muted),
                                )
                            }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.pick(pick.clone(), cx)))
                    .into_any_element()
            };
        // The colour a stroke has with none picked: yellow for the highlighter.
        let plain = ink.highlight.then_some("3");
        let choice = |id: String,
                      icon: Option<&'static str>,
                      word: Option<(&'static str, &'static str)>,
                      tip: &'static str,
                      on: bool,
                      pick: Pick,
                      cx: &mut Context<Self>| {
            div()
                .id(SharedString::from(id))
                .h(theme::r(30.0))
                .min_w(theme::r(30.0))
                .px(theme::r(4.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::r(6.0))
                .cursor_pointer()
                .bg(if on {
                    pal.accent.opacity(0.18)
                } else {
                    pal.surface_hi.opacity(0.0)
                })
                .hover(|s| s.bg(pal.surface_hi))
                .text_color(if on { pal.text } else { pal.muted })
                .when_some(icon, |el, i| {
                    el.child(svg().path(i).size(theme::icon_small()).text_color(if on {
                        pal.text
                    } else {
                        pal.muted
                    }))
                })
                .when_some(word, |el, (w, font)| {
                    el.font_family(font)
                        .text_size(theme::r(15.0))
                        .line_height(theme::r(18.0))
                        .child(w)
                })
                .tooltip(move |_, cx| crate::components::tooltip_view(tip, None, pal, cx))
                .on_click(cx.listener(move |this, _, _, cx| this.pick(pick.clone(), cx)))
                .into_any_element()
        };
        let row = |label: &'static str, items: Vec<AnyElement>| {
            div()
                .flex()
                .flex_col()
                .gap(theme::r(6.0))
                .child(
                    div()
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .child(label),
                )
                .child(div().flex().flex_wrap().gap(theme::r(4.0)).children(items))
                .into_any_element()
        };
        if shows.pen {
            let items = [
                (false, assets::TOOL_PEN, "Pen"),
                (true, assets::TOOL_MARKER, "Highlighter"),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (m, icon, tip))| {
                choice(
                    format!("ink-pen-{i}"),
                    Some(icon),
                    None,
                    tip,
                    ink.highlight == m,
                    Pick::Marker(m),
                    cx,
                )
            })
            .collect();
            parts.push(row("Draw with", items));
        }
        if shows.stroke {
            let items = unit::STROKES
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    swatch(
                        format!("ink-stroke-{i}"),
                        Some(theme::board_ink(&pal, t.or(plain))),
                        ink.color.as_deref() == *t,
                        Pick::Color(t.map(str::to_owned)),
                        cx,
                    )
                })
                .collect();
            parts.push(row("Stroke", items));
        }
        if shows.fill {
            let items = unit::FILLS
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    swatch(
                        format!("ink-bg-{i}"),
                        t.map(|t| theme::board_wash(&pal, t)),
                        ink.bg.as_deref() == *t,
                        Pick::Bg(t.map(str::to_owned)),
                        cx,
                    )
                })
                .collect();
            parts.push(row("Background", items));
            if ink.bg.is_some() {
                let items = [
                    (Fill::Hachure, assets::FILL_HACHURE, "Hachure"),
                    (Fill::Cross, assets::FILL_CROSS, "Cross-hatch"),
                    (Fill::Solid, assets::FILL_SOLID, "Solid"),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (f, icon, tip))| {
                    choice(
                        format!("ink-fill-{i}"),
                        Some(icon),
                        None,
                        tip,
                        ink.fill == f,
                        Pick::Fill(f),
                        cx,
                    )
                })
                .collect();
                parts.push(row("Fill", items));
            }
        }
        if shows.width {
            let items = [
                (Width::Thin, assets::WIDTH_THIN, "Thin"),
                (Width::Bold, assets::WIDTH_BOLD, "Bold"),
                (Width::Extra, assets::WIDTH_EXTRA, "Extra bold"),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (w, icon, tip))| {
                choice(
                    format!("ink-width-{i}"),
                    Some(icon),
                    None,
                    tip,
                    ink.width == w,
                    Pick::Width(w),
                    cx,
                )
            })
            .collect();
            parts.push(row("Stroke width", items));
        }
        if shows.dash {
            let items = [
                (Dash::Solid, assets::DASH_SOLID, "Solid"),
                (Dash::Dashed, assets::DASH_DASHED, "Dashed"),
                (Dash::Dotted, assets::DASH_DOTTED, "Dotted"),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (d, icon, tip))| {
                choice(
                    format!("ink-dash-{i}"),
                    Some(icon),
                    None,
                    tip,
                    ink.dash == d,
                    Pick::Dash(d),
                    cx,
                )
            })
            .collect();
            parts.push(row("Stroke style", items));
        }
        if shows.rough {
            let items = [
                (0u8, assets::SLOPPY_0, "Architect"),
                (1, assets::SLOPPY_1, "Artist"),
                (2, assets::SLOPPY_2, "Cartoonist"),
            ]
            .into_iter()
            .map(|(r, icon, tip)| {
                choice(
                    format!("ink-rough-{r}"),
                    Some(icon),
                    None,
                    tip,
                    ink.rough == r,
                    Pick::Rough(r),
                    cx,
                )
            })
            .collect();
            parts.push(row("Sloppiness", items));
        }
        if shows.edges {
            let items = [
                (false, assets::EDGE_SHARP, "Sharp"),
                (true, assets::EDGE_ROUND, "Round"),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (r, icon, tip))| {
                choice(
                    format!("ink-edge-{i}"),
                    Some(icon),
                    None,
                    tip,
                    ink.round == r,
                    Pick::Round(r),
                    cx,
                )
            })
            .collect();
            parts.push(row("Edges", items));
        }
        if shows.head {
            let items = [
                (false, assets::HEAD_NONE, "No head"),
                (true, assets::HEAD_ARROW, "Arrow head"),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (h, icon, tip))| {
                choice(
                    format!("ink-head-{i}"),
                    Some(icon),
                    None,
                    tip,
                    ink.head == h,
                    Pick::Head(h),
                    cx,
                )
            })
            .collect();
            parts.push(row("Arrowhead", items));
        }
        if shows.words {
            let items = [
                (Font::Hand, "Hand-drawn"),
                (Font::Normal, "Normal"),
                (Font::Code, "Code"),
                (Font::Sans, "Geist"),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (f, tip))| {
                choice(
                    format!("ink-font-{i}"),
                    None,
                    Some(("Aa", family(f))),
                    tip,
                    ink.font == f,
                    Pick::Font(f),
                    cx,
                )
            })
            .collect();
            parts.push(row("Font", items));
        }
        if shows.size {
            let mixed = self.mixed_sizes();
            let mut items: Vec<AnyElement> = [
                (TextSize::S, "S", "Small"),
                (TextSize::M, "M", "Medium"),
                (TextSize::L, "L", "Large"),
                (TextSize::Xl, "XL", "Extra large"),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (s, word, tip))| {
                choice(
                    format!("ink-size-{i}"),
                    None,
                    Some((word, theme::SANS)),
                    tip,
                    ink.size == s && !mixed,
                    Pick::Size(s),
                    cx,
                )
            })
            .collect();
            if let Some((field, _)) = &self.size_field {
                items.push(
                    div()
                        .flex_1()
                        .min_w(theme::r(40.0))
                        .h(theme::r(30.0))
                        // The field keeps room for its caret, so three digits need the rest.
                        .px(theme::r(2.0))
                        .flex()
                        .items_center()
                        .rounded(theme::r(6.0))
                        .bg(pal.well)
                        .border_1()
                        .border_color(if self.size_typing {
                            pal.accent
                        } else {
                            pal.line_strong
                        })
                        .child(plain_input(field, theme::SMALL).text_center())
                        .into_any_element(),
                );
            }
            parts.push(row("Font size", items));
        }
        if shows.align {
            let items = [
                (Align::Left, assets::ALIGN_LEFT, "Left"),
                (Align::Center, assets::ALIGN_CENTER, "Centre"),
                (Align::Right, assets::ALIGN_RIGHT, "Right"),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (a, icon, tip))| {
                choice(
                    format!("ink-align-{i}"),
                    Some(icon),
                    None,
                    tip,
                    ink.align == a,
                    Pick::Align(a),
                    cx,
                )
            })
            .collect();
            parts.push(row("Text align", items));
        }
        let top = if self.place.is_some() { 58.0 } else { 16.0 };
        Some(
            float_panel(pal, window)
                .id("board-ink")
                .occlude()
                .absolute()
                .left(theme::r(16.0))
                .top(theme::r(top))
                .w(theme::r(206.0))
                .p(theme::r(12.0))
                .flex()
                .flex_col()
                .gap(theme::r(12.0))
                .children(parts)
                .into_any_element(),
        )
    }
}
