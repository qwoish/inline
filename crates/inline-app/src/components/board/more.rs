//! What a board does with what's selected, beyond moving it: copies (as things, and as one
//! picture), order, lock, lining up, bigger words, crops, and the right-click menu.

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ObjectFit, ParentElement, Pixels, Point, RenderImage, SharedString, Styled, StyledImage,
    TextRun, Window, div, point, prelude::FluentBuilder, px,
};
use inline_core::{Align, BoardCopy, BoardEdit, BoardNode, Ink, NodeKind, TextSize};

use super::arrange::{self, Side, around, part_shown};
use super::sheet::{Part, Sheet, Words};
use super::{Act, BoardEvent, BoardView, Drag, Rect, Tool, View, bezier, ink, rough, unit_px};
use crate::assets;
use crate::components::{ActionMenu, MenuItem};
use crate::theme::{self, board as unit};

/// The room round several things copied as one picture.
const SHEET_ROOM: f32 = 24.0;
/// How far a copy lands from what it's a copy of.
const BESIDE: f64 = 26.0;
/// A frame's name is never smaller than this on screen.
pub(super) const NAME_LEAST_PX: f32 = 12.0;
/// How close to a crop's edge the pointer takes hold of it, in screen px.
const HOLD_PX: f32 = 10.0;

/// Things copied on a board, to put on this or another one, and where the clipboard was once
/// they were on it. Anything copied since then is what gets pasted instead.
type Copied = Option<(BoardCopy, Option<u32>)>;
thread_local! {
    static COPIED: RefCell<Copied> = const { RefCell::new(None) };
}

/// What was copied on a board is on the clipboard now, as of this change of it.
pub fn copied_at(sequence: u32) {
    COPIED.with(|c| {
        if let Some((_, at)) = c.borrow_mut().as_mut() {
            *at = Some(sequence);
        }
    });
}

/// Whether the last thing copied is things from a board, with the clipboard where it is now.
pub fn has_copied(sequence: u32) -> bool {
    COPIED.with(|c| {
        c.borrow()
            .as_ref()
            .is_some_and(|(_, at)| at.is_none_or(|a| a == sequence))
    })
}

/// What a row of the right-click menu does.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Row {
    Copy,
    CopyFiles,
    Duplicate,
    Crop,
    LineUp(Side),
    Tidy,
    Order(bool),
    Lock(bool),
    Remove,
    Do(Act),
    Paste,
    All,
    Fit,
    FitPicked,
    Whole,
}

/// The right-click menu: where it opened on the board, and what its rows do.
pub(super) struct Menu {
    at: Point<Pixels>,
    rows: Vec<Row>,
    items: Vec<MenuItem>,
}

/// A picture being cropped: where all of it would be, and the part to keep, in board units.
#[derive(Debug, Clone)]
pub(super) struct Cropping {
    pub id: String,
    pub whole: Rect,
    pub part: Rect,
}

/// Words broken into lines as the window breaks them, and the font's own measures.
struct Broken {
    lines: Vec<String>,
    wide: f32,
    ascent: f32,
    descent: f32,
}

fn broken(
    text: &str,
    family: &'static str,
    bold: bool,
    size: f32,
    width: Option<f32>,
    window: &Window,
) -> Broken {
    let mut font = gpui::font(family);
    if bold {
        font.weight = FontWeight::SEMIBOLD;
    }
    let run = TextRun {
        len: text.len(),
        font,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let mut out = Broken {
        lines: vec![],
        wide: 0.0,
        ascent: size * 0.8,
        descent: size * 0.2,
    };
    let Ok(shaped) = window.text_system().shape_text(
        SharedString::from(text.to_string()),
        px(size),
        &[run],
        width.map(px),
        None,
    ) else {
        out.lines = text.lines().map(str::to_owned).collect();
        return out;
    };
    for line in &shaped {
        out.wide = out.wide.max(f32::from(line.width()));
        (out.ascent, out.descent) = (f32::from(line.ascent()), f32::from(line.descent()));
        let mut from = 0;
        for b in line.wrap_boundaries() {
            let to = line
                .runs()
                .get(b.run_ix)
                .and_then(|r| r.glyphs.get(b.glyph_ix))
                .map_or(from, |g| g.index);
            if to > from && line.text.is_char_boundary(to) {
                out.lines.push(line.text[from..to].trim_end().to_string());
                from = to;
            }
        }
        out.lines.push(line.text[from..].trim_end().to_string());
    }
    out
}

impl Broken {
    /// These lines as [`Words`], the first one's top at `top`.
    fn words(
        self,
        x: f32,
        top: f32,
        size: f32,
        line: f32,
        family: &'static str,
        colour: gpui::Hsla,
    ) -> Words {
        let foot = (line - self.ascent - self.descent) / 2.0 + self.ascent;
        Words {
            lines: self
                .lines
                .into_iter()
                .enumerate()
                .map(|(i, l)| (l, top + i as f32 * line + foot))
                .collect(),
            x,
            align: Align::Left,
            family,
            bold: false,
            size,
            colour,
        }
    }
}

/// How tall words are at width `w`, broken into lines as they're drawn, in board units.
fn measured(text: &str, w: f32, size: f32, family: &'static str, window: &Window) -> f32 {
    let lines = broken(text, family, false, size, Some(w), window).lines;
    lines.len().max(1) as f32 * size * unit::LINE_HEIGHT
}

impl BoardView {
    /// How tall a text's words are, measured once for each size and width.
    pub(super) fn words_high(&self, n: &BoardNode, w: f32, size: f32, window: &Window) -> f32 {
        let mut h = DefaultHasher::new();
        (
            &n.text,
            w.to_bits(),
            size.to_bits(),
            ink::family(n.ink.font),
        )
            .hash(&mut h);
        let key = h.finish();
        if let Some((k, high)) = self.heights.borrow().get(&n.id)
            && *k == key
        {
            return *high;
        }
        let high = measured(&n.text, w, size, ink::family(n.ink.font), window);
        self.heights.borrow_mut().insert(n.id.clone(), (key, high));
        high
    }

    /// How big a thing's words are now, counting a drag of its corner under way.
    pub(super) fn words_size(&self, n: &BoardNode) -> f32 {
        let size = n.ink.size.units();
        match &self.drag {
            Some(Drag::Resize {
                id,
                was,
                to,
                words: true,
                ..
            }) if *id == n.id => size * to.0 as f32 / was.0.max(1) as f32,
            _ => size,
        }
    }

    /// Where a frame's name goes, in screen px, and how big it is: in its top corner, or
    /// above it once it would be too small to read there.
    pub(super) fn name_at(&self, n: &BoardNode, r: Rect, k: f32) -> (f32, f32, f32) {
        let size = n.ink.size.units();
        if size * k < NAME_LEAST_PX {
            let px = NAME_LEAST_PX;
            (r.x, r.y - px * 1.6, px)
        } else {
            (r.x + 18.0 * k, r.y + 12.0 * k, size * k)
        }
    }

    /// The selected things that can be changed, and whether some can't.
    fn free(&self) -> (Vec<String>, bool) {
        let Some(b) = &self.board else {
            return (vec![], false);
        };
        let mut locked = false;
        let free = self
            .sel
            .iter()
            .filter(|id| {
                let held = b.node(id).is_some_and(|n| n.locked);
                locked |= held;
                !held
            })
            .cloned()
            .collect();
        (free, locked)
    }

    /// The selected things that can be changed. Says so when all of it is locked.
    pub(super) fn free_or_say(&self, cx: &mut Context<Self>) -> Vec<String> {
        let (free, locked) = self.free();
        if free.is_empty() && locked {
            cx.emit(BoardEvent::Say(
                "It's locked. Ctrl+L unlocks it.".to_string(),
            ));
        }
        free
    }

    /// The selection, and everything the frames in it hold.
    fn with_held(&self) -> Vec<String> {
        let Some(b) = &self.board else { return vec![] };
        let picked: Vec<&BoardNode> = b
            .nodes
            .iter()
            .filter(|n| self.sel.contains(&n.id))
            .collect();
        b.nodes
            .iter()
            .filter(|n| {
                self.sel.contains(&n.id)
                    || picked
                        .iter()
                        .any(|f| f.kind == NodeKind::Frame && f.holds(n))
            })
            .map(|n| n.id.clone())
            .collect()
    }

    /// Shows what changes right away, then saves it.
    fn change(&mut self, edits: Vec<BoardEdit>, cx: &mut Context<Self>) {
        self.optimistic(&edits);
        self.save(edits, true, cx);
        cx.notify();
    }

    // ---- selecting -----------------------------------------------------------------------

    pub(super) fn select_all(&mut self, cx: &mut Context<Self>) {
        let Some(b) = &self.board else { return };
        self.sel = b.nodes.iter().map(|n| n.id.clone()).collect();
        self.edge = None;
        self.just_picked = false;
        self.tool = Tool::Select;
        cx.notify();
    }

    /// Shows what's selected, as big as fits.
    pub(super) fn fit_picked(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.fit_picked_up_to(1.15, window, cx);
    }

    pub(super) fn fit_picked_up_to(&mut self, most: f32, window: &Window, cx: &mut Context<Self>) {
        let (Some(b), Some(last)) = (&self.board, self.last) else {
            return;
        };
        let picked = b.nodes.iter().filter(|n| self.sel.contains(&n.id));
        let Some(r) = around(picked.map(|n| self.rect(n, window))) else {
            self.fit(window, cx);
            return;
        };
        let (w, h) = (f32::from(last.size.width), f32::from(last.size.height));
        self.view = super::fit_up_to(most, r, w, h, unit_px(window));
        self.moved = true;
        cx.notify();
    }

    /// Goes to 100 %, keeping what's in the middle there.
    pub(super) fn whole_size(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(last) = self.last else { return };
        let (cx0, cy0) = self.seen_area(window, 0.0).centre();
        let k = unit_px(window);
        self.view = View {
            x: f32::from(last.size.width) / 2.0 - cx0 * k,
            y: f32::from(last.size.height) / 2.0 - cy0 * k,
            z: 1.0,
        };
        self.moved = true;
        cx.notify();
    }

    // ---- copies --------------------------------------------------------------------------

    /// Keeps the selection for pasting on a board. Says how many things that is.
    fn keep_copy(&mut self, cx: &mut Context<Self>) -> usize {
        self.flush_nudge(cx);
        match self.vault.copy_from_board(&self.slug, &self.with_held()) {
            Ok(copy) if !copy.is_empty() => {
                let n = copy.len();
                COPIED.with(|c| *c.borrow_mut() = Some((copy, None)));
                n
            }
            Ok(_) => 0,
            Err(e) => {
                cx.emit(BoardEvent::Say(e.to_string()));
                0
            }
        }
    }

    /// Ctrl+C: words as words, one picture as itself, anything else as one picture. All of
    /// it can be pasted on a board as the things they are.
    pub(super) fn copy_picked(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.sel.is_empty() || self.keep_copy(cx) == 0 {
            return false;
        }
        let one = match self.sel.as_slice() {
            [id] => self.board.as_ref().and_then(|b| b.node(id)).cloned(),
            _ => None,
        };
        match one {
            Some(n) if n.kind == NodeKind::Text => cx.emit(BoardEvent::CopyWords(n.text)),
            Some(n) if n.kind.is_media() && n.crop.is_none() && self.media_path(&n).is_some() => {
                cx.emit(BoardEvent::Copy(self.selected_files()));
            }
            Some(n) if n.crop.is_some() => {
                self.sheet = self.sheet_of(&[n.id], true, window);
                cx.emit(BoardEvent::CopyDrawn(1));
            }
            _ => {
                let ids = self.with_held();
                self.sheet = self.sheet_of(&ids, false, window);
                cx.emit(BoardEvent::CopyDrawn(ids.len()));
            }
        }
        true
    }

    /// Puts what was copied on a board on this one, round the pointer or in the middle.
    pub fn paste_copied(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(copy) = COPIED.with(|c| c.borrow().as_ref().map(|(c, _)| c.clone())) else {
            return;
        };
        let Some((l, t, r, b)) = copy.bounds() else {
            return;
        };
        let (x, y) = self.drop_point(self.pointer.get(), window);
        let edit = BoardEdit::Paste {
            copy,
            dx: (x - (l + r) as f32 / 2.0).round() as f64,
            dy: (y - (t + b) as f32 / 2.0).round() as f64,
        };
        self.save_and_select(vec![edit], cx);
    }

    pub(super) fn duplicate(&mut self, cx: &mut Context<Self>) {
        self.flush_nudge(cx);
        match self.vault.copy_from_board(&self.slug, &self.with_held()) {
            Ok(copy) if !copy.is_empty() => self.save_and_select(
                vec![BoardEdit::Paste {
                    copy,
                    dx: BESIDE,
                    dy: BESIDE,
                }],
                cx,
            ),
            Ok(_) => {}
            Err(e) => cx.emit(BoardEvent::Say(e.to_string())),
        }
    }

    /// Hands the selection to Windows to drop somewhere else: pictures as their files, and
    /// anything with words or shapes in it as one picture. Says whether there was something.
    pub(super) fn drag_out(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(b) = &self.board else { return false };
        let ids = self.with_held();
        let nodes: Vec<&BoardNode> = b.nodes.iter().filter(|n| ids.contains(&n.id)).collect();
        if nodes.is_empty() {
            return false;
        }
        let drawn = |sheet: Option<Sheet>| -> Option<crate::drag_out::Draw> {
            let sheet = sheet?;
            Some(Box::new(move || {
                super::sheet::draw(sheet)?
                    .png()
                    .ok_or_else(|| "Couldn't draw it.".to_string())
            }))
        };
        let mut files = Vec::new();
        if nodes.iter().all(|n| n.kind.is_media()) {
            for n in nodes {
                let Some(path) = self.media_path(n) else {
                    continue;
                };
                let title = n
                    .item
                    .as_ref()
                    .and_then(|i| self.things.get(&i.to_ascii_uppercase()))
                    .map(|t| t.title.clone())
                    .or_else(|| Some(path.file_stem()?.to_string_lossy().into_owned()))
                    .unwrap_or_default();
                let own = n
                    .crop
                    .and_then(|_| drawn(self.sheet_of(std::slice::from_ref(&n.id), true, window)));
                files.push((path, title, own));
            }
        } else if let Some(d) = drawn(self.sheet_of(&ids, false, window)) {
            files.push((PathBuf::new(), b.title.clone(), Some(d)));
        }
        if files.is_empty() {
            return false;
        }
        crate::drag_out::start_drawn(files, window, cx);
        true
    }

    // ---- order, lock, lining up -----------------------------------------------------------

    pub(super) fn order(&mut self, front: bool, cx: &mut Context<Self>) {
        let ids = self.sel.clone();
        if !ids.is_empty() {
            self.change(vec![BoardEdit::Order { ids, front }], cx);
        }
    }

    /// Locks what's selected, or unlocks it when all of it is locked.
    pub(super) fn lock_picked(&mut self, cx: &mut Context<Self>) {
        let (free, _) = self.free();
        let on = !free.is_empty();
        let ids = if on { free } else { self.sel.clone() };
        let n = ids.len();
        if n == 0 {
            return;
        }
        let edits = ids.into_iter().map(|id| BoardEdit::Lock { id, on });
        self.change(edits.collect(), cx);
        let it = if n == 1 { "it" } else { "them" };
        cx.emit(BoardEvent::Say(if on {
            format!("Locked. Ctrl+L unlocks {it}.")
        } else {
            "Unlocked.".to_string()
        }));
    }

    /// What lining up moves: each thing selected with what goes along, and its box. What a
    /// selected frame holds goes with the frame; loose arrows and locked things stay.
    fn movers(&self, window: &Window) -> Vec<(Rect, Vec<String>)> {
        let Some(b) = &self.board else { return vec![] };
        let (free, _) = self.free();
        let picked: Vec<&BoardNode> = b.nodes.iter().filter(|n| free.contains(&n.id)).collect();
        let frames: Vec<&BoardNode> = picked
            .iter()
            .copied()
            .filter(|n| n.kind == NodeKind::Frame)
            .collect();
        picked
            .iter()
            .filter(|n| n.kind != NodeKind::Arrow && !frames.iter().any(|f| f.holds(n)))
            .map(|n| {
                let mut ids = vec![n.id.clone()];
                if n.kind == NodeKind::Frame {
                    let held = b.nodes.iter().filter(|o| n.holds(o) && !o.locked);
                    ids.extend(held.map(|o| o.id.clone()));
                }
                (self.rect(n, window), ids)
            })
            .collect()
    }

    fn move_to(
        &mut self,
        movers: Vec<(Rect, Vec<String>)>,
        to: Vec<(f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        let Some(b) = &self.board else { return };
        let mut edits = Vec::new();
        for ((r, ids), at) in movers.into_iter().zip(to) {
            let (dx, dy) = ((at.0 - r.x).round() as i64, (at.1 - r.y).round() as i64);
            if (dx, dy) == (0, 0) {
                continue;
            }
            for n in ids.iter().filter_map(|id| b.node(id)) {
                edits.push(BoardEdit::Place {
                    id: n.id.clone(),
                    x: Some((n.x + dx) as f64),
                    y: Some((n.y + dy) as f64),
                    w: None,
                    h: None,
                });
            }
        }
        self.change(edits, cx);
    }

    fn line_up(&mut self, side: Side, window: &Window, cx: &mut Context<Self>) {
        let movers = self.movers(window);
        let rects: Vec<Rect> = movers.iter().map(|m| m.0).collect();
        self.move_to(movers, arrange::align(&rects, side), cx);
    }

    fn tidy(&mut self, window: &Window, cx: &mut Context<Self>) {
        let movers = self.movers(window);
        let named = |id: &String| {
            let n = self.board.as_ref().and_then(|b| b.node(id));
            n.is_some_and(|n| n.kind == NodeKind::Frame && !n.text.trim().is_empty())
        };
        // A frame's name sits above it when you're zoomed out, so frames get room for it.
        let names = movers.iter().filter_map(|m| m.1.first()).any(named);
        let head = if names { NAME_ROOM } else { 0.0 };
        let rects = movers.iter().map(|m| Rect {
            y: m.0.y - head,
            h: m.0.h + head,
            ..m.0
        });
        let to = arrange::tidy(&rects.collect::<Vec<_>>());
        let to = to.into_iter().map(|(x, y)| (x, y + head)).collect();
        self.move_to(movers, to, cx);
    }

    /// Finds what the things being moved line up with, for the last bit of the way and the
    /// lines that show it. Ctrl moves freely.
    pub(super) fn find_guides(&mut self, window: &Window) {
        self.guides = ((0.0, 0.0), vec![]);
        let (Some(Drag::Move { was, .. }), Some(b)) = (&self.drag, &self.board) else {
            return;
        };
        if window.modifiers().control {
            return;
        }
        let (dx, dy) = self.drag_delta(window);
        let seen = self.seen_area(window, 0.0);
        let mut mine = Vec::new();
        let mut others = Vec::new();
        for n in b.nodes.iter().filter(|n| n.kind != NodeKind::Arrow) {
            if let Some((_, x, y)) = was.iter().find(|(id, ..)| *id == n.id) {
                mine.push(Rect {
                    x: *x as f32 + dx,
                    y: *y as f32 + dy,
                    w: n.w as f32,
                    h: self.rect(n, window).h,
                });
            } else if n.kind != NodeKind::Drawing {
                let r = self.rect(n, window);
                if r.meets(&seen) {
                    others.push(r);
                }
            }
        }
        if let Some(all) = around(mine) {
            self.guides = arrange::snap(all, &others, 6.0 / self.k(window));
        }
    }

    // ---- the size of words -----------------------------------------------------------------

    /// Makes the words selected this size, or this much bigger: text grows with its words,
    /// so its lines break where they did.
    pub(super) fn size_words(&mut self, to: impl Fn(TextSize) -> TextSize, cx: &mut Context<Self>) {
        let Some(b) = &self.board else { return };
        let mut edits = Vec::new();
        for n in &b.nodes {
            let has = match n.kind {
                NodeKind::Text | NodeKind::Frame => true,
                NodeKind::Box | NodeKind::Circle | NodeKind::Diamond => !n.text.trim().is_empty(),
                _ => false,
            };
            if !has || n.locked || !self.sel.contains(&n.id) {
                continue;
            }
            edits.extend(sized(n, to(n.ink.size)));
        }
        if !edits.is_empty() {
            self.change(edits, cx);
        }
    }

    /// The size new words start at: the last one picked, unless it's too small to read at
    /// this zoom.
    pub(super) fn readable(&self, size: TextSize) -> TextSize {
        const READ_PX: f32 = 16.0;
        let k = self.k_seen.max(0.01);
        if self.size_picked || size.units() * k >= 11.0 {
            size
        } else {
            TextSize::of(READ_PX / k)
        }
    }

    // ---- cropping ------------------------------------------------------------------------

    /// The picture's size in pixels, when this node is a picture Inline can read.
    fn picture_size(&self, n: &BoardNode) -> Option<(f32, f32)> {
        if n.kind != NodeKind::Picture {
            return None;
        }
        let (w, h) = inline_core::image_size(&self.media_path(n)?).ok()?;
        Some((w.max(1) as f32, h.max(1) as f32))
    }

    pub(super) fn start_crop(&mut self, id: &str, window: &Window, cx: &mut Context<Self>) {
        let Some(n) = self.board.as_ref().and_then(|b| b.node(id)).cloned() else {
            return;
        };
        let Some(size) = self.picture_size(&n) else {
            cx.emit(BoardEvent::Say("That one can't be cropped.".into()));
            return;
        };
        let r = self.rect(&n, window);
        let [x, y, w, h] = part_shown(n.crop, size, r.w / r.h.max(1.0));
        let (ww, wh) = (r.w / w.max(0.01), r.h / h.max(0.01));
        self.sel = vec![n.id.clone()];
        self.tool = Tool::Select;
        self.cropping = Some(Cropping {
            id: n.id,
            whole: Rect {
                x: r.x - x * ww,
                y: r.y - y * wh,
                w: ww,
                h: wh,
            },
            part: r,
        });
        cx.notify();
    }

    /// Keeps the part picked. The picture itself stays whole.
    pub(super) fn end_crop(&mut self, keep: bool, cx: &mut Context<Self>) {
        let Some(c) = self.cropping.take() else {
            return;
        };
        cx.notify();
        let Some(n) = self.board.as_ref().and_then(|b| b.node(&c.id)) else {
            return;
        };
        if !keep {
            return;
        }
        let (w, h) = (c.whole.w.max(1.0), c.whole.h.max(1.0));
        let crop = [
            (c.part.x - c.whole.x) / w,
            (c.part.y - c.whole.y) / h,
            c.part.w / w,
            c.part.h / h,
        ];
        let place = BoardEdit::Place {
            id: c.id.clone(),
            x: Some(c.part.x.round() as f64),
            y: Some(c.part.y.round() as f64),
            w: Some(c.part.w.round() as f64),
            h: Some(c.part.h.round() as f64),
        };
        if c.part == Rect::of(n) {
            return;
        }
        self.change(
            vec![
                BoardEdit::Crop {
                    id: c.id,
                    crop: Some(crop),
                },
                place,
            ],
            cx,
        );
    }

    /// All of the picture again, in the crop under way.
    pub(super) fn crop_none(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = &mut self.cropping {
            c.part = c.whole;
            cx.notify();
        }
    }

    /// The side or corner of the crop the pointer is on (-1, 0 or 1 across and down), 0 and 0
    /// for its middle.
    pub(super) fn crop_grip(&self, p: (f32, f32), window: &Window) -> Option<(i8, i8)> {
        let c = self.cropping.as_ref()?;
        let near = HOLD_PX / self.k(window);
        let r = c.part;
        let grown = Rect {
            x: r.x - near,
            y: r.y - near,
            w: r.w + near * 2.0,
            h: r.h + near * 2.0,
        };
        if !grown.contains(p) {
            return None;
        }
        let side = |v: f32, from: f32, len: f32| {
            if (v - from).abs() <= near.min(len / 3.0) || v < from {
                -1
            } else if (v - from - len).abs() <= near.min(len / 3.0) || v > from + len {
                1
            } else {
                0
            }
        };
        Some((side(p.0, r.x, r.w), side(p.1, r.y, r.h)))
    }

    /// The picture being cropped: all of it faint, the part to keep as it is, and what to
    /// pull it by.
    pub(super) fn crop_layer(
        &self,
        image: Option<std::sync::Arc<RenderImage>>,
        window: &Window,
    ) -> Option<AnyElement> {
        let c = self.cropping.as_ref()?;
        let (whole, part) = (self.screen(c.whole, window), self.screen(c.part, window));
        let pal = self.pal;
        let at = |r: Rect| {
            div()
                .absolute()
                .left(px(r.x))
                .top(px(r.y))
                .w(px(r.w))
                .h(px(r.h))
        };
        let show = |i: &std::sync::Arc<RenderImage>| {
            crate::pictures::decoded(i.clone())
                .size_full()
                .object_fit(ObjectFit::Fill)
        };
        let line = theme::to_pixels(window, 2.0);
        let g = f32::from(theme::to_pixels(window, 11.0));
        let grips = [
            (0.0, 0.0),
            (0.5, 0.0),
            (1.0, 0.0),
            (0.0, 0.5),
            (1.0, 0.5),
            (0.0, 1.0),
            (0.5, 1.0),
            (1.0, 1.0),
        ];
        Some(
            div()
                .absolute()
                .inset_0()
                .when_some(image, |el, i| {
                    el.child(
                        at(whole)
                            .bg(self.ground())
                            .child(div().size_full().opacity(0.3).child(show(&i))),
                    )
                    .child(
                        at(part).overflow_hidden().child(
                            at(Rect {
                                x: whole.x - part.x,
                                y: whole.y - part.y,
                                ..whole
                            })
                            .child(show(&i)),
                        ),
                    )
                })
                .child(at(part).border(line).border_color(pal.accent))
                .children(grips.map(|(fx, fy)| {
                    div()
                        .absolute()
                        .left(px(part.x + part.w * fx - g / 2.0))
                        .top(px(part.y + part.h * fy - g / 2.0))
                        .size(px(g))
                        .rounded(theme::to_pixels(window, 3.0))
                        .bg(pal.accent)
                        .border(line)
                        .border_color(self.ground())
                }))
                .into_any_element(),
        )
    }

    // ---- the right-click menu --------------------------------------------------------------

    pub(super) fn right_click(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_pen(cx);
        self.end_crop(true, cx);
        self.just_picked = false;
        self.pointer.set(Some(ev.position));
        let p = self.to_board(ev.position, window);
        if let Some(id) = self.hit(p, window) {
            self.edge = None;
            if !self.sel.contains(&id) {
                self.sel = vec![id];
            }
        } else if let Some(e) = self.hit_edge(p, window) {
            self.sel.clear();
            self.edge = Some(e);
        } else if self.on_picked(p, window) {
            // The middle of a frame you selected, or between what you selected.
            self.edge = None;
        } else {
            self.open_menu(ev.position, self.ground_rows(), cx);
            return;
        }
        let rows = self.picked_rows();
        self.open_menu(ev.position, rows, cx);
    }

    /// Whether a board point is on something selected, wherever on it.
    fn on_picked(&self, p: (f32, f32), window: &Window) -> bool {
        let Some(b) = &self.board else { return false };
        let picked = b.nodes.iter().filter(|n| self.sel.contains(&n.id));
        picked.map(|n| self.rect(n, window)).any(|r| r.contains(p))
    }

    fn open_menu(
        &mut self,
        at: Point<Pixels>,
        rows: Vec<(Vec<Row>, MenuItem)>,
        cx: &mut Context<Self>,
    ) {
        let o = self.last.map_or(Point::default(), |b| b.origin);
        let (rows, items): (Vec<Vec<Row>>, Vec<MenuItem>) = rows.into_iter().unzip();
        self.menu = Some(Menu {
            at: point(at.x - o.x, at.y - o.y),
            rows: rows.into_iter().flatten().collect(),
            items,
        });
        cx.stop_propagation();
        cx.notify();
    }

    /// What a click on open ground offers.
    fn ground_rows(&self) -> Vec<(Vec<Row>, MenuItem)> {
        let row = |r: Row, name: &str, keys: &str| (vec![r], MenuItem::from(name).hint(keys));
        let mut out = vec![row(Row::Paste, "Paste", "Ctrl V")];
        if self.board.as_ref().is_some_and(|b| !b.nodes.is_empty()) {
            out.push(row(Row::All, "Select all", "Ctrl A"));
            let (r, m) = row(Row::Fit, "Show everything", "0");
            out.push((r, m.apart()));
            if !self.sel.is_empty() {
                out.push(row(Row::FitPicked, "Show what's selected", "2"));
            }
            out.push(row(Row::Whole, "100 %", "1"));
        }
        out
    }

    /// What a click on something selected offers.
    fn picked_rows(&self) -> Vec<(Vec<Row>, MenuItem)> {
        let row = |r: Row, name: &str| (vec![r], MenuItem::from(name));
        let keys = |(r, m): (Vec<Row>, MenuItem), k: &str| (r, m.hint(k));
        let apart = |(r, m): (Vec<Row>, MenuItem)| (r, m.apart());
        if self.edge.is_some() {
            return self
                .acts()
                .into_iter()
                .map(|(act, words)| match act {
                    Act::Remove => (
                        vec![Row::Do(act)],
                        MenuItem::from(words).hint("Del").danger().apart(),
                    ),
                    _ => (vec![Row::Do(act)], MenuItem::from(words)),
                })
                .collect();
        }
        let Some(b) = &self.board else { return vec![] };
        let picked: Vec<&BoardNode> = b
            .nodes
            .iter()
            .filter(|n| self.sel.contains(&n.id))
            .collect();
        let locked = picked.iter().all(|n| n.locked);
        let media = picked.iter().filter(|n| n.kind.is_media()).count();
        let mut out = Vec::new();
        match picked.as_slice() {
            [n] => {
                let as_it_is = n.kind == NodeKind::Text || (n.kind.is_media() && media == 1);
                let name = if as_it_is {
                    "Copy"
                } else {
                    "Copy as one picture"
                };
                out.push(keys(row(Row::Copy, name), "Ctrl C"));
                if n.crop.is_some() {
                    out.push(row(Row::CopyFiles, "Copy the whole picture"));
                }
            }
            _ => {
                out.push(keys(row(Row::Copy, "Copy as one picture"), "Ctrl C"));
                if media > 0 {
                    out.push(row(Row::CopyFiles, "Copy as files"));
                }
            }
        }
        out.push(keys(row(Row::Duplicate, "Duplicate"), "Ctrl D"));
        if let [n] = picked.as_slice()
            && n.kind == NodeKind::Picture
            && !n.locked
        {
            out.push(row(Row::Crop, "Crop"));
        }
        let movable = picked
            .iter()
            .filter(|n| !n.locked && n.kind != NodeKind::Arrow)
            .count();
        if movable > 1 {
            use Side::*;
            out.push((
                [Left, Centre, Right, Top, Middle, Bottom]
                    .map(Row::LineUp)
                    .to_vec(),
                MenuItem::tools(vec![
                    (assets::LINE_UP_LEFT, "Line up left sides"),
                    (assets::LINE_UP_CENTRE, "Line up centres"),
                    (assets::LINE_UP_RIGHT, "Line up right sides"),
                    (assets::LINE_UP_TOP, "Line up tops"),
                    (assets::LINE_UP_MIDDLE, "Line up middles"),
                    (assets::LINE_UP_BOTTOM, "Line up bottoms"),
                ])
                .apart(),
            ));
            out.push(row(Row::Tidy, "Tidy into rows"));
        }
        out.push(keys(apart(row(Row::Order(true), "Bring to front")), "]"));
        out.push(keys(row(Row::Order(false), "Send to back"), "["));
        let name = if locked { "Unlock" } else { "Lock" };
        out.push(keys(row(Row::Lock(!locked), name), "Ctrl L"));
        if !locked {
            out.push((
                vec![Row::Remove],
                MenuItem::from("Remove").hint("Del").danger().apart(),
            ));
        }
        out
    }

    fn pick_row(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.menu.take().and_then(|m| m.rows.get(i).cloned()) else {
            return;
        };
        cx.notify();
        match row {
            Row::Copy => {
                self.copy_picked(window, cx);
            }
            Row::CopyFiles => {
                self.keep_copy(cx);
                cx.emit(BoardEvent::Copy(self.selected_files()));
            }
            Row::Duplicate => self.duplicate(cx),
            Row::Crop => {
                if let Some(id) = self.sel.first().cloned() {
                    self.start_crop(&id, window, cx);
                }
            }
            Row::LineUp(side) => self.line_up(side, window, cx),
            Row::Tidy => self.tidy(window, cx),
            Row::Order(front) => self.order(front, cx),
            Row::Lock(_) => self.lock_picked(cx),
            Row::Remove => self.remove_selected(cx),
            Row::Do(act) => self.act(act, window, cx),
            Row::Paste => cx.emit(BoardEvent::Paste),
            Row::All => self.select_all(cx),
            Row::Fit => self.fit(window, cx),
            Row::FitPicked => self.fit_picked(window, cx),
            Row::Whole => self.whole_size(window, cx),
        }
    }

    pub(super) fn menu_layer(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.menu.as_ref()?;
        let last = self.last?;
        let me = cx.entity().downgrade();
        let menu = ActionMenu::new("board-menu", self.pal, m.items.clone()).on_select(
            std::rc::Rc::new(move |i, window, cx| {
                let _ = me.update(cx, |b, cx| b.pick_row(*i, window, cx));
            }),
        );
        // Inside the board, above the pointer when there's no room under it.
        let high = theme::to_pixels(window, menu.rows() as f32 * theme::MENU_ROW_PX + 12.0);
        let wide = theme::to_pixels(window, theme::MENU_PX + 60.0);
        let left = m.at.x.min(last.size.width - wide).max(px(8.0));
        let top = m.at.y.min(last.size.height - high - px(8.0)).max(px(8.0));
        Some(
            div()
                .absolute()
                .left(left)
                .top(top)
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    if this.menu.take().is_some() {
                        cx.notify();
                    }
                }))
                .child(menu)
                .into_any_element(),
        )
    }

    // ---- as one picture --------------------------------------------------------------------

    /// These things as one picture to draw: with some room and the board's ground round them,
    /// or `bare`, for one picture on its own.
    pub(super) fn sheet_of(&self, ids: &[String], bare: bool, window: &Window) -> Option<Sheet> {
        let b = self.board.as_ref()?;
        let pal = self.pal;
        let on = |id: &str| ids.iter().any(|i| i == id);
        let nodes: Vec<&BoardNode> = b.nodes.iter().filter(|n| on(&n.id)).collect();
        let mut frames = Vec::new();
        let mut lines = Vec::new();
        let mut things = Vec::new();
        let mut labels = Vec::new();
        let mut boxes: Vec<Rect> = Vec::new();
        let line_part = |pts: &[(f32, f32)], ink: &Ink, id: &str| Part::Drawn {
            sketch: ink::line_sketch(pts, ink, rough::seed_of(id)),
            at: (0.0, 0.0),
            ink: ink.clone(),
            stroke: ink::ink_colour(ink, &pal),
            fill: None,
        };
        let points = |pts: &[(f32, f32)]| {
            around(pts.iter().map(|p| Rect {
                x: p.0 - 8.0,
                y: p.1 - 8.0,
                w: 16.0,
                h: 16.0,
            }))
        };
        let label = |text: &str, at: (f32, f32)| {
            let size = 15.0;
            let words = broken(text, theme::SANS, false, size, None, window);
            let (w, h) = (words.wide + 18.0, size * 1.47);
            let r = Rect {
                x: at.0 - w / 2.0,
                y: at.1 - size * 0.8,
                w,
                h,
            };
            let words = Words {
                align: Align::Center,
                ..words.words(at.0, r.y, size, h, theme::SANS, pal.text)
            };
            let slab = Part::Slab {
                rect: r,
                corner: 6.0,
                colour: self.ground(),
                edge: None,
            };
            (r, [slab, Part::Words(words)])
        };
        for n in &nodes {
            let r = self.rect(n, window);
            if n.kind == NodeKind::Arrow {
                let Some((a, z)) = self.arrow_ends(n, window) else {
                    continue;
                };
                lines.push(line_part(&[a, z], &n.ink, &n.id));
                boxes.extend(points(&[a, z]));
                if !n.text.is_empty() {
                    let (r, parts) = label(&n.text, ((a.0 + z.0) / 2.0, (a.1 + z.1) / 2.0));
                    boxes.push(r);
                    labels.extend(parts);
                }
                continue;
            }
            boxes.push(r);
            self.sheet_node(n, r, bare, window, &mut frames, &mut things);
        }
        for e in b.edges.iter().filter(|e| on(&e.from) && on(&e.to)) {
            let Some(c) = self.curve(&e.from, &e.to, window) else {
                continue;
            };
            let pts: Vec<(f32, f32)> = (0..=10).map(|i| bezier(&c, i as f32 / 10.0)).collect();
            lines.push(line_part(&pts, &e.ink, &e.id));
            boxes.extend(points(&pts));
            if !e.label.is_empty() {
                let (r, parts) = label(&e.label, bezier(&c, 0.5));
                boxes.push(r);
                labels.extend(parts);
            }
        }
        let mut area = around(boxes)?;
        if !bare {
            area = Rect {
                x: area.x - SHEET_ROOM,
                y: area.y - SHEET_ROOM,
                w: area.w + SHEET_ROOM * 2.0,
                h: area.h + SHEET_ROOM * 2.0,
            };
        }
        frames.extend(lines);
        frames.extend(things);
        frames.extend(labels);
        Some(Sheet {
            area,
            ground: self.ground(),
            parts: frames,
        })
    }

    /// One thing's parts, as [`Self::node_element`] draws it.
    fn sheet_node(
        &self,
        n: &BoardNode,
        r: Rect,
        bare: bool,
        window: &Window,
        frames: &mut Vec<Part>,
        things: &mut Vec<Part>,
    ) {
        let pal = self.pal;
        let size = n.ink.size.units();
        match n.kind {
            NodeKind::Frame => {
                frames.push(Part::Slab {
                    rect: r,
                    corner: unit::FRAME_CORNER,
                    colour: pal.line,
                    edge: None,
                });
                if !n.text.trim().is_empty() {
                    let name = broken(&n.text, theme::SANS, true, size, None, window);
                    let words = Words {
                        bold: true,
                        ..name.words(
                            r.x + 18.0,
                            r.y + 12.0,
                            size,
                            size * 1.41,
                            theme::SANS,
                            pal.text,
                        )
                    };
                    frames.push(Part::Name { frame: r, words });
                }
            }
            NodeKind::Picture | NodeKind::Gif | NodeKind::Video => {
                let play = n.kind == NodeKind::Video;
                let path = self.media_path(n).and_then(|p| {
                    // A video's own file isn't a picture: its still is.
                    if play {
                        self.copies.get(&p).and_then(|c| c.mid.clone())
                    } else {
                        Some(p)
                    }
                });
                match path {
                    Some(path) => things.push(Part::Picture {
                        marks: crate::marks::to_draw(&path).filter(|_| n.kind == NodeKind::Picture),
                        path,
                        crop: n.crop,
                        rect: r,
                        corner: if bare { 0.0 } else { unit::PICTURE_CORNER },
                        play,
                    }),
                    None => things.push(Part::Slab {
                        rect: r,
                        corner: unit::PICTURE_CORNER,
                        colour: pal.surface_hi,
                        edge: None,
                    }),
                }
            }
            NodeKind::Note | NodeKind::Website | NodeKind::File => {
                things.push(Part::Slab {
                    rect: r,
                    corner: unit::CARD_CORNER,
                    colour: pal.surface,
                    edge: Some(pal.line),
                });
                let (title, body) = self.card_words(n);
                let body: String = crate::markdown::spans(&body)
                    .into_iter()
                    .map(|s| s.text)
                    .collect();
                let (line, wide) = (23.0, (r.w - 36.0).max(20.0));
                let mut top = r.y + 16.0;
                for (text, bold, size) in [
                    (title, true, unit::CARD_TITLE),
                    (body, false, unit::CARD_TEXT),
                ] {
                    let mut words = broken(&text, theme::SANS, bold, size, Some(wide), window);
                    // Only what the card has room for.
                    let room = ((r.y + r.h - top) / line).ceil().max(0.0) as usize;
                    words.lines.truncate(room);
                    let high = words.lines.len() as f32 * line;
                    let muted = !bold && n.kind == NodeKind::Website;
                    let colour = match (bold, muted) {
                        (true, _) => pal.text,
                        (_, true) => pal.muted,
                        _ => pal.ink,
                    };
                    things.push(Part::Words(Words {
                        bold,
                        ..words.words(r.x + 18.0, top, size, line, theme::SANS, colour)
                    }));
                    top += high + 6.0;
                }
            }
            NodeKind::Text => {
                let family = ink::family(n.ink.font);
                let x = match n.ink.align {
                    Align::Left => r.x,
                    Align::Center => r.x + r.w / 2.0,
                    Align::Right => r.x + r.w,
                };
                let words = broken(&n.text, family, false, size, Some(r.w), window);
                things.push(Part::Words(Words {
                    align: n.ink.align,
                    ..words.words(
                        x,
                        r.y,
                        size,
                        size * unit::LINE_HEIGHT,
                        family,
                        ink::ink_colour(&n.ink, &pal),
                    )
                }));
            }
            NodeKind::Box | NodeKind::Circle | NodeKind::Diamond | NodeKind::Drawing => {
                let sketch = self.sketch_of(n, r.w.round(), r.h.round());
                things.push(Part::Drawn {
                    sketch: (*sketch).clone(),
                    at: (r.x, r.y),
                    ink: n.ink.clone(),
                    stroke: ink::ink_colour(&n.ink, &pal),
                    fill: ink::fill_colours(&n.ink, &pal),
                });
                if n.text.trim().is_empty() {
                    return;
                }
                let family = ink::family(n.ink.font);
                let pad = if n.kind == NodeKind::Diamond {
                    r.w / 4.0
                } else {
                    10.0
                };
                let wide = (r.w - pad * 2.0).max(8.0);
                let words = broken(&n.text, family, false, size, Some(wide), window);
                let line = size * unit::LINE_HEIGHT;
                let high = words.lines.len() as f32 * line;
                things.push(Part::Words(Words {
                    align: Align::Center,
                    ..words.words(
                        r.x + r.w / 2.0,
                        r.y + (r.h - high) / 2.0,
                        size,
                        line,
                        family,
                        ink::ink_colour(&n.ink, &pal),
                    )
                }));
            }
            NodeKind::Arrow => {}
        }
    }
}

/// The room over a frame for its name when things are tidied, in board units.
const NAME_ROOM: f32 = 40.0;

/// The edits that make a thing's words this size. A text's box grows with them.
pub(super) fn sized(n: &BoardNode, size: TextSize) -> Vec<BoardEdit> {
    if size == n.ink.size {
        return vec![];
    }
    let mut out = vec![BoardEdit::Ink {
        id: n.id.clone(),
        ink: Ink {
            size,
            ..n.ink.clone()
        },
    }];
    if n.kind == NodeKind::Text {
        let by = size.units() as f64 / n.ink.size.units() as f64;
        out.push(BoardEdit::Place {
            id: n.id.clone(),
            x: None,
            y: None,
            // Up, never down: a hair less room would break a line that fitted.
            w: Some((n.w as f64 * by).ceil()),
            h: Some((n.h as f64 * by).round()),
        });
    }
    out
}

/// The crop after pulling one side, a corner or its middle by so much: never outside the
/// picture, and never too small to see.
pub(super) fn pulled(was: Rect, whole: Rect, grip: (i8, i8), by: (f32, f32)) -> Rect {
    let least = (whole.w.min(whole.h) * 0.05).max(8.0);
    let along = |from: f32, len: f32, lo: f32, hi: f32, side: i8, by: f32, both: bool| {
        let (mut a, mut z) = (from, from + len);
        match side {
            -1 => a = (a + by).clamp(lo, (z - least).max(lo)),
            1 => z = (z + by).clamp((a + least).min(hi), hi),
            _ if both => {
                let by = by.clamp(lo - a, (hi - z).max(lo - a));
                a += by;
                z += by;
            }
            _ => {}
        }
        (a, z - a)
    };
    let middle = grip == (0, 0);
    let (x, w) = along(
        was.x,
        was.w,
        whole.x,
        whole.x + whole.w,
        grip.0,
        by.0,
        middle,
    );
    let (y, h) = along(
        was.y,
        was.h,
        whole.y,
        whole.y + whole.h,
        grip.1,
        by.1,
        middle,
    );
    Rect { x, y, w, h }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crop_stays_inside_its_picture() {
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: 400.0,
            h: 200.0,
        };
        let r = |x, y, w, h| Rect { x, y, w, h };
        assert_eq!(
            pulled(whole, whole, (1, 1), (-100.0, -50.0)),
            r(0.0, 0.0, 300.0, 150.0)
        );
        assert_eq!(
            pulled(whole, whole, (-1, 0), (40.0, 99.0)),
            r(40.0, 0.0, 360.0, 200.0)
        );
        // Past the edge, and through the other side.
        assert_eq!(pulled(whole, whole, (1, 0), (50.0, 0.0)), whole);
        assert_eq!(
            pulled(whole, whole, (1, 0), (-900.0, 0.0)),
            r(0.0, 0.0, 10.0, 200.0)
        );
        // Moving it as a whole keeps its size.
        let part = r(100.0, 50.0, 100.0, 100.0);
        assert_eq!(
            pulled(part, whole, (0, 0), (900.0, -900.0)),
            r(300.0, 0.0, 100.0, 100.0)
        );
    }

    #[test]
    fn pasting_takes_whatever_was_copied_last() {
        COPIED.with(|c| *c.borrow_mut() = None);
        assert!(!has_copied(4));
        COPIED.with(|c| *c.borrow_mut() = Some((BoardCopy::default(), None)));
        assert!(has_copied(4), "still on its way to the clipboard");
        copied_at(5);
        assert!(has_copied(5));
        assert!(!has_copied(6), "something else was copied since");
    }
}
