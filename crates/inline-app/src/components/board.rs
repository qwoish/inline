//! A board: plain open ground you pan and zoom, holding pictures, notes,
//! websites, words, shapes, frames and arrows. It's its own entity, so it keeps its place and
//! selection while another tab shows, and draws nothing then.
//!
//! GPUI 0.2.2 can't scale ordinary elements, so the board lays every node out at the current
//! zoom itself. Every change is a small edit on the board file (`inline_core::BoardEdit`),
//! saved in order in the background so the window never waits for the disk. A drag saves once,
//! when it ends.

mod arrange;
mod ink;
mod more;
mod rough;
mod sheet;
mod shelf;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Instant;

use gpui::{
    AnyElement, AppContext, Bounds, Context, CursorStyle, DispatchPhase, Entity, EventEmitter,
    ExternalPaths, FontWeight, Hsla, InteractiveElement, IntoElement, Keystroke, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement, Pixels, Point, Render,
    RenderImage, ScrollDelta, ScrollWheelEvent, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Subscription, Window, canvas, div, point, prelude::FluentBuilder, px, svg,
};
use gpui_component::input::{Input, InputEvent, InputState};
use inline_core::{
    Align, Board, BoardEdit, BoardNode, End, ImageInput, Ink, MARK_RED, Mark, MarkKind, NewNode,
    NodeKind, TextSize, Thing, Vault, What,
};

use crate::assets;
use crate::components::{Button, ButtonKind, float_panel};
use crate::theme::{self, Palette, TextStyled};
use crate::thumbs::{SMALL_MAX_W, THUMB_MAX_W, ThumbCache};

pub use more::{copied_at, has_copied};
pub use sheet::{Sheet, draw as draw_sheet};

/// How long quitting waits for a save that's on its way.
const MOST_TO_WAIT: std::time::Duration = std::time::Duration::from_secs(4);
/// How the save that was handed over last is doing.
const SAVED: u8 = 0;
const SAVING: u8 = 1;
const FAILED: u8 = 2;
/// How many pictures may decode at once. More would make one frame upload them all.
const LOADING_AT_ONCE: usize = 4;
/// Things by id, with where they are on the board.
type Spots = Vec<(String, i64, i64)>;
/// The most decoded pictures one board holds at once. The ones
/// nearest the middle of the view come first; the rest wait as plain tiles.
const PICTURE_BUDGET: usize = 96 << 20;
/// Pictures this far outside the view (in screen px) stay loaded, so a short pan shows them.
const KEEP_NEAR: f32 = 400.0;
const MIN_ZOOM: f32 = 0.12;
const MAX_ZOOM: f32 = 4.0;
/// How close a picture opened to draw on comes.
const DRAW_ZOOM: f32 = 3.0;

/// The board's own sizes, in board units at 100% (they grow and shrink with the zoom).
use crate::theme::board as unit;

/// Where the board is looking: board point `p` shows at `p * k + (x, y)` within the board,
/// where `k` is the zoom times the UI scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Default for View {
    fn default() -> Self {
        View {
            x: 0.0,
            y: 0.0,
            z: 1.0,
        }
    }
}

/// A box on the board, in board units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    fn of(n: &BoardNode) -> Rect {
        Rect {
            x: n.x as f32,
            y: n.y as f32,
            w: n.w as f32,
            h: n.h as f32,
        }
    }
    fn contains(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 <= self.x + self.w && p.1 >= self.y && p.1 <= self.y + self.h
    }
    fn meets(&self, o: &Rect) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }
    fn centre(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

/// Where an arrow leaves box `a` heading for `b`: straight across when they overlap on one
/// axis, so short links stay level (from the mock's `edgePoint`).
pub fn edge_point(a: Rect, b: Rect, gap: f32) -> (f32, f32) {
    let (cx, cy) = a.centre();
    if a.w <= 1.0 && a.h <= 1.0 {
        return (cx, cy);
    }
    let (tx, ty) = b.centre();
    let oy = a.y.max(b.y) < (a.y + a.h).min(b.y + b.h);
    let ox = a.x.max(b.x) < (a.x + a.w).min(b.x + b.w);
    if oy && !ox {
        let y = (a.y.max(b.y) + (a.y + a.h).min(b.y + b.h)) / 2.0;
        return (if tx > cx { a.x + a.w + gap } else { a.x - gap }, y);
    }
    if ox && !oy {
        let x = (a.x.max(b.x) + (a.x + a.w).min(b.x + b.w)) / 2.0;
        return (x, if ty > cy { a.y + a.h + gap } else { a.y - gap });
    }
    let dx = if tx - cx == 0.0 { 0.01 } else { tx - cx };
    let dy = if ty - cy == 0.0 { 0.01 } else { ty - cy };
    let k = ((a.w / 2.0 + gap) / dx.abs()).min((a.h / 2.0 + gap) / dy.abs());
    (cx + dx * k, cy + dy * k)
}

/// An arrow between two boxes as a cubic curve: start, two controls, end.
pub fn edge_curve(a: Rect, b: Rect) -> [(f32, f32); 4] {
    let p = edge_point(a, b, 10.0);
    let q = edge_point(b, a, 12.0);
    let (dx, dy) = (q.0 - p.0, q.1 - p.1);
    if dx.abs() > dy.abs() {
        [p, (p.0 + dx * 0.45, p.1), (q.0 - dx * 0.45, q.1), q]
    } else {
        [p, (p.0, p.1 + dy * 0.45), (q.0, q.1 - dy * 0.45), q]
    }
}

fn bezier(c: &[(f32, f32); 4], t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    let (a, b, cc, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    (
        a * c[0].0 + b * c[1].0 + cc * c[2].0 + d * c[3].0,
        a * c[0].1 + b * c[1].1 + cc * c[2].1 + d * c[3].1,
    )
}

fn segment_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0.0, 1.0)
    };
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

/// The zoom and place that show `content` whole in a board `w` by `h`, leaving room for the
/// toolbar at the foot. Never zooms in past 115%.
pub fn fit(content: Rect, w: f32, h: f32, unit_px: f32) -> View {
    fit_up_to(1.15, content, w, h, unit_px)
}

fn fit_up_to(most: f32, content: Rect, w: f32, h: f32, unit_px: f32) -> View {
    let (top, foot, side) = (40.0, 92.0, 48.0);
    let fw = (w - side * 2.0).max(40.0);
    let fh = (h - top - foot).max(40.0);
    let z = (fw / (content.w.max(1.0) * unit_px))
        .min(fh / (content.h.max(1.0) * unit_px))
        .clamp(0.15, most);
    let k = z * unit_px;
    View {
        z,
        x: (w - content.w * k) / 2.0 - content.x * k,
        y: top + (fh - content.h * k) / 2.0 - content.y * k,
    }
}

/// Which copy of a picture to decode for this many screen px across.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tier {
    Small,
    Mid,
    Full,
}

pub fn tier_for(device_px: f32) -> Tier {
    if device_px <= SMALL_MAX_W as f32 * 1.1 {
        Tier::Small
    } else if device_px <= THUMB_MAX_W as f32 * 1.1 {
        Tier::Mid
    } else {
        Tier::Full
    }
}

/// What the board asks the window to do.
#[derive(Debug, Clone)]
pub enum BoardEvent {
    /// Show a picture in the viewer.
    Picture {
        path: PathBuf,
        thing: Option<Thing>,
    },
    Note(String),
    /// Open an agent's preview, by its id.
    Preview(String),
    Website(String),
    /// Go to the place the board belongs to (`profile:<name>` or `project:<name>`).
    Place(String),
    /// Open a video in the user's own player.
    Play(PathBuf),
    Say(String),
    /// Copy this thing's short id.
    CopyId(String),
    /// Copy these pictures and videos themselves.
    Copy(Vec<PathBuf>),
    CopyWords(String),
    /// Copy what [`BoardView::take_sheet`] gives, as one picture of so many things.
    CopyDrawn(usize),
    /// Put what's on the clipboard on the board.
    Paste,
    /// Writing on the board ended: the window takes the keys back.
    Refocus,
}

/// What a drag on open ground does. Move is the usual: it moves the board. Select draws a box
/// to select with, and stays picked. The others make one thing and go back to Move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Move,
    Select,
    Text,
    Arrow,
    Box,
    Circle,
    Diamond,
    /// An arrow without a head.
    Line,
    /// Freehand. It stays picked after a stroke, as in Excalidraw.
    Pen,
}

impl Tool {
    /// In Excalidraw's order, with its keys; B and C still pick Box and Circle.
    const ALL: [(Tool, &'static str, &'static str, &'static str); 9] = [
        (Tool::Move, "Move", "M", assets::TOOL_MOVE),
        (Tool::Select, "Select", "V", assets::TOOL_SELECT),
        (Tool::Box, "Box", "R", assets::TOOL_BOX),
        (Tool::Diamond, "Diamond", "D", assets::TOOL_DIAMOND),
        (Tool::Circle, "Circle", "O", assets::TOOL_CIRCLE),
        (Tool::Arrow, "Arrow", "A", assets::TOOL_ARROW),
        (Tool::Line, "Line", "L", assets::TOOL_LINE),
        (Tool::Pen, "Pen", "P", assets::TOOL_PEN),
        (Tool::Text, "Text", "T", assets::TOOL_TEXT),
    ];

    /// It takes hold of what's on the board, and makes nothing.
    fn holds(self) -> bool {
        matches!(self, Tool::Move | Tool::Select)
    }

    /// The key that picks it, as Settings lists it.
    fn for_key(key: &str) -> Option<Tool> {
        Some(match key {
            "m" => Tool::Move,
            "v" => Tool::Select,
            "t" => Tool::Text,
            "a" => Tool::Arrow,
            "r" | "b" => Tool::Box,
            "o" | "c" => Tool::Circle,
            "d" => Tool::Diamond,
            "l" => Tool::Line,
            "p" | "h" => Tool::Pen,
            _ => return None,
        })
    }
}

/// The tools and their keys, for Settings › Hotkeys.
pub fn tool_keys() -> Vec<(&'static str, &'static str)> {
    let mut keys: Vec<_> = Tool::ALL
        .iter()
        .map(|(_, name, key, _)| (*name, *key))
        .collect();
    let after_pen = keys.iter().position(|k| k.0 == "Pen").map_or(0, |i| i + 1);
    keys.insert(after_pen, ("Highlighter", "H"));
    keys
}

/// What the words being written belong to.
#[derive(Debug, Clone, PartialEq)]
enum Writing {
    Node(String),
    Edge(String),
    /// New words at this board point, made when there's something written; in a box this
    /// wide when one was drawn.
    New {
        x: f32,
        y: f32,
        w: Option<f32>,
    },
}

/// Words being written on the board.
struct Pen {
    what: Writing,
    input: Entity<InputState>,
    was: String,
    _sub: Subscription,
}

/// What the small bar under a selection can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Connect,
    Open,
    Browser,
    Frame,
    Words,
    Flip,
    CopyId,
    Unlock,
    Remove,
    CropDone,
    CropNone,
    CropStop,
}

/// What Ctrl+Z on a board takes back: edits to the board, or a mark drawn on a picture.
enum Undo {
    Edits(Vec<BoardEdit>),
    Marks { path: PathBuf, was: Vec<Mark> },
}

/// What a saved change is kept for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Keep {
    /// Something new: Ctrl+Z takes it back, and what was undone before is gone for good.
    Undo,
    /// It was an undo: Ctrl+Shift+Z does it again.
    Redo,
    /// It was a redo: Ctrl+Z takes it back once more.
    Again,
    Nothing,
}

/// Edits waiting to be saved.
struct Job {
    edits: Vec<BoardEdit>,
    /// Where their undo goes.
    record: Keep,
    /// Select what they make.
    select: bool,
}

#[derive(Debug, Clone)]
enum Drag {
    Pan {
        from: Point<Pixels>,
        was: View,
        far: bool,
    },
    Move {
        from: Point<Pixels>,
        was: Spots,
        begun: bool,
    },
    Resize {
        id: String,
        from: Point<Pixels>,
        was: (i64, i64),
        keep_shape: bool,
        /// The words themselves get bigger, with their box.
        words: bool,
        /// Only wider or narrower, from the grip on the side.
        side: bool,
        to: (i64, i64),
    },
    Marquee {
        from: (f32, f32),
        to: (f32, f32),
        /// Selected before, and staying so.
        add: Vec<String>,
    },
    /// A side, a corner or the middle of a crop being pulled, from this board point.
    Crop {
        grip: (i8, i8),
        from: (f32, f32),
        was: Rect,
    },
    /// Something dragged out of To place, from where it was pressed.
    Tray {
        item: String,
        from: Point<Pixels>,
        far: bool,
        /// From the references at the side, not To place.
        shelf: bool,
    },
    /// A pen stroke being drawn, in board units.
    Pen { points: Vec<(f32, f32)> },
    /// A shape, line, arrow or text box being drawn, in board units, from the node it
    /// starts on.
    Draw {
        tool: Tool,
        from: (f32, f32),
        to: (f32, f32),
        start: Option<String>,
        far: bool,
    },
}

/// The copies found for one picture.
#[derive(Debug, Clone, Default)]
struct Copies {
    small: Option<PathBuf>,
    mid: Option<PathBuf>,
}

/// Frame costs while measuring (`INLINE_BOARD_FRAMES`), in ms from render to paint.
#[derive(Default)]
struct Frames {
    costs: Vec<f32>,
}

pub struct BoardView {
    vault: Vault,
    pub slug: String,
    board: Option<Board>,
    things: HashMap<String, Thing>,
    /// What note cards show of their notes, by item id, read with the things.
    excerpts: HashMap<String, String>,
    /// Pictures cut to their node's shape, by the decoded picture and the cut, so a cropped
    /// picture keeps its round corners. Only the ones drawn last frame are kept.
    crops: HashMap<(usize, [u32; 4]), Arc<RenderImage>>,
    /// The place's name, for the tag in the corner.
    place: Option<(String, String)>,
    error: Option<String>,
    view: View,
    placed: bool,
    moved: bool,
    last: Option<Bounds<Pixels>>,
    seen: Rc<Cell<Option<Bounds<Pixels>>>>,
    sel: Vec<String>,
    edge: Option<String>,
    drag: Option<Drag>,
    queue: VecDeque<Job>,
    writing: bool,
    /// Whether that save is still on its way to the file, for a quit that can't wait for the
    /// answer.
    out: Arc<AtomicU8>,
    undo: Vec<Undo>,
    redo: Vec<Undo>,
    /// Marks saved so far, and the newest one written: a save overtaken by a newer one skips
    /// its write, so the newest marks always win.
    marks_saved: u64,
    marks_written: Arc<std::sync::Mutex<u64>>,
    /// The file changed while a drag or a write was under way: read it again after.
    stale: bool,
    /// Arrow-key nudges wait a moment, then save as one edit.
    nudge: Option<(u64, Spots)>,
    nudges: u64,
    admitted: HashSet<PathBuf>,
    copies: HashMap<PathBuf, Copies>,
    copies_asked: HashSet<PathBuf>,
    hover: Option<String>,
    /// Each preview on the board, by id: its name and the sentence under it, shown while
    /// the pointer is on it.
    previews: HashMap<String, (String, String)>,
    /// Where the pointer was last, in window px.
    pointer: Cell<Option<Point<Pixels>>>,
    pal: Palette,
    hidden: bool,
    /// Picked from a list and not touched since, so Delete means the board itself. After a
    /// click on it, a Delete that misses its picture never takes the whole board.
    just_picked: bool,
    frames: Option<Rc<std::cell::RefCell<Frames>>>,
    tool: Tool,
    /// Connect was picked on this node: the next node clicked gets the arrow.
    connect_from: Option<String>,
    pen: Option<Pen>,
    tray_open: bool,
    /// The references at its side.
    shelves: shelf::Shelves,
    /// Everything comes into view once what's being saved is on it.
    fit_next: bool,
    /// Something to go close to once it's here, with the pen ready.
    draw_on: Option<String>,
    /// Where the last pen stroke ended: Shift and a click draw a straight line from there.
    pen_end: Option<(f32, f32)>,
    /// Coming into view with pictures still to load: the items wait, then fade in together,
    /// so a board never shows grey tiles that fill in one by one.
    reveal: Option<Reveal>,
    /// The things on the board have been read since it was last loaded.
    things_found: bool,
    /// How the next shape, line or words start: what was picked last (`Board::next`).
    next: Ink,
    /// Hand-drawn shapes worked out already, by node.
    sketches: RefCell<HashMap<String, ink::Kept>>,
    /// How tall each text's words are, by node, with what that was worked out from.
    heights: RefCell<HashMap<String, (u64, f32)>>,
    /// The pen in your hand is the highlighter.
    highlighter: bool,
    /// What lines up with the things being moved: how much further they go, and the lines.
    guides: ((f32, f32), Vec<arrange::Guide>),
    /// The right-click menu, while it's open.
    menu: Option<more::Menu>,
    /// The picture being cropped.
    cropping: Option<more::Cropping>,
    /// What Ctrl+C is about to draw as one picture.
    sheet: Option<Sheet>,
    /// Screen px to a board unit when it was last drawn.
    k_seen: f32,
    /// The size of new words was picked by hand, so the zoom has no say in it.
    size_picked: bool,
    /// Space is down: a drag moves the board.
    space: bool,
    /// The number beside S, M, L and XL, and whether it's being typed in.
    size_field: Option<(Entity<InputState>, Subscription)>,
    size_typing: bool,
}

/// When a board came into view, whether a frame was drawn before its pictures were ready,
/// and when they were.
#[derive(Clone, Copy)]
struct Reveal {
    shown: Instant,
    waited: bool,
    ready: Option<Instant>,
}

/// How long a board waits for its pictures before showing what it has, and how long they
/// then take to fade in.
const REVEAL_WAIT_MS: u128 = 450;
const REVEAL_FADE_MS: f32 = 140.0;

impl EventEmitter<BoardEvent> for BoardView {}

impl BoardView {
    pub fn new(vault: Vault, slug: String, pal: Palette, cx: &mut Context<Self>) -> Self {
        let measure = std::env::var_os("INLINE_BOARD_FRAMES").is_some();
        let mut b = BoardView {
            vault,
            slug,
            board: None,
            things: HashMap::new(),
            excerpts: HashMap::new(),
            crops: HashMap::new(),
            place: None,
            error: None,
            view: View::default(),
            placed: false,
            moved: false,
            last: None,
            seen: Rc::default(),
            sel: Vec::new(),
            edge: None,
            drag: None,
            queue: VecDeque::new(),
            writing: false,
            out: Arc::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            marks_saved: 0,
            marks_written: Arc::default(),
            stale: false,
            nudge: None,
            nudges: 0,
            admitted: HashSet::new(),
            copies: HashMap::new(),
            copies_asked: HashSet::new(),
            hover: None,
            previews: HashMap::new(),
            pointer: Cell::new(None),
            pal,
            hidden: false,
            just_picked: true,
            frames: measure.then(Rc::default),
            tool: Tool::Move,
            connect_from: None,
            pen: None,
            tray_open: false,
            shelves: Default::default(),
            fit_next: false,
            draw_on: None,
            pen_end: None,
            reveal: Some(Reveal::now()),
            things_found: false,
            next: Ink::default(),
            sketches: RefCell::default(),
            heights: RefCell::default(),
            highlighter: false,
            guides: ((0.0, 0.0), vec![]),
            menu: None,
            cropping: None,
            sheet: None,
            k_seen: 1.0,
            size_picked: false,
            space: false,
            size_field: None,
            size_typing: false,
        };
        b.reload(cx);
        b
    }

    /// What the previews on the board are called and where they stand.
    pub fn set_previews(
        &mut self,
        previews: HashMap<String, (String, String)>,
        cx: &mut Context<Self>,
    ) {
        if self.previews != previews {
            self.previews = previews;
            cx.notify();
        }
    }

    pub fn set_palette(&mut self, pal: Palette, cx: &mut Context<Self>) {
        // A theme changes colours without changing Night or Day.
        if self.pal.colours() != pal.colours() {
            self.pal = pal;
            cx.notify();
        }
    }

    /// Another page is in front. Pictures stay decoded until `let_go`, so coming straight
    /// back shows them at once.
    pub fn hide(&mut self, cx: &mut Context<Self>) {
        if self.hidden {
            return;
        }
        self.hidden = true;
        self.drag = None;
        self.menu = None;
        self.space = false;
        self.end_crop(true, cx);
        self.commit_pen(cx);
        self.report_frames();
    }

    /// Lets every picture go. Text and places stay.
    pub fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hide(cx);
        if self.admitted.is_empty() && self.crops.is_empty() {
            return;
        }
        self.admitted.clear();
        for (_, cut) in self.crops.drain() {
            let _ = window.drop_image(cut);
        }
    }

    /// Where the board is on screen, once it has been drawn.
    pub fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.last.filter(|_| self.placed)
    }

    /// A new board opening where another board was: it fits itself to that space now, so
    /// its first frame is already in place.
    pub fn seed(&mut self, bounds: Bounds<Pixels>, window: &Window, cx: &mut Context<Self>) {
        if self.placed {
            return;
        }
        self.last = Some(bounds);
        self.placed = true;
        self.fit(window, cx);
    }

    pub fn show(&mut self, cx: &mut Context<Self>) {
        self.just_picked = true;
        if self.hidden {
            self.hidden = false;
            // Pictures it let go of load again first; ones it kept show at once.
            if !self.admitted.iter().any(|p| crate::pictures::ready(p)) {
                self.reveal = Some(Reveal::now());
            }
            cx.notify();
        }
    }

    /// Writes the frame costs measured so far to `INLINE_BOARD_FRAMES`, for the test kit.
    fn report_frames(&mut self) {
        let (Some(frames), Some(file)) = (&self.frames, std::env::var_os("INLINE_BOARD_FRAMES"))
        else {
            return;
        };
        let mut costs = std::mem::take(&mut frames.borrow_mut().costs);
        if costs.is_empty() {
            return;
        }
        costs.sort_by(f32::total_cmp);
        let at = |q: f32| costs[((costs.len() - 1) as f32 * q) as usize];
        let line = format!(
            "{} frames, middle {:.2} ms, slowest 1% {:.2} ms, slowest {:.2} ms\n",
            costs.len(),
            at(0.5),
            at(0.99),
            at(1.0)
        );
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)
            .and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
    }

    // ---- reading -------------------------------------------------------------------------

    /// Reads the board file again: after a change from outside, or after saving.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if self.drag.is_some() || self.writing || !self.queue.is_empty() || self.nudge.is_some() {
            self.stale = true;
            return;
        }
        self.stale = false;
        match self.vault.find_board(&self.slug) {
            Ok(b) => {
                self.take(b, cx);
                self.shelves_stale(cx);
            }
            Err(e) => {
                self.board = None;
                self.error = Some(e.to_string());
                cx.notify();
            }
        }
    }

    fn take(&mut self, b: Board, cx: &mut Context<Self>) {
        let ids_changed = self
            .board
            .as_ref()
            .is_none_or(|old| old.item_ids() != b.item_ids());
        if self.place.as_ref().map(|p| &p.0) != b.about.as_ref() {
            self.place = b
                .about
                .as_ref()
                .map(|a| (a.clone(), place_title(&self.vault, a)));
        }
        let ids: HashSet<&str> = b
            .nodes
            .iter()
            .map(|n| n.id.as_str())
            .chain(b.edges.iter().map(|e| e.id.as_str()))
            .collect();
        self.sel.retain(|s| ids.contains(s.as_str()));
        if self
            .edge
            .as_ref()
            .is_some_and(|e| !ids.contains(e.as_str()))
        {
            self.edge = None;
        }
        self.next = b.next.clone();
        self.sketches
            .borrow_mut()
            .retain(|id, _| ids.contains(id.as_str()));
        self.heights
            .borrow_mut()
            .retain(|id, _| ids.contains(id.as_str()));
        if self
            .cropping
            .as_ref()
            .is_some_and(|c| !ids.contains(c.id.as_str()))
        {
            self.cropping = None;
        }
        self.board = Some(b);
        self.error = None;
        if ids_changed {
            self.things_found = false;
            self.find_things(cx);
        }
        cx.notify();
    }

    /// What every item on the board is, found in the background.
    fn find_things(&mut self, cx: &mut Context<Self>) {
        let Some(b) = self.board.clone() else { return };
        let vault = self.vault.clone();
        cx.spawn(async move |this, cx| {
            let (things, excerpts) = cx
                .background_spawn(async move {
                    let things = vault.board_things(&b);
                    let excerpts = things
                        .iter()
                        .filter(|(_, t)| t.note || !t.words.is_empty())
                        .map(|(id, t)| (id.clone(), note_excerpt(t)))
                        .collect();
                    (things, excerpts)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.things = things;
                this.excerpts = excerpts;
                this.things_found = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// Makes the small copies of pictures that don't have them yet, in the background.
    fn ask_for_copies(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| self.copies_asked.insert(p.clone()))
            .collect();
        if paths.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move {
                    let mid = ThumbCache::default();
                    let small = mid.smaller();
                    let m = mid.ensure_all(&paths);
                    let s = small.ensure_all(&paths);
                    paths
                        .into_iter()
                        .map(|p| {
                            let real = |c: Option<&PathBuf>| c.filter(|c| **c != p).cloned();
                            let copies = Copies {
                                small: real(s.get(&p)),
                                mid: real(m.get(&p)),
                            };
                            (p, copies)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.copies.extend(found);
                cx.notify();
            });
        })
        .detach();
    }

    // ---- saving --------------------------------------------------------------------------

    /// Saves edits after the ones already waiting. `record` keeps their undo.
    fn save(&mut self, edits: Vec<BoardEdit>, record: bool, cx: &mut Context<Self>) {
        let keep = if record { Keep::Undo } else { Keep::Nothing };
        self.queue_job(edits, keep, false, cx);
    }

    /// Saves edits that make something, and selects what they made.
    fn save_and_select(&mut self, edits: Vec<BoardEdit>, cx: &mut Context<Self>) {
        self.queue_job(edits, Keep::Undo, true, cx);
    }

    fn queue_job(
        &mut self,
        edits: Vec<BoardEdit>,
        record: Keep,
        select: bool,
        cx: &mut Context<Self>,
    ) {
        if edits.is_empty() {
            return;
        }
        self.queue.push_back(Job {
            edits,
            record,
            select,
        });
        self.pump(cx);
    }

    fn pump(&mut self, cx: &mut Context<Self>) {
        if self.writing {
            return;
        }
        let Some(Job {
            edits,
            record,
            select,
        }) = self.queue.pop_front()
        else {
            if self.stale && self.drag.is_none() {
                self.reload(cx);
            }
            return;
        };
        self.writing = true;
        let vault = self.vault.clone();
        let slug = self.slug.clone();
        let out = self.out.clone();
        out.store(SAVING, Ordering::Release);
        // Handed over right away: `finish` waits for it without letting this thread go on.
        let work = cx.background_spawn(async move {
            let done = vault.edit_board(&slug, edits);
            let how = if done.is_ok() { SAVED } else { FAILED };
            out.store(how, Ordering::Release);
            done
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| {
                this.writing = false;
                this.out.store(SAVED, Ordering::Release);
                this.saved_job(done, record, select, cx);
                this.pump(cx);
            });
        })
        .detach();
    }

    /// Writes what's being written on it, and everything still waiting, before Inline goes.
    /// It's done when this comes back.
    pub fn finish(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        self.flush_nudge(cx);
        self.commit_pen(cx);
        let started = std::time::Instant::now();
        while self.out.load(Ordering::Acquire) == SAVING {
            if started.elapsed() > MOST_TO_WAIT {
                return Err("The board is still being saved.".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        if self.out.load(Ordering::Acquire) == FAILED {
            return Err("The last change on the board couldn't be saved.".into());
        }
        while let Some(job) = self.queue.pop_front() {
            self.stale = true;
            if let Err(e) = self.vault.edit_board(&self.slug, job.edits) {
                self.queue.clear();
                return Err(e.to_string());
            }
        }
        Ok(())
    }

    /// A save came back. What it wrote is shown, unless the file changed from outside while
    /// it was out: then the board is read again, so another writer's edit that landed just
    /// after ours isn't hidden behind the copy our save returned.
    fn saved_job(
        &mut self,
        done: inline_core::Result<inline_core::BoardEdited>,
        record: Keep,
        select: bool,
        cx: &mut Context<Self>,
    ) {
        match done {
            Ok(done) => {
                if !done.undo.is_empty() {
                    let back = Undo::Edits(done.undo);
                    match record {
                        Keep::Undo => {
                            self.undo.push(back);
                            self.redo.clear();
                        }
                        Keep::Redo => self.redo.push(back),
                        Keep::Again => self.undo.push(back),
                        Keep::Nothing => {}
                    }
                }
                for s in done.skipped {
                    cx.emit(BoardEvent::Say(s));
                }
                if done.to_place > 0 {
                    self.tray_open = true;
                }
                let made: Vec<String> = done.ids.into_iter().flatten().chain(done.made).collect();
                if select && !made.is_empty() {
                    let edges: Vec<String> = made
                        .iter()
                        .filter(|id| done.board.edges.iter().any(|e| &e.id == *id))
                        .cloned()
                        .collect();
                    self.sel = made.into_iter().filter(|m| !edges.contains(m)).collect();
                    self.edge = edges.into_iter().next();
                }
                if self.queue.is_empty() && self.drag.is_none() {
                    let changed_meanwhile = self.stale;
                    self.stale = false;
                    self.take(done.board, cx);
                    if changed_meanwhile {
                        self.reload(cx);
                    }
                }
            }
            Err(e) => {
                cx.emit(BoardEvent::Say(e.to_string()));
                self.queue.clear();
                self.stale = true;
            }
        }
    }

    /// Moves nodes here at once, before the file has them.
    fn place_now(&mut self, moves: &[(String, i64, i64, i64, i64)]) {
        let Some(b) = self.board.as_mut() else { return };
        for (id, x, y, w, h) in moves {
            if let Some(n) = b.nodes.iter_mut().find(|n| &n.id == id) {
                (n.x, n.y, n.w, n.h) = (*x, *y, *w, *h);
            }
        }
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        self.flush_nudge(cx);
        match self.undo.pop() {
            Some(step) => self.take_back(step, Keep::Redo, cx),
            None => cx.emit(BoardEvent::Say("Nothing to undo on this board.".into())),
        }
        cx.notify();
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) {
        self.flush_nudge(cx);
        match self.redo.pop() {
            Some(step) => self.take_back(step, Keep::Again, cx),
            None => cx.emit(BoardEvent::Say("Nothing to redo on this board.".into())),
        }
        cx.notify();
    }

    fn take_back(&mut self, step: Undo, keep: Keep, cx: &mut Context<Self>) {
        match step {
            Undo::Edits(edits) => {
                self.optimistic(&edits);
                self.queue_job(edits, keep, false, cx);
            }
            Undo::Marks { path, was } => {
                let now = crate::marks::of(&path)
                    .map(|m| m.marks.clone())
                    .unwrap_or_default();
                let back = Undo::Marks {
                    path: path.clone(),
                    was: now,
                };
                match keep {
                    Keep::Redo => self.redo.push(back),
                    _ => self.undo.push(back),
                }
                self.save_marks(path, was, None, cx);
            }
        }
    }

    /// Shows edits that only move or restyle things before they're saved.
    fn optimistic(&mut self, edits: &[BoardEdit]) {
        if let Some(b) = self.board.as_mut() {
            for e in edits {
                let at = |id: &String| b.nodes.iter().position(|n| n.id == *id);
                match e {
                    BoardEdit::Lock { id, on } => {
                        if let Some(i) = at(id) {
                            b.nodes[i].locked = *on;
                        }
                    }
                    BoardEdit::Crop { id, crop } => {
                        if let Some(i) = at(id) {
                            b.nodes[i].crop =
                                crop.filter(|c| c[2] < 0.999 || c[3] < 0.999 || c[0] > 0.001);
                        }
                    }
                    BoardEdit::Ink { id, ink } => {
                        if let Some(i) = at(id) {
                            b.nodes[i].ink = ink.clone();
                            b.nodes[i].color = ink.color.clone();
                        }
                    }
                    BoardEdit::Order { ids, front } => {
                        // Frames stay under everything that isn't one.
                        let rank = |n: &BoardNode| match (ids.contains(&n.id), front) {
                            (true, true) => 2,
                            (true, false) => 0,
                            _ => 1,
                        };
                        b.nodes
                            .sort_by_key(|n| (n.kind != NodeKind::Frame, rank(n)));
                    }
                    _ => {}
                }
            }
        }
        let Some(b) = &self.board else { return };
        let moves: Vec<(String, i64, i64, i64, i64)> = edits
            .iter()
            .filter_map(|e| match e {
                BoardEdit::Place { id, x, y, w, h } => {
                    let n = b.node(id)?;
                    let v = |o: &Option<f64>, d: i64| o.map_or(d, |v| v.round() as i64);
                    Some((id.clone(), v(x, n.x), v(y, n.y), v(w, n.w), v(h, n.h)))
                }
                _ => None,
            })
            .collect();
        self.place_now(&moves);
    }

    // ---- geometry ------------------------------------------------------------------------

    fn k(&self, window: &Window) -> f32 {
        self.view.z * unit_px(window)
    }

    fn to_board(&self, p: Point<Pixels>, window: &Window) -> (f32, f32) {
        let o = self.last.map_or(Point::default(), |b| b.origin);
        let k = self.k(window);
        (
            (f32::from(p.x - o.x) - self.view.x) / k,
            (f32::from(p.y - o.y) - self.view.y) / k,
        )
    }

    /// A node's box now, counting a drag under way.
    fn rect(&self, n: &BoardNode, window: &Window) -> Rect {
        let mut r = Rect::of(n);
        match &self.drag {
            Some(Drag::Move {
                was, begun: true, ..
            }) => {
                if let Some((_, x, y)) = was.iter().find(|(id, ..)| *id == n.id) {
                    let (dx, dy) = self.drag_delta(window);
                    r.x = *x as f32 + dx;
                    r.y = *y as f32 + dy;
                }
            }
            Some(Drag::Resize { id, to, .. }) if *id == n.id => {
                r.w = to.0 as f32;
                r.h = to.1 as f32;
            }
            _ => {}
        }
        if n.kind == NodeKind::Text {
            let size = self.words_size(n);
            // Pulling the corner keeps the lines as they are, so there's no measuring a
            // width that's half a unit off.
            let high = match &self.drag {
                Some(Drag::Resize {
                    id, words: true, ..
                }) if *id == n.id => r.h,
                _ => self.words_high(n, r.w, size, window),
            };
            r.h = r.h.max(high);
        }
        r
    }

    fn drag_delta(&self, window: &Window) -> (f32, f32) {
        match (&self.drag, self.pointer.get()) {
            (Some(Drag::Move { from, .. }), Some(now)) => {
                let k = self.k(window);
                let (gx, gy) = self.guides.0;
                (
                    f32::from(now.x - from.x) / k + gx,
                    f32::from(now.y - from.y) / k + gy,
                )
            }
            _ => (0.0, 0.0),
        }
    }

    fn content(&self) -> Option<Rect> {
        let (x, y, r, b) = self.board.as_ref()?.bounds()?;
        Some(Rect {
            x: x as f32,
            y: y as f32,
            w: (r - x) as f32,
            h: (b - y) as f32,
        })
    }

    pub fn fit(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(b) = self.last else { return };
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        self.view = match self.content() {
            Some(c) => fit(c, w, h, unit_px(window)),
            None => View {
                x: w / 2.0,
                y: h / 2.0,
                z: 1.0,
            },
        };
        self.moved = false;
        cx.notify();
    }

    /// What matches these words, in reading order: words, names, sites, notes and frames.
    pub fn find(&self, words: &str) -> Vec<String> {
        let Some(b) = self.board.as_ref().filter(|_| !words.is_empty()) else {
            return vec![];
        };
        let words: Vec<String> = words
            .to_lowercase()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let mut found: Vec<&BoardNode> = b
            .nodes
            .iter()
            .filter(|n| {
                let mut all = n.text.clone();
                if let Some(t) = n.item.as_ref().and_then(|i| self.things.get(i)) {
                    all.push_str(&format!("\n{}\n{}", t.title, t.words));
                }
                let id = n.item.as_ref().or(n.preview.as_ref());
                if let Some(e) = id.and_then(|i| self.excerpts.get(i)) {
                    all.push_str(&format!("\n{e}"));
                }
                if let Some((name, under)) = n.preview.as_ref().and_then(|p| self.previews.get(p)) {
                    all.push_str(&format!("\n{name}\n{under}"));
                }
                if let Some(u) = &n.url {
                    all.push_str(&format!("\n{u}"));
                }
                let all = all.to_lowercase();
                words.iter().all(|w| all.contains(w))
            })
            .collect();
        found.sort_by_key(|n| (n.y, n.x));
        found.into_iter().map(|n| n.id.clone()).collect()
    }

    /// Picks something and brings it to the middle, close enough to read.
    pub fn show_node(&mut self, id: &str, window: &Window, cx: &mut Context<Self>) {
        let Some(r) = self.board.as_ref().and_then(|b| b.node(id)).map(Rect::of) else {
            return;
        };
        self.sel = vec![id.to_string()];
        self.edge = None;
        if let Some(b) = self.last {
            let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
            let unit = unit_px(window);
            let most = (w * 0.8 / (r.w.max(1.0) * unit)).min(h * 0.7 / (r.h.max(1.0) * unit));
            let z = self.view.z.max(0.7).min(most).clamp(0.05, 4.0);
            let (cx0, cy0) = r.centre();
            let k = z * unit;
            self.view = View {
                x: w / 2.0 - cx0 * k,
                y: h / 2.0 - cy0 * k,
                z,
            };
            self.moved = true;
        }
        cx.notify();
    }

    /// The board's left edge is about to move by `dx` window px (the list beside it opening
    /// or closing). The view moves now, in the same frame, so nothing jumps.
    pub fn left_moves(&mut self, dx: f32, cx: &mut Context<Self>) {
        let Some(b) = self.last.as_mut().filter(|_| self.placed) else {
            return;
        };
        self.view.x -= dx;
        b.origin.x += px(dx);
        b.size.width -= px(dx);
        cx.notify();
    }

    /// The board's size changed. Opening the side list moves its left edge only, and what
    /// you're looking at must stay where it is.
    fn resized(&mut self, now: Bounds<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let was = self.last.replace(now);
        let Some(was) = was.filter(|_| self.placed) else {
            self.placed = true;
            self.fit(window, cx);
            return;
        };
        let left = f32::from(now.origin.x - was.origin.x);
        let same_right = (f32::from(now.right() - was.right())).abs() < 1.0;
        if left.abs() > 0.5 && same_right {
            self.view.x -= left;
        } else if !self.moved && (now.size != was.size) {
            self.fit(window, cx);
        }
        cx.notify();
    }

    /// Goes close to a thing with the pen in your hand, to draw on it.
    pub fn draw_on(&mut self, id: String, cx: &mut Context<Self>) {
        self.draw_on = Some(id);
        cx.notify();
    }

    /// After putting a lot on at once: all of it in view, once it's there.
    fn fit_when_asked(&mut self, window: &Window, cx: &mut Context<Self>) {
        let there = |b: &Board, id: &String| b.nodes.iter().any(|n| n.id == *id);
        if let Some(id) = &self.draw_on
            && self.placed
            && self.board.as_ref().is_some_and(|b| there(b, id))
        {
            self.sel = self.draw_on.take().into_iter().collect();
            self.fit_picked_up_to(DRAW_ZOOM, window, cx);
            self.sel.clear();
            self.pick_tool(Tool::Pen, cx);
        }
        if self.fit_next && !self.writing && self.queue.is_empty() && self.placed {
            self.fit_next = false;
            self.fit(window, cx);
        }
    }

    /// What's under a board point, topmost first: a node's id. An empty box or circle lets
    /// clicks through its middle, so you can select what's inside it.
    fn hit(&self, p: (f32, f32), window: &Window) -> Option<String> {
        self.hit_with(p, false, window)
    }

    /// For Connect and the Arrow tool, the whole of a box or circle is the target.
    fn hit_target(&self, p: (f32, f32), window: &Window) -> Option<String> {
        self.hit_with(p, true, window)
    }

    fn hit_with(&self, p: (f32, f32), whole: bool, window: &Window) -> Option<String> {
        let b = self.board.as_ref()?;
        let k = self.k(window);
        let band = 12.0 / k;
        for n in b.nodes.iter().rev() {
            let r = self.rect(n, window);
            let hit = match n.kind {
                NodeKind::Frame => {
                    let (nx, ny, size) = self.name_at(n, self.screen(r, window), k);
                    // Its name when that's above it, which is about as long as it looks.
                    let long = n.text.chars().count() as f32 * size * 0.6;
                    let name = self.screen_to_board(nx, ny, k);
                    let above = Rect {
                        x: name.0,
                        y: name.1,
                        w: (long / k).min(r.w),
                        h: r.y - name.1,
                    };
                    let grip = unit::FRAME_GRIP.max(n.ink.size.units() * 1.4 + 24.0);
                    (r.contains(p) && p.1 <= r.y + grip.min(r.h))
                        || (above.h > 0.0 && !n.text.is_empty() && above.contains(p))
                }
                NodeKind::Drawing => {
                    let (bw, bh) = n
                        .points
                        .iter()
                        .fold((0f32, 0f32), |(a, b), p| (a.max(p.0), b.max(p.1)));
                    let sx = if bw > 0.5 { r.w / bw } else { 1.0 };
                    let sy = if bh > 0.5 { r.h / bh } else { 1.0 };
                    let near = band.max(ink::pen_size(&n.ink) / 2.0);
                    let at = |q: &(f32, f32)| (r.x + q.0 * sx, r.y + q.1 * sy);
                    match n.points.as_slice() {
                        [one] => {
                            let q = at(one);
                            (p.0 - q.0).hypot(p.1 - q.1) < near
                        }
                        pts => pts
                            .windows(2)
                            .any(|w| segment_distance(p, at(&w[0]), at(&w[1])) < near),
                    }
                }
                NodeKind::Box | NodeKind::Circle | NodeKind::Diamond => {
                    let outer = Rect {
                        x: r.x - band,
                        y: r.y - band,
                        w: r.w + band * 2.0,
                        h: r.h + band * 2.0,
                    };
                    let inner = Rect {
                        x: r.x + band,
                        y: r.y + band,
                        w: (r.w - band * 2.0).max(0.0),
                        h: (r.h - band * 2.0).max(0.0),
                    };
                    outer.contains(p) && (whole || !inner.contains(p) || !n.text.trim().is_empty())
                }
                NodeKind::Arrow => {
                    let Some((a, z)) = self.arrow_ends(n, window) else {
                        continue;
                    };
                    segment_distance(p, a, z) * k < 9.0
                }
                _ => r.contains(p),
            };
            if hit {
                return Some(n.id.clone());
            }
        }
        None
    }

    fn hit_edge(&self, p: (f32, f32), window: &Window) -> Option<String> {
        let b = self.board.as_ref()?;
        let k = self.k(window);
        b.edges.iter().rev().find_map(|e| {
            let c = self.curve(&e.from, &e.to, window)?;
            let pts: Vec<(f32, f32)> = (0..=24).map(|i| bezier(&c, i as f32 / 24.0)).collect();
            pts.windows(2)
                .any(|s| segment_distance(p, s[0], s[1]) * k < 9.0)
                .then(|| e.id.clone())
        })
    }

    fn curve(&self, from: &str, to: &str, window: &Window) -> Option<[(f32, f32); 4]> {
        let b = self.board.as_ref()?;
        let a = self.rect(b.node(from)?, window);
        let z = self.rect(b.node(to)?, window);
        Some(edge_curve(a, z))
    }

    fn arrow_ends(&self, n: &BoardNode, window: &Window) -> Option<((f32, f32), (f32, f32))> {
        let b = self.board.as_ref()?;
        let (a, z) = n.ends.as_ref()?;
        let point = |e: &End| match e {
            End::Point(x, y) => Some((*x as f32, *y as f32)),
            End::Node(id) => b.node(id).map(|o| self.rect(o, window).centre()),
        };
        let (mut pa, mut pz) = (point(a)?, point(z)?);
        // An end on a node starts at its edge, not its middle.
        if let End::Node(id) = a
            && let Some(o) = b.node(id)
        {
            let r = self.rect(o, window);
            pa = edge_point(
                r,
                Rect {
                    x: pz.0,
                    y: pz.1,
                    w: 0.0,
                    h: 0.0,
                },
                10.0,
            );
        }
        if let End::Node(id) = z
            && let Some(o) = b.node(id)
        {
            let r = self.rect(o, window);
            pz = edge_point(
                r,
                Rect {
                    x: pa.0,
                    y: pa.1,
                    w: 0.0,
                    h: 0.0,
                },
                12.0,
            );
        }
        Some((pa, pz))
    }

    fn screen_to_board(&self, x: f32, y: f32, k: f32) -> (f32, f32) {
        ((x - self.view.x) / k, (y - self.view.y) / k)
    }

    /// The resize grip of the one thing selected, if the point is on it, and whether it's
    /// the one on a text's side.
    fn on_grip(&self, at: Point<Pixels>, window: &Window) -> Option<(String, bool)> {
        let [id] = self.sel.as_slice() else {
            return None;
        };
        let b = self.board.as_ref()?;
        let n = b.node(id)?;
        if n.kind == NodeKind::Arrow || n.locked {
            return None;
        }
        let r = self.screen(self.rect(n, window), window);
        let o = self.last?.origin;
        let (gx, gy) = (r.x + r.w + 2.5, r.y + r.h + 2.5);
        let (px_, py_) = (f32::from(at.x - o.x), f32::from(at.y - o.y));
        if (px_ - gx).abs() <= 10.0 && (py_ - gy).abs() <= 10.0 {
            return Some((id.clone(), false));
        }
        let side = n.kind == NodeKind::Text
            && (px_ - gx).abs() <= 8.0
            && (py_ - (r.y + r.h / 2.0)).abs() <= 14.0;
        side.then(|| (id.clone(), true))
    }

    /// A board box in screen px within the board.
    fn screen(&self, r: Rect, window: &Window) -> Rect {
        let k = self.k(window);
        Rect {
            x: r.x * k + self.view.x,
            y: r.y * k + self.view.y,
            w: r.w * k,
            h: r.h * k,
        }
    }

    /// The board box you can see, in board units, grown by `margin` screen px.
    fn seen_area(&self, window: &Window, margin: f32) -> Rect {
        let k = self.k(window);
        let (w, h) = self.last.map_or((0.0, 0.0), |b| {
            (f32::from(b.size.width), f32::from(b.size.height))
        });
        Rect {
            x: (-self.view.x - margin) / k,
            y: (-self.view.y - margin) / k,
            w: (w + margin * 2.0) / k,
            h: (h + margin * 2.0) / k,
        }
    }

    // ---- the mouse -----------------------------------------------------------------------

    fn mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.just_picked = false;
        self.flush_nudge(cx);
        self.pointer.set(Some(ev.position));
        let p = self.to_board(ev.position, window);
        self.menu = None;
        if self.size_typing {
            self.end_size(true, window, cx);
        }
        if ev.button == MouseButton::Middle || self.space {
            self.drag = Some(Drag::Pan {
                from: ev.position,
                was: self.view,
                far: true,
            });
            return;
        }
        if let Some(c) = &self.cropping {
            match self.crop_grip(p, window) {
                Some(_) if ev.click_count >= 2 => self.end_crop(true, cx),
                Some(grip) => {
                    self.drag = Some(Drag::Crop {
                        grip,
                        from: p,
                        was: c.part,
                    });
                }
                None => self.end_crop(true, cx),
            }
            cx.notify();
            return;
        }
        if let Some((id, side)) = self.on_grip(ev.position, window)
            && let Some(n) = self.board.as_ref().and_then(|b| b.node(&id))
        {
            let r = self.rect(n, window);
            let was = (n.w, r.h.round() as i64);
            self.drag = Some(Drag::Resize {
                id: id.clone(),
                from: ev.position,
                was,
                keep_shape: n.kind.is_media(),
                words: n.kind == NodeKind::Text && !side,
                side,
                to: was,
            });
            return;
        }
        self.commit_pen(cx);
        if !self.tool.holds() {
            let hit = if self.tool == Tool::Arrow {
                self.hit_target(p, window)
            } else {
                self.hit(p, window)
            };
            if self.tool == Tool::Pen
                && ev.modifiers.shift
                && let Some(from) = self.pen_end
            {
                self.pen_end = Some(p);
                let ink = self.next_for(Tool::Pen);
                self.save(
                    vec![BoardEdit::Add(
                        NewNode::new(What::Drawing(vec![from, p])).ink(ink),
                    )],
                    true,
                    cx,
                );
                cx.notify();
                return;
            }
            self.tool_down(p, hit, window, cx);
            return;
        }
        let hit = self.hit(p, window);
        if ev.click_count >= 2 {
            self.double_click(p, hit, window, cx);
            return;
        }
        if let Some(id) = hit {
            self.edge = None;
            if ev.modifiers.shift {
                if let Some(i) = self.sel.iter().position(|s| *s == id) {
                    self.sel.remove(i);
                } else {
                    self.sel.push(id.clone());
                }
            } else if !self.sel.contains(&id) {
                self.sel = vec![id.clone()];
            }
            let was = self.carried();
            self.drag = Some(Drag::Move {
                from: ev.position,
                was,
                begun: false,
            });
            cx.notify();
            return;
        }
        if let Some(e) = self.hit_edge(p, window) {
            self.sel.clear();
            self.edge = Some(e);
            cx.notify();
            return;
        }
        if self.tool == Tool::Move && !ev.modifiers.shift {
            // What's selected stays while the board moves; a click that goes nowhere lets go.
            self.drag = Some(Drag::Pan {
                from: ev.position,
                was: self.view,
                far: false,
            });
            cx.notify();
            return;
        }
        // A box to select with, kept from adding to what's selected unless Shift is down.
        let add = if ev.modifiers.shift {
            self.sel.clone()
        } else {
            vec![]
        };
        self.sel = add.clone();
        self.edge = None;
        self.drag = Some(Drag::Marquee {
            from: p,
            to: p,
            add,
        });
        cx.notify();
    }

    /// A press with a tool other than Select.
    fn tool_down(
        &mut self,
        p: (f32, f32),
        hit: Option<String>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.tool {
            Tool::Pen => {
                self.drag = Some(Drag::Pen { points: vec![p] });
            }
            Tool::Arrow if self.connect_from.is_some() => {
                let from = self.connect_from.take().unwrap_or_default();
                self.tool = Tool::Move;
                match hit.filter(|h| *h != from) {
                    Some(to) => {
                        let ink = self.next_for(Tool::Arrow);
                        self.save_and_select(
                            vec![BoardEdit::Connect {
                                from: End::Node(from),
                                to: End::Node(to),
                                label: None,
                                ink: Some(ink),
                            }],
                            cx,
                        )
                    }
                    None => {
                        self.sel = vec![from];
                        cx.emit(BoardEvent::Say("Nothing there to connect to.".into()));
                    }
                }
            }
            tool => {
                self.drag = Some(Drag::Draw {
                    tool,
                    from: p,
                    to: p,
                    start: hit.filter(|_| tool == Tool::Arrow),
                    far: false,
                });
            }
        }
        cx.notify();
    }

    /// A double-click: open a picture, note or website; write on words, shapes, frames and
    /// arrows; write something new on open ground.
    fn double_click(
        &mut self,
        p: (f32, f32),
        hit: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let node = hit
            .as_ref()
            .and_then(|id| self.board.as_ref().and_then(|b| b.node(id)))
            .cloned();
        match node {
            Some(n) if n.kind.takes_words() && n.locked => {
                self.sel = vec![n.id];
                self.free_or_say(cx);
            }
            Some(n) if n.kind.takes_words() => {
                self.sel = vec![n.id.clone()];
                self.start_writing(Writing::Node(n.id), n.text, window, cx);
            }
            Some(n) => self.open(&n.id, cx),
            None => match self.hit_edge(p, window) {
                Some(e) => {
                    let label = self
                        .board
                        .as_ref()
                        .and_then(|b| b.edges.iter().find(|x| x.id == e))
                        .map(|x| x.label.clone())
                        .unwrap_or_default();
                    self.edge = Some(e.clone());
                    self.start_writing(Writing::Edge(e), label, window, cx);
                }
                None => self.start_writing(
                    Writing::New {
                        x: p.0,
                        y: p.1 - self.next_for(Tool::Text).size.units() * 0.6,
                        w: None,
                    },
                    String::new(),
                    window,
                    cx,
                ),
            },
        }
    }

    // ---- writing -------------------------------------------------------------------------

    /// Starts writing words in place: Enter ends a name or an arrow's words, Escape or a click
    /// elsewhere ends any.
    fn start_writing(
        &mut self,
        what: Writing,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_pen(cx);
        let lines = match &what {
            Writing::Edge(_) => false,
            Writing::New { .. } => true,
            Writing::Node(id) => self
                .board
                .as_ref()
                .and_then(|b| b.node(id))
                .is_some_and(|n| !matches!(n.kind, NodeKind::Frame | NodeKind::Arrow)),
        };
        let start = text.clone();
        let input = cx.new(|cx| {
            let state = InputState::new(window, cx).multi_line(lines);
            let state = if lines { state.auto_grow(1, 40) } else { state };
            state.default_value(start)
        });
        let sub = cx.subscribe_in(
            &input,
            window,
            move |this, _, ev: &InputEvent, _, cx| match ev {
                InputEvent::Blur => this.commit_pen(cx),
                InputEvent::PressEnter { secondary } if !lines || *secondary => this.commit_pen(cx),
                _ => {}
            },
        );
        input.update(cx, |i, cx| i.focus(window, cx));
        // The window takes focus on a click unless told the click was handled, and that
        // would end the writing as soon as it began.
        window.prevent_default();
        self.pen = Some(Pen {
            what,
            input,
            was: text,
            _sub: sub,
        });
        cx.notify();
    }

    /// Saves what was written, if anything changed.
    fn commit_pen(&mut self, cx: &mut Context<Self>) {
        let Some(pen) = self.pen.take() else {
            return;
        };
        let text = pen.input.read(cx).value().trim_end().to_string();
        match pen.what {
            Writing::New { x, y, w } => {
                if !text.trim().is_empty() {
                    let ink = self.next_for(Tool::Text);
                    // A box drawn keeps its width; else the words set it, up to a limit.
                    let size = ink.size.units();
                    let most = 420.0f32.max(size * 21.0);
                    let w = w.unwrap_or_else(|| {
                        ink::text_width(&text, &ink, cx).clamp(size * 2.0, most) + size * 0.4
                    });
                    // A guess at a line's width can wrap one that fits, which leaves the box
                    // taller than its words.
                    let h = if ink::text_width(&text, &ink, cx) <= w {
                        ink::lines_height(text.split('\n').count(), &ink)
                    } else {
                        ink::text_height(&text, w, &ink)
                    };
                    let edit = BoardEdit::Add(
                        NewNode::new(What::Text(text))
                            .at(x.round() as f64, y.round() as f64)
                            .size(w.round() as f64, h.round().max(8.0) as f64)
                            .ink(ink),
                    );
                    self.save_and_select(vec![edit], cx);
                }
            }
            Writing::Node(id) | Writing::Edge(id) if text != pen.was => {
                if let Some(b) = self.board.as_mut() {
                    if let Some(n) = b.nodes.iter_mut().find(|n| n.id == id) {
                        n.text = text.clone();
                    }
                    if let Some(e) = b.edges.iter_mut().find(|e| e.id == id) {
                        e.label = text.clone();
                    }
                }
                self.save(vec![BoardEdit::Words { id, text }], true, cx);
            }
            _ => {}
        }
        cx.emit(BoardEvent::Refocus);
        cx.notify();
    }

    /// Words are being written: keys and pastes are theirs.
    pub fn is_writing(&self) -> bool {
        self.pen.is_some() || self.size_typing
    }

    /// What Ctrl+C is to draw as one picture.
    pub fn take_sheet(&mut self) -> Option<Sheet> {
        self.sheet.take()
    }

    /// The board's name.
    fn writing_on(&self, id: &str) -> bool {
        self.pen.as_ref().is_some_and(|p| match &p.what {
            Writing::Node(n) | Writing::Edge(n) => n == id,
            Writing::New { .. } => false,
        })
    }

    /// The selected nodes and everything a selected frame holds, with where they are now.
    fn carried(&self) -> Spots {
        let Some(b) = &self.board else { return vec![] };
        let mut go: Vec<&BoardNode> = b
            .nodes
            .iter()
            .filter(|n| self.sel.contains(&n.id) && !n.locked)
            .collect();
        for f in go.clone() {
            if f.kind == NodeKind::Frame {
                for n in &b.nodes {
                    if f.holds(n) && !n.locked && !go.iter().any(|g| g.id == n.id) {
                        go.push(n);
                    }
                }
            }
        }
        go.into_iter().map(|n| (n.id.clone(), n.x, n.y)).collect()
    }

    fn mouse_move(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer.set(Some(at));
        let k = self.k(window);
        let p = self.to_board(at, window);
        if self.space && !crate::platform::space_held() {
            self.space = false;
            cx.notify();
        }
        match &mut self.drag {
            Some(Drag::Pan { from, was, far }) => {
                let (dx, dy) = (f32::from(at.x - from.x), f32::from(at.y - from.y));
                *far = *far || dx.hypot(dy) > 3.0;
                self.view = View {
                    x: was.x + dx,
                    y: was.y + dy,
                    z: was.z,
                };
                self.moved = true;
            }
            Some(Drag::Move { from, begun, .. }) => {
                if !*begun && f32::from(at.x - from.x).hypot(f32::from(at.y - from.y)) < 4.0 {
                    return;
                }
                *begun = true;
                // Out of the window with it: it stays on the board, and goes to whatever
                // it's let go over.
                let v = window.viewport_size();
                let zero = px(0.0);
                let out = at.x < zero || at.y < zero || at.x > v.width || at.y > v.height;
                if out && self.drag_out(window, cx) {
                    self.drag = None;
                    self.guides = ((0.0, 0.0), vec![]);
                } else {
                    self.find_guides(window);
                }
            }
            Some(Drag::Crop { grip, from, was }) => {
                let by = (p.0 - from.0, p.1 - from.1);
                if let Some(c) = &mut self.cropping {
                    c.part = more::pulled(*was, c.whole, *grip, by);
                }
            }
            Some(Drag::Resize {
                from,
                was,
                words: true,
                to,
                ..
            }) => {
                // As far as the pointer goes along the corner's own line.
                let (w, h) = (was.0 as f32, was.1 as f32);
                let (dx, dy) = (f32::from(at.x - from.x) / k, f32::from(at.y - from.y) / k);
                let by = (1.0 + (dx * w + dy * h) / (w * w + h * h).max(1.0)).max(0.05);
                *to = (
                    (w * by).round().max(8.0) as i64,
                    (h * by).round().max(4.0) as i64,
                );
            }
            Some(Drag::Resize {
                from,
                was,
                side: true,
                to,
                ..
            }) => {
                let w = (was.0 as f32 + f32::from(at.x - from.x) / k).max(20.0);
                // As tall as its words need at that width: `rect` measures them.
                *to = (w.round() as i64, 4);
            }
            Some(Drag::Resize {
                from,
                was,
                keep_shape,
                to,
                ..
            }) => {
                let w = (was.0 as f32 + f32::from(at.x - from.x) / k).max(40.0);
                let h = if *keep_shape {
                    w * was.1 as f32 / was.0.max(1) as f32
                } else {
                    (was.1 as f32 + f32::from(at.y - from.y) / k).max(30.0)
                };
                *to = (w.round() as i64, h.round() as i64);
            }
            Some(Drag::Marquee { to, .. }) => *to = p,
            Some(Drag::Tray { from, far, .. }) => {
                let (dx, dy) = (f32::from(at.x - from.x), f32::from(at.y - from.y));
                *far = *far || dx.hypot(dy) > 4.0;
            }
            Some(Drag::Draw { from, to, far, .. }) => {
                *to = p;
                *far = *far || (p.0 - from.0).hypot(p.1 - from.1) * k > 6.0;
            }
            Some(Drag::Pen { points }) => {
                let last = points.last().copied().unwrap_or(p);
                if (p.0 - last.0).hypot(p.1 - last.1) * k < 1.5 {
                    return;
                }
                points.push(p);
            }
            None => {
                let over = self.hit(p, window);
                if over != self.hover {
                    self.hover = over;
                } else {
                    return;
                }
            }
        }
        cx.notify();
    }

    fn mouse_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let moved_by = self.drag_delta(window);
        let resized = match &self.drag {
            Some(Drag::Resize { id, .. }) => self
                .board
                .as_ref()
                .and_then(|b| b.node(id))
                .map(|n| (n.clone(), self.words_size(n), self.rect(n, window))),
            _ => None,
        };
        let Some(drag) = self.drag.take() else { return };
        self.guides = ((0.0, 0.0), vec![]);
        match drag {
            Drag::Crop { .. } => {}
            Drag::Pan { far, .. } => {
                if !far {
                    self.sel.clear();
                    self.edge = None;
                }
            }
            Drag::Move { was, begun, .. } => {
                if begun && was.is_empty() {
                    self.free_or_say(cx);
                } else if begun {
                    let (dx, dy) = moved_by;
                    let mut moves = Vec::new();
                    let mut edits = Vec::new();
                    for (id, x, y) in was {
                        let (nx, ny) = (
                            (x as f32 + dx).round() as i64,
                            (y as f32 + dy).round() as i64,
                        );
                        if let Some(n) = self.board.as_ref().and_then(|b| b.node(&id)) {
                            moves.push((id.clone(), nx, ny, n.w, n.h));
                        }
                        edits.push(BoardEdit::Place {
                            id,
                            x: Some(nx as f64),
                            y: Some(ny as f64),
                            w: None,
                            h: None,
                        });
                    }
                    self.place_now(&moves);
                    self.save(edits, true, cx);
                }
            }
            Drag::Resize {
                id,
                words: true,
                to,
                was,
                ..
            } => {
                if to != was
                    && let Some((n, size, r)) = resized
                {
                    let size = TextSize::of(size);
                    // The size is a whole number of units; the box goes with that.
                    let by = size.units() / n.ink.size.units();
                    let edits = vec![
                        BoardEdit::Ink {
                            id: id.clone(),
                            ink: Ink {
                                size,
                                ..n.ink.clone()
                            },
                        },
                        BoardEdit::Place {
                            id,
                            x: None,
                            y: None,
                            w: Some((was.0 as f32 * by).ceil() as f64),
                            h: Some(r.h.min(was.1 as f32 * by).round() as f64),
                        },
                    ];
                    self.optimistic(&edits);
                    self.save(edits, true, cx);
                }
            }
            Drag::Resize {
                id,
                side: true,
                to,
                was,
                ..
            } => {
                if to.0 != was.0
                    && let Some((_, _, r)) = resized
                {
                    let edits = vec![BoardEdit::Place {
                        id,
                        x: None,
                        y: None,
                        w: Some(to.0 as f64),
                        h: Some(r.h.round() as f64),
                    }];
                    self.optimistic(&edits);
                    self.save(edits, true, cx);
                }
            }
            Drag::Resize { id, to, was, .. } => {
                if to != was {
                    if let Some(n) = self.board.as_ref().and_then(|b| b.node(&id)) {
                        let m = [(id.clone(), n.x, n.y, to.0, to.1)];
                        self.place_now(&m);
                    }
                    self.save(
                        vec![BoardEdit::Place {
                            id,
                            x: None,
                            y: None,
                            w: Some(to.0 as f64),
                            h: Some(to.1 as f64),
                        }],
                        true,
                        cx,
                    );
                }
            }
            Drag::Tray {
                item, far, shelf, ..
            } => {
                // A click finds a free spot; a drag goes where it's let go, unless that's
                // back over To place.
                let at = self.pointer.get().filter(|_| far);
                if at.is_none_or(|p| !self.over_tray(p, window)) {
                    self.place_from_tray(item, shelf, at, window, cx);
                }
            }
            Drag::Marquee { from, to, add } => {
                let r = Rect {
                    x: from.0.min(to.0),
                    y: from.1.min(to.1),
                    w: (from.0 - to.0).abs(),
                    h: (from.1 - to.1).abs(),
                };
                // A click that went nowhere selects nothing, or leaves it as it was with Shift.
                let k = self.k(window);
                if r.w.hypot(r.h) * k > 3.0
                    && let Some(b) = &self.board
                {
                    self.sel = b
                        .nodes
                        .iter()
                        .filter(|n| {
                            let o = self.rect(n, window);
                            // A frame only when the box goes all round it.
                            let whole =
                                r.contains((o.x, o.y)) && r.contains((o.x + o.w, o.y + o.h));
                            let hit = whole || (n.kind != NodeKind::Frame && o.meets(&r));
                            hit || add.contains(&n.id)
                        })
                        .map(|n| n.id.clone())
                        .collect();
                }
                self.edge = None;
            }
            Drag::Draw {
                tool,
                from,
                to,
                start,
                far,
            } => {
                self.tool = Tool::Move;
                self.drawn(tool, from, to, start, far, window, cx);
            }
            Drag::Pen { points } => {
                self.pen_end = points.last().copied();
                // The pen stays picked, for the next stroke.
                let ink = self.next_for(Tool::Pen);
                self.save(
                    vec![BoardEdit::Add(NewNode::new(What::Drawing(points)).ink(ink))],
                    true,
                    cx,
                );
            }
        }
        if self.stale && !self.writing && self.queue.is_empty() {
            self.reload(cx);
        }
        cx.notify();
    }

    /// A box, circle or arrow drawn: make it.
    #[allow(clippy::too_many_arguments)]
    fn drawn(
        &mut self,
        tool: Tool,
        from: (f32, f32),
        to: (f32, f32),
        start: Option<String>,
        far: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let round = |v: f32| v.round() as f64;
        // Drawn on a picture, from inside it to inside it: it marks the picture.
        if far
            && matches!(tool, Tool::Box | Tool::Circle | Tool::Arrow)
            && let Some((id, path)) = self.picture_at(from, window)
            && self.picture_at(to, window).is_some_and(|(o, _)| o == id)
        {
            self.mark_picture(&id, path, tool, from, to, cx);
            return;
        }
        let ink = self.next_for(tool);
        match tool {
            Tool::Box | Tool::Circle | Tool::Diamond if far => {
                let (w, h) = ((to.0 - from.0).abs(), (to.1 - from.1).abs());
                let what = match tool {
                    Tool::Box => What::Box(String::new()),
                    Tool::Circle => What::Circle(String::new()),
                    _ => What::Diamond(String::new()),
                };
                let n = NewNode::new(what)
                    .at(round(from.0.min(to.0)), round(from.1.min(to.1)))
                    .size(round(w.max(24.0)), round(h.max(24.0)))
                    .ink(ink);
                self.save_and_select(vec![BoardEdit::Add(n)], cx);
            }
            Tool::Text => {
                // A click writes where it is; a drag writes in a box that wide.
                let w = far.then(|| (to.0 - from.0).abs().max(40.0));
                let x = if far { from.0.min(to.0) } else { from.0 };
                let y = if far {
                    from.1.min(to.1)
                } else {
                    from.1 - ink.size.units() * 0.6
                };
                self.start_writing(Writing::New { x, y, w }, String::new(), window, cx);
            }
            Tool::Line if far => {
                let point = |p: (f32, f32)| End::Point(p.0.round() as i64, p.1.round() as i64);
                self.save_and_select(
                    vec![BoardEdit::Connect {
                        from: point(from),
                        to: point(to),
                        label: None,
                        ink: Some(ink),
                    }],
                    cx,
                );
            }
            Tool::Arrow => {
                let end = self
                    .hit_target(to, window)
                    .filter(|e| Some(e) != start.as_ref());
                if !far && end.is_none() {
                    return;
                }
                let point = |p: (f32, f32)| End::Point(p.0.round() as i64, p.1.round() as i64);
                let from = start.map_or(point(from), End::Node);
                let to = end.map_or(point(to), End::Node);
                self.save_and_select(
                    vec![BoardEdit::Connect {
                        from,
                        to,
                        label: None,
                        ink: Some(ink),
                    }],
                    cx,
                );
            }
            _ => {}
        }
    }

    /// The picture on top at a board point, with its original, when it's one Inline can mark.
    fn picture_at(&self, p: (f32, f32), window: &Window) -> Option<(String, PathBuf)> {
        let id = self.hit(p, window)?;
        let n = self.board.as_ref()?.node(&id)?;
        if n.kind != NodeKind::Picture {
            return None;
        }
        let path = self
            .things
            .get(&n.item.as_ref()?.to_ascii_uppercase())?
            .path
            .clone()?;
        crate::marks::rel_of(&path)?;
        Some((id, path))
    }

    /// Adds a mark to a picture, from two board points over its node.
    fn mark_picture(
        &mut self,
        id: &str,
        path: PathBuf,
        tool: Tool,
        from: (f32, f32),
        to: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        let Some(n) = self.board.as_ref().and_then(|b| b.node(id)) else {
            return;
        };
        let Ok((iw, ih)) = inline_core::image_size(&path) else {
            cx.emit(BoardEvent::Say(
                "Inline can't read that picture's size.".into(),
            ));
            return;
        };
        let node = Rect::of(n);
        let crop = n.crop;
        let s = cover_scale(node, (iw, ih), crop);
        let (a, b) = (
            on_picture(node, (iw, ih), crop, from),
            on_picture(node, (iw, ih), crop, to),
        );
        let mark = Mark {
            kind: match tool {
                Tool::Box => MarkKind::Box,
                Tool::Circle => MarkKind::Circle,
                _ => MarkKind::Arrow,
            },
            x1: a.0,
            y1: a.1,
            x2: b.0,
            y2: b.1,
            colour: MARK_RED.into(),
            // As thick as a board's own lines at any size the picture is shown.
            width: (unit::MARK_LINE / s).clamp(0.5, 400.0),
            text: None,
        };
        let was = crate::marks::of(&path)
            .map(|m| m.marks.clone())
            .unwrap_or_default();
        let mut now = was.clone();
        now.push(mark);
        self.save_marks(path, now, Some(was), cx);
    }

    /// Shows a picture's marks at once and saves them behind. `was`, when there is one, is
    /// what Ctrl+Z puts back.
    fn save_marks(
        &mut self,
        path: PathBuf,
        marks: Vec<Mark>,
        was: Option<Vec<Mark>>,
        cx: &mut Context<Self>,
    ) {
        let Some(rel) = crate::marks::rel_of(&path) else {
            return;
        };
        let before = crate::marks::of(&path)
            .map(|m| m.marks.clone())
            .unwrap_or_default();
        crate::marks::put(&path, marks.clone());
        if let Some(was) = was {
            self.undo.push(Undo::Marks {
                path: path.clone(),
                was,
            });
            self.redo.clear();
        }
        let vault = self.vault.clone();
        self.marks_saved += 1;
        let n = self.marks_saved;
        let written = self.marks_written.clone();
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_spawn(async move {
                    let mut last = written.lock().unwrap_or_else(|e| e.into_inner());
                    if *last > n {
                        return Ok(None);
                    }
                    *last = n;
                    vault.set_picture_marks(&rel, &marks)
                })
                .await;
            if let Err(e) = done {
                let _ = this.update(cx, |_, cx| {
                    crate::marks::put(&path, before);
                    cx.emit(BoardEvent::Say(e.to_string()));
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn wheel(&mut self, ev: &ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) {
        let dy = match ev.delta {
            ScrollDelta::Lines(l) => l.y * 0.047,
            ScrollDelta::Pixels(p) => f32::from(p.y) * 0.0014,
        };
        if dy == 0.0 {
            return;
        }
        let z = (self.view.z * dy.exp()).clamp(MIN_ZOOM, MAX_ZOOM);
        let p = self.to_board(ev.position, window);
        let o = self.last.map_or(Point::default(), |b| b.origin);
        let k = z * unit_px(window);
        self.view = View {
            z,
            x: f32::from(ev.position.x - o.x) - p.0 * k,
            y: f32::from(ev.position.y - o.y) - p.1 * k,
        };
        self.moved = true;
        self.menu = None;
        cx.stop_propagation();
        cx.notify();
    }

    fn open(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(n) = self.board.as_ref().and_then(|b| b.node(id)).cloned() else {
            return;
        };
        if let Some(p) = &n.preview {
            cx.emit(BoardEvent::Preview(p.clone()));
            return;
        }
        let thing = n
            .item
            .as_ref()
            .and_then(|i| self.things.get(&i.to_ascii_uppercase()))
            .cloned();
        match n.kind {
            NodeKind::Note => {
                if let Some(t) = thing {
                    cx.emit(BoardEvent::Note(t.id));
                }
            }
            NodeKind::Website => {
                if let Some(url) = thing.as_ref().and_then(|t| t.url.clone()).or(n.url) {
                    cx.emit(BoardEvent::Website(url));
                }
            }
            NodeKind::Video => {
                if let Some(path) = self.media_path(&n) {
                    cx.emit(BoardEvent::Play(path));
                }
            }
            k if k.is_media() => {
                if let Some(path) = self.media_path(&n) {
                    cx.emit(BoardEvent::Picture { path, thing });
                }
            }
            _ => {}
        }
    }

    // ---- keys ----------------------------------------------------------------------------

    /// A key while the board is in front. Says whether it took it.
    pub fn key(&mut self, ks: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let key = ks.key.as_str();
        let m = ks.modifiers;
        if self.pen.is_some() {
            // Keys are the words' while writing; Escape ends it.
            if key == "escape" {
                self.commit_pen(cx);
                return true;
            }
            return false;
        }
        if self.size_typing {
            // As above, for the number in the panel.
            if key == "escape" {
                self.end_size(false, window, cx);
                return true;
            }
            return false;
        }
        if self.menu.take().is_some() {
            cx.notify();
            if key == "escape" {
                return true;
            }
        }
        if self.cropping.is_some() {
            match key {
                "enter" => self.end_crop(true, cx),
                "escape" => self.end_crop(false, cx),
                "z" if m.control => self.end_crop(false, cx),
                _ => return !m.control && !m.alt,
            }
            return true;
        }
        if m.control && !m.alt && key == "z" && !m.shift {
            self.undo(cx);
            return true;
        }
        if m.control && !m.alt && ((key == "z" && m.shift) || (key == "y" && !m.shift)) {
            self.redo(cx);
            return true;
        }
        if m.control && !m.alt && !m.shift {
            match key {
                "c" => return self.copy_picked(window, cx),
                "a" => self.select_all(cx),
                "d" if !self.sel.is_empty() => self.duplicate(cx),
                "l" if !self.sel.is_empty() => self.lock_picked(cx),
                _ => return false,
            }
            return true;
        }
        // Shift makes the key itself another one on some keyboards.
        let step = match key {
            ">" | "." => Some(true),
            "<" | "," => Some(false),
            _ => None,
        };
        if m.control
            && !m.alt
            && (m.shift || matches!(key, "<" | ">"))
            && let Some(up) = step
        {
            self.size_words(|s| s.step(up), cx);
            return true;
        }
        if m.control || m.alt {
            return false;
        }
        if !m.shift
            && let Some(tool) = Tool::for_key(key)
        {
            self.pick_tool(tool, cx);
            self.highlighter = key == "h";
            return true;
        }
        match key {
            "0" => self.fit(window, cx),
            "1" => self.whole_size(window, cx),
            "2" => self.fit_picked(window, cx),
            "]" | "[" if !self.sel.is_empty() => self.order(key == "]", cx),
            "space" => {
                if !self.space {
                    self.space = true;
                    cx.notify();
                }
            }
            "escape" if self.tool != Tool::Move || self.connect_from.is_some() => {
                self.pick_tool(Tool::Move, cx)
            }
            "delete" | "backspace" if !self.sel.is_empty() || self.edge.is_some() => {
                self.remove_selected(cx)
            }
            "enter" if self.sel.len() == 1 => {
                let id = self.sel[0].clone();
                self.open(&id, cx);
            }
            "escape" if !self.sel.is_empty() || self.edge.is_some() => {
                self.sel.clear();
                self.edge = None;
                cx.notify();
            }
            "left" | "right" | "up" | "down" if !self.sel.is_empty() => {
                let step = if m.shift { 26 } else { 4 };
                let (dx, dy) = match key {
                    "left" => (-step, 0),
                    "right" => (step, 0),
                    "up" => (0, -step),
                    _ => (0, step),
                };
                self.nudge(dx, dy, cx);
            }
            _ => return false,
        }
        true
    }

    /// The files of the pictures and videos selected, each once, in the order picked.
    fn selected_files(&self) -> Vec<PathBuf> {
        let Some(b) = &self.board else {
            return vec![];
        };
        let mut out: Vec<PathBuf> = Vec::new();
        for n in self.sel.iter().filter_map(|id| b.node(id)) {
            if n.kind.is_media()
                && let Some(p) = self.media_path(n)
                && !out.contains(&p)
            {
                out.push(p);
            }
        }
        out
    }

    fn pick_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.tool = tool;
        self.connect_from = None;
        self.highlighter = false;
        self.size_picked = false;
        cx.notify();
    }

    /// How a thing made with this tool starts: the last pick, with a head for an arrow and
    /// none for a line.
    fn next_for(&self, tool: Tool) -> Ink {
        let mut ink = self.next.clone();
        ink.head = tool != Tool::Line;
        ink.highlight = tool == Tool::Pen && self.highlighter;
        if tool == Tool::Text {
            ink.size = self.readable(ink.size);
        }
        ink
    }

    /// What the bar under a selection offers, in order.
    fn acts(&self) -> Vec<(Act, String)> {
        let Some(b) = &self.board else {
            return vec![];
        };
        if self.drag.is_some() || self.pen.is_some() || self.connect_from.is_some() {
            return vec![];
        }
        if self.cropping.is_some() {
            return vec![
                (Act::CropDone, "Done".into()),
                (Act::CropNone, "Whole picture".into()),
                (Act::CropStop, "Cancel".into()),
            ];
        }
        if let Some(e) = self
            .edge
            .as_ref()
            .and_then(|e| b.edges.iter().find(|x| x.id == *e))
        {
            let words = if e.label.is_empty() {
                "Add words"
            } else {
                "Change words"
            };
            return vec![
                (Act::Words, words.into()),
                (Act::Flip, "Turn around".into()),
                (Act::Remove, "Remove".into()),
            ];
        }
        match self.sel.as_slice() {
            [] => vec![],
            [id] => {
                let Some(n) = b.node(id) else {
                    return vec![];
                };
                let mut out = Vec::new();
                if n.kind != NodeKind::Arrow {
                    out.push((Act::Connect, "Connect".into()));
                }
                match n.kind {
                    NodeKind::Picture | NodeKind::Gif | NodeKind::Note => {
                        out.push((Act::Open, "Open".into()))
                    }
                    NodeKind::Video => out.push((Act::Open, "Play".into())),
                    NodeKind::Website => out.push((Act::Browser, "Open in browser".into())),
                    NodeKind::Arrow => {
                        let words = if n.text.is_empty() {
                            "Add words"
                        } else {
                            "Change words"
                        };
                        out.push((Act::Words, words.into()));
                    }
                    _ => {}
                }
                if let Some(of) = n.item.as_ref().or(n.preview.as_ref()) {
                    out.push((Act::CopyId, super::copy_id_label(of).to_string()));
                }
                if n.locked {
                    out.retain(|(a, _)| *a != Act::Words);
                    out.push((Act::Unlock, "Unlock".into()));
                } else {
                    out.push((Act::Remove, "Remove".into()));
                }
                out
            }
            many => vec![
                (Act::Frame, "Put in a frame".into()),
                (Act::Remove, format!("Remove {}", many.len())),
            ],
        }
    }

    fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let one = self.sel.first().cloned();
        let node = one
            .as_ref()
            .and_then(|id| self.board.as_ref().and_then(|b| b.node(id)))
            .cloned();
        match act {
            Act::Connect => {
                if let Some(id) = one {
                    self.connect_from = Some(id);
                    self.tool = Tool::Arrow;
                    cx.emit(BoardEvent::Say("Now click what it connects to.".into()));
                }
            }
            Act::Open | Act::Browser => {
                if let Some(id) = one {
                    self.open(&id, cx);
                }
            }
            Act::CopyId => {
                if let Some(of) = node.and_then(|n| n.item.or(n.preview)) {
                    cx.emit(BoardEvent::CopyId(of));
                }
            }
            Act::Frame => self.put_in_frame(window, cx),
            Act::Words => {
                if let Some(e) = self.edge.clone() {
                    let label = self
                        .board
                        .as_ref()
                        .and_then(|b| b.edges.iter().find(|x| x.id == e))
                        .map(|x| x.label.clone())
                        .unwrap_or_default();
                    self.start_writing(Writing::Edge(e), label, window, cx);
                } else if let Some(n) = node {
                    self.start_writing(Writing::Node(n.id), n.text, window, cx);
                }
            }
            Act::Flip => {
                if let Some(e) = self.edge.clone() {
                    self.save(vec![BoardEdit::Flip { id: e }], true, cx);
                }
            }
            Act::Unlock => self.lock_picked(cx),
            Act::Remove => self.remove_selected(cx),
            Act::CropDone => self.end_crop(true, cx),
            Act::CropNone => self.crop_none(cx),
            Act::CropStop => self.end_crop(false, cx),
        }
        cx.notify();
    }

    /// A frame round everything selected, named for you to change.
    fn put_in_frame(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(b) = &self.board else { return };
        let rects: Vec<Rect> = b
            .nodes
            .iter()
            .filter(|n| self.sel.contains(&n.id))
            .map(|n| self.rect(n, window))
            .collect();
        let Some(first) = rects.first() else { return };
        let (mut x0, mut y0, mut x1, mut y1) =
            (first.x, first.y, first.x + first.w, first.y + first.h);
        for r in &rects {
            x0 = x0.min(r.x);
            y0 = y0.min(r.y);
            x1 = x1.max(r.x + r.w);
            y1 = y1.max(r.y + r.h);
        }
        let n = NewNode::new(What::Frame("Name this".into()))
            .at((x0 - 28.0).round() as f64, (y0 - 58.0).round() as f64)
            .size(
                (x1 - x0 + 56.0).round() as f64,
                (y1 - y0 + 90.0).round() as f64,
            );
        self.save_and_select(vec![BoardEdit::Add(n)], cx);
    }

    // ---- things from outside ---------------------------------------------------------------

    /// Where new things go: where they were dropped, else the middle of what you see.
    fn drop_point(&self, at: Option<Point<Pixels>>, window: &Window) -> (f32, f32) {
        match at {
            Some(p) if self.last.is_some_and(|b| b.contains(&p)) => self.to_board(p, window),
            _ => self.seen_area(window, 0.0).centre(),
        }
    }

    /// Pictures dropped or pasted: each saved as a picture about the board's place, then put
    /// where it was dropped. Files already in the vault go on as they are.
    pub fn put_files(
        &mut self,
        paths: Vec<PathBuf>,
        at: Option<Point<Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (x, y) = self.drop_point(at, window);
        let mut edits = Vec::new();
        let mut refused = 0;
        for (i, p) in paths.into_iter().enumerate() {
            let step = i as f32 * 36.0;
            // A picture saved on the way is named after its file: "city-at-night" as
            // "City at night".
            let title = p.file_stem().map(|s| {
                let words = s.to_string_lossy().replace(['-', '_'], " ");
                let mut c = words.trim().chars();
                c.next()
                    .map(|f| f.to_uppercase().chain(c).collect::<String>())
                    .unwrap_or_default()
            });
            let what = match p.strip_prefix(self.vault.root()) {
                Ok(rel) if p.is_file() => What::File(rel.to_string_lossy().replace('\\', "/")),
                _ if is_picture(&p) => What::Image(ImageInput::Path(p)),
                _ => {
                    refused += 1;
                    continue;
                }
            };
            let mut n = NewNode::new(what).at(
                (x - 170.0 + step).round() as f64,
                (y - 110.0 + step).round() as f64,
            );
            n.title = title.filter(|t| !t.is_empty());
            edits.push(BoardEdit::Add(n));
        }
        if refused > 0 {
            cx.emit(BoardEvent::Say(
                "Pictures and links go on a board. Other files stay where they are.".into(),
            ));
        }
        self.save_and_select(edits, cx);
    }

    /// A pasted picture: saved about the board's place and put in the middle of what you see.
    pub fn put_image(&mut self, bytes: Vec<u8>, window: &Window, cx: &mut Context<Self>) {
        let (x, y) = self.drop_point(None, window);
        let n = NewNode::new(What::Image(ImageInput::Bytes(bytes)))
            .at((x - 170.0).round() as f64, (y - 110.0).round() as f64);
        self.save_and_select(vec![BoardEdit::Add(n)], cx);
    }

    /// A pasted or dropped link: the saved website with that address, saved first if it's new.
    pub fn put_url(&mut self, url: String, window: &Window, cx: &mut Context<Self>) {
        let (x, y) = self.drop_point(None, window);
        let n =
            NewNode::new(What::Url(url)).at((x - 150.0).round() as f64, (y - 50.0).round() as f64);
        self.save_and_select(vec![BoardEdit::Add(n)], cx);
    }

    /// Puts something waiting in To place where it was let go, or, from a click, in the free
    /// spot nearest the middle of what you see.
    fn place_from_tray(
        &mut self,
        item: String,
        shelf: bool,
        at: Option<Point<Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (w, h) = self
            .known(&item)
            .map_or((340, 240), inline_core::thing_size);
        let (x, y) = match at {
            Some(p) => {
                let (x, y) = self.to_board(p, window);
                (
                    (x - w as f32 / 2.0).round() as i64,
                    (y - h as f32 / 2.0).round() as i64,
                )
            }
            None => {
                let (x, y) = self.seen_area(window, 0.0).centre();
                let nodes = self.board.as_ref().map_or(&[][..], |b| &b.nodes[..]);
                inline_core::free_spot(nodes, (x.round() as i64, y.round() as i64), w, h)
            }
        };
        let (x, y) = (x as f64, y as f64);
        let edit = if shelf {
            BoardEdit::Add(NewNode::new(What::Item(item)).at(x, y))
        } else {
            BoardEdit::FromTray {
                item,
                x,
                y,
                w: 0.0,
                h: 0.0,
            }
        };
        self.save_and_select(vec![edit], cx);
    }

    /// Whether a window point is over the To place panel.
    fn over_tray(&self, p: Point<Pixels>, window: &Window) -> bool {
        let wide = match (self.shelves.open, self.tray_open) {
            (true, _) => shelf::PANEL_PX,
            (_, true) => TRAY_PX,
            _ => return false,
        };
        let Some(b) = self.last else { return false };
        let rem = window.rem_size();
        let right = b.right() - theme::r(14.0).to_pixels(rem);
        let left = right - theme::r(wide).to_pixels(rem);
        p.x >= left && p.x <= right
    }

    /// What's being dragged out of To place, under the pointer.
    fn tray_ghost(&self) -> Option<AnyElement> {
        let Some(Drag::Tray {
            item, far: true, ..
        }) = &self.drag
        else {
            return None;
        };
        let (p, b) = (self.pointer.get()?, self.last?);
        let thing = self.known(item);
        let picture = thing
            .and_then(|x| x.path.as_ref())
            .and_then(|p| self.copies.get(p))
            .and_then(|c| c.small.clone().or_else(|| c.mid.clone()));
        let (w, h) = (px(140.0), px(100.0));
        let ghost = div()
            .absolute()
            .left(p.x - b.origin.x - w / 2.0)
            .top(p.y - b.origin.y - h / 2.0)
            .w(w)
            .h(h)
            .rounded(theme::r(8.0))
            .overflow_hidden()
            .opacity(0.85)
            .bg(self.pal.surface_hi);
        Some(match picture {
            Some(pic) => ghost
                .child(
                    crate::pictures::show(pic)
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
                .into_any_element(),
            None => ghost
                .p(theme::r(10.0))
                .text_token(theme::SMALL)
                .text_color(self.pal.text)
                .child(thing.map_or_else(|| item.clone(), |t| t.title.clone()))
                .into_any_element(),
        })
    }

    fn nudge(&mut self, dx: i64, dy: i64, cx: &mut Context<Self>) {
        let free = self.free_or_say(cx);
        if free.is_empty() {
            return;
        }
        let Some(b) = &self.board else { return };
        if self.nudge.is_none() {
            let was = b
                .nodes
                .iter()
                .filter(|n| free.contains(&n.id))
                .map(|n| (n.id.clone(), n.x, n.y))
                .collect();
            self.nudges += 1;
            self.nudge = Some((self.nudges, was));
        }
        let moves: Vec<(String, i64, i64, i64, i64)> = b
            .nodes
            .iter()
            .filter(|n| free.contains(&n.id))
            .map(|n| (n.id.clone(), n.x + dx, n.y + dy, n.w, n.h))
            .collect();
        self.place_now(&moves);
        self.nudges += 1;
        let at = self.nudges;
        if let Some((latest, _)) = &mut self.nudge {
            *latest = at;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(450))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.nudge.as_ref().is_some_and(|(g, _)| *g == at) {
                    this.flush_nudge(cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Saves nudges made with the arrow keys as one edit.
    fn flush_nudge(&mut self, cx: &mut Context<Self>) {
        let Some((_, was)) = self.nudge.take() else {
            return;
        };
        let Some(b) = &self.board else { return };
        let edits: Vec<BoardEdit> = was
            .iter()
            .filter_map(|(id, ..)| {
                let n = b.node(id)?;
                Some(BoardEdit::Place {
                    id: id.clone(),
                    x: Some(n.x as f64),
                    y: Some(n.y as f64),
                    w: None,
                    h: None,
                })
            })
            .collect();
        self.save(edits, true, cx);
    }

    /// Whether Delete with nothing selected means the board itself.
    pub fn delete_means_board(&self) -> bool {
        self.just_picked && self.pen.is_none()
    }

    fn remove_selected(&mut self, cx: &mut Context<Self>) {
        self.just_picked = false;
        let mut ids = self.free_or_say(cx);
        self.sel.retain(|s| !ids.contains(s));
        ids.extend(self.edge.take());
        if ids.is_empty() {
            return;
        }
        if let Some(b) = self.board.as_mut() {
            b.nodes.retain(|n| !ids.contains(&n.id));
            b.edges
                .retain(|e| !ids.contains(&e.id) && !ids.contains(&e.from) && !ids.contains(&e.to));
        }
        let n = ids.len();
        self.save(
            ids.into_iter().map(|id| BoardEdit::Remove { id }).collect(),
            true,
            cx,
        );
        if n > 0 {
            cx.emit(BoardEvent::Say(
                "Off the board, still in Inline. Ctrl+Z puts it back.".into(),
            ));
        }
        cx.notify();
    }

    // ---- pictures ------------------------------------------------------------------------

    /// The picture file a node shows: its item's, else its own file.
    fn media_path(&self, n: &BoardNode) -> Option<PathBuf> {
        if let Some(item) = &n.item {
            return self
                .things
                .get(&item.to_ascii_uppercase())
                .and_then(|t| t.path.clone());
        }
        let rel = n.file.as_ref()?;
        let p = self
            .vault
            .root()
            .join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        p.is_file().then_some(p)
    }

    /// The copy to decode for a picture this wide on screen, if there is one yet, and a
    /// smaller copy to draw while it loads or when the budget is spent.
    fn copy_for(
        &self,
        path: &Path,
        device_px: f32,
        playing: bool,
    ) -> Option<(PathBuf, Option<PathBuf>)> {
        let c = self.copies.get(path);
        let small = c.and_then(|c| c.small.clone().or_else(|| c.mid.clone()));
        let mid = c.and_then(|c| c.mid.clone().or_else(|| c.small.clone()));
        if playing {
            return Some((path.to_path_buf(), mid));
        }
        c?;
        match tier_for(device_px) {
            Tier::Small => small.map(|s| (s, None)),
            Tier::Mid => mid.map(|m| (m, small)),
            // A video's own file isn't a picture: its still is the most there is.
            Tier::Full if is_video(path) => mid.map(|m| (m, small)),
            Tier::Full => Some((path.to_path_buf(), mid)),
        }
    }

    /// Decides which pictures to load this frame, a few at a time, and lets go of the ones
    /// not needed. Returns the decoded pictures to draw, by the copy each node asked for: a
    /// picture whose copy isn't ready, or doesn't fit the budget, gets its smaller copy, so
    /// it's never a plain tile while a copy of it exists.
    fn load_pictures(
        &mut self,
        wanted: Vec<(PathBuf, f32, Option<PathBuf>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> HashMap<PathBuf, Arc<RenderImage>> {
        let mut ready = HashMap::new();
        let mut touched: HashSet<PathBuf> = HashSet::new();
        let (mut loading, mut used) = (0, 0);
        let mut order = wanted;
        order.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (path, _, fallback) in order {
            if ready.contains_key(&path) {
                continue;
            }
            let admitted = self.admitted.contains(&path);
            // The nearest picture always gets in, however big.
            let full = used >= PICTURE_BUDGET;
            if !full && (admitted || loading < LOADING_AT_ONCE) {
                let got = crate::pictures::load(&path, window, cx);
                self.admitted.insert(path.clone());
                touched.insert(path.clone());
                match got {
                    Some(Ok(image)) => {
                        used += crate::pictures::decoded_bytes(&image);
                        ready.insert(path, image);
                        continue;
                    }
                    Some(Err(_)) => {}
                    None => {
                        loading += 1;
                        used += guessed_bytes(&path);
                    }
                }
            }
            // Not ready, or past the budget: the smaller copy meanwhile.
            let Some(small) = fallback.filter(|f| *f != path) else {
                continue;
            };
            let had = self.admitted.contains(&small);
            if !had && loading >= LOADING_AT_ONCE {
                continue;
            }
            let got = crate::pictures::load(&small, window, cx);
            self.admitted.insert(small.clone());
            touched.insert(small.clone());
            match got {
                Some(Ok(image)) => {
                    used += crate::pictures::decoded_bytes(&image);
                    ready.insert(path, image);
                }
                Some(Err(_)) => {}
                None => loading += 1,
            }
        }
        // What it no longer asks for goes by itself (`crate::pictures`).
        self.admitted = touched;
        ready
    }
}

impl BoardView {
    /// GPUI rounds the corners of the whole picture, so one cropped to its node loses them:
    /// cut it first, keeping the middle as `cover` would. Not while a node is being resized,
    /// when the cut changes every frame, and not for GIFs.
    fn cut_to_shape(
        &mut self,
        nodes: &[BoardNode],
        shown: &mut HashMap<String, PathBuf>,
        pictures: &mut HashMap<PathBuf, Arc<RenderImage>>,
        window: &mut Window,
    ) {
        // A crop keeps its cut while it's resized: the shape stays, so the cut does too.
        let resizing = match &self.drag {
            Some(Drag::Resize { id, was, .. }) => {
                Some((id.clone(), was.0 as f32 / was.1.max(1) as f32))
            }
            _ => None,
        };
        let cropping = self.cropping.as_ref().map(|c| c.id.clone());
        let mut kept = HashMap::new();
        for n in nodes.iter().filter(|n| n.kind.is_media()) {
            if cropping.as_ref() == Some(&n.id) {
                continue;
            }
            let Some(path) = shown.get(&n.id) else {
                continue;
            };
            let Some(image) = pictures.get(path).cloned() else {
                continue;
            };
            if (resizing.is_some() && n.crop.is_none()) || image.frame_count() != 1 {
                continue;
            }
            let r = self.rect(n, window);
            let aspect = match &resizing {
                Some((id, was)) if *id == n.id => *was,
                _ => r.w / r.h.max(1.0),
            };
            let Some(cut) = cover_cut(&image, n.crop, aspect) else {
                continue;
            };
            let key = (Arc::as_ptr(&image) as usize, cut);
            let cropped = match self.crops.remove(&key) {
                Some(c) => c,
                None => match crop(&image, cut) {
                    Some(c) => Arc::new(c),
                    None => continue,
                },
            };
            let own = PathBuf::from(format!("{}#cut{}", path.display(), n.id));
            pictures.insert(own.clone(), cropped.clone());
            shown.insert(n.id.clone(), own);
            kept.insert(key, cropped);
        }
        // Cuts no longer drawn give their place on the graphics card back too.
        for (_, old) in std::mem::replace(&mut self.crops, kept) {
            let _ = window.drop_image(old);
        }
    }
}

/// The part of a picture a box of this shape shows, when that's less than all of it: x, y,
/// width, height in its pixels.
fn cover_cut(
    image: &RenderImage,
    crop: Option<inline_core::Crop>,
    aspect: f32,
) -> Option<[u32; 4]> {
    let s = image.size(0);
    let (w, h) = (s.width.0.max(1) as u32, s.height.0.max(1) as u32);
    let [x, y, pw, ph] = arrange::part_shown(crop, (w as f32, h as f32), aspect);
    let left = ((x * w as f32).round() as u32).min(w - 1);
    let top = ((y * h as f32).round() as u32).min(h - 1);
    let cut = [
        left,
        top,
        ((pw * w as f32).round() as u32).clamp(1, w - left),
        ((ph * h as f32).round() as u32).clamp(1, h - top),
    ];
    (cut != [0, 0, w, h]).then_some(cut)
}

/// A copy of one frame's pixels inside `cut`.
fn crop(image: &RenderImage, cut: [u32; 4]) -> Option<RenderImage> {
    let full_w = image.size(0).width.0.max(0) as usize;
    let bytes = image.as_bytes(0)?;
    let [x, y, w, h] = cut.map(|v| v as usize);
    let mut part = Vec::with_capacity(w * h * 4);
    for row in y..y + h {
        let start = (row * full_w + x) * 4;
        part.extend_from_slice(bytes.get(start..start + w * 4)?);
    }
    let part = image::RgbaImage::from_raw(w as u32, h as u32, part)?;
    Some(RenderImage::new(vec![image::Frame::new(part)]))
}

/// What a picture still loading will take: its copy's largest size, or a guess for an
/// original until it arrives.
fn guessed_bytes(path: &Path) -> usize {
    let tier = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str());
    match tier {
        Some("256") => 256 * 192 * 4,
        _ if path.starts_with(ThumbCache::default_dir()) => 640 * 480 * 4,
        _ => 8 << 20,
    }
}

fn is_picture(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
    )
}

fn is_video(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(ext.as_str(), "mp4" | "webm" | "mov" | "mkv" | "avi" | "m4v")
}

fn unit_px(window: &Window) -> f32 {
    f32::from(window.rem_size()) / theme::BASE_REM_PX
}

fn place_title(vault: &Vault, about: &str) -> String {
    match inline_core::Target::parse(about) {
        Ok(inline_core::Target::Profile(p)) => vault.profile_title(&p),
        Ok(inline_core::Target::Project(p)) => vault
            .project(&p)
            .map(|p| p.title())
            .unwrap_or_else(|_| p.clone()),
        _ => about.to_string(),
    }
}

impl BoardView {
    fn ground(&self) -> Hsla {
        let pal = self.pal;
        pal.shell
    }

    /// A preview's name and sentence, under it.
    fn preview_words(&self, title: &str, sentence: &str, r: Rect) -> AnyElement {
        let pal = self.pal;
        div()
            .absolute()
            .left(px(r.x))
            .top(px(r.y + r.h + 8.0))
            .w(px(r.w.max(200.0)))
            .flex()
            .flex_col()
            .child(
                div()
                    .text_token(theme::BODY_STRONG)
                    .text_color(pal.text)
                    .truncate()
                    .child(SharedString::from(title.to_string())),
            )
            .child(
                div()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(SharedString::from(sentence.to_string())),
            )
            .into_any_element()
    }

    /// A card's name, and the words under it.
    fn card_words(&self, n: &BoardNode) -> (String, String) {
        let thing = n
            .item
            .as_ref()
            .and_then(|i| self.things.get(&i.to_ascii_uppercase()));
        let missing = n.item.is_some() && thing.is_none() && !self.things.is_empty();
        match (n.kind, thing) {
            (_, None) if missing => ("Missing".to_string(), String::new()),
            (NodeKind::Website, Some(t)) => (
                t.title.clone(),
                t.url
                    .as_deref()
                    .and_then(|u| u.split("://").nth(1))
                    .map(|u| u.split('/').next().unwrap_or(u).to_string())
                    .unwrap_or_default(),
            ),
            (NodeKind::Website, None) => (n.url.clone().unwrap_or_default(), String::new()),
            (_, Some(t)) => (
                t.title.clone(),
                self.excerpts
                    .get(&t.id.to_ascii_uppercase())
                    .cloned()
                    .unwrap_or_default(),
            ),
            (_, None) => (
                n.file
                    .as_deref()
                    .and_then(|f| f.rsplit('/').next())
                    .unwrap_or("File")
                    .to_string(),
                String::new(),
            ),
        }
    }

    fn node_element(
        &self,
        n: &BoardNode,
        r: Rect,
        k: f32,
        pictures: &HashMap<PathBuf, Arc<RenderImage>>,
        shown: &HashMap<String, PathBuf>,
    ) -> Option<AnyElement> {
        let pal = self.pal;
        let s = |v: f32| px(v * k);
        let place = div().absolute().left(px(r.x)).top(px(r.y)).w(px(r.w));
        let thing = n
            .item
            .as_ref()
            .and_then(|i| self.things.get(&i.to_ascii_uppercase()));
        let missing = n.item.is_some() && thing.is_none() && !self.things.is_empty();
        Some(match n.kind {
            NodeKind::Picture | NodeKind::Gif | NodeKind::Video => {
                let image = shown.get(&n.id).and_then(|p| pictures.get(p)).cloned();
                let body = match image {
                    // An id lets GPUI keep a GIF's place in its frames, so it plays.
                    Some(image) => {
                        let (which, id) = (image.id, format!("board-picture-{}", n.id));
                        crate::pictures::moving(crate::pictures::decoded(image), &id, which)
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .rounded(s(unit::PICTURE_CORNER))
                            .into_any_element()
                    }
                    None => div()
                        .size_full()
                        .rounded(s(unit::PICTURE_CORNER))
                        .bg(pal.surface_hi)
                        .when(missing, |el| {
                            el.flex()
                                .items_center()
                                .justify_center()
                                .text_size(s(unit::CARD_TEXT))
                                .text_color(pal.muted)
                                .child("Missing")
                        })
                        .into_any_element(),
                };
                place
                    .h(px(r.h))
                    .overflow_hidden()
                    .rounded(s(unit::PICTURE_CORNER))
                    .shadow(vec![gpui::BoxShadow {
                        color: Hsla::black().opacity(unit::PICTURE_SHADOW),
                        offset: point(px(0.0), s(2.0)),
                        blur_radius: s(10.0),
                        spread_radius: px(0.0),
                    }])
                    .child(body)
                    .when(n.kind == NodeKind::Picture, |el| {
                        el.children(thing.and_then(|t| t.path.as_deref()).and_then(|p| {
                            crate::components::markup_stage::marks_over_part(p, n.crop)
                        }))
                    })
                    .when(n.kind == NodeKind::Video, |el| {
                        el.child(
                            div()
                                .absolute()
                                .left(s(10.0))
                                .bottom(s(10.0))
                                .size(s(26.0))
                                .rounded_full()
                                .bg(Hsla::black().opacity(unit::PLAY_BADGE))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    svg()
                                        .path(assets::PLAY)
                                        .size(s(12.0))
                                        .text_color(pal.on_dark()),
                                ),
                        )
                    })
                    .into_any_element()
            }
            NodeKind::Note | NodeKind::Website | NodeKind::File => {
                let (title, body) = self.card_words(n);
                place
                    .h(px(r.h))
                    .overflow_hidden()
                    .rounded(s(unit::CARD_CORNER))
                    .bg(pal.surface)
                    .border(px(1.0))
                    .border_color(pal.line)
                    .px(s(18.0))
                    .py(s(16.0))
                    .flex()
                    .flex_col()
                    .gap(s(6.0))
                    .child(
                        div()
                            .font_family(theme::SANS)
                            .text_size(s(unit::CARD_TITLE))
                            .line_height(s(23.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if missing { pal.muted } else { pal.text })
                            .child(title),
                    )
                    .when(!body.is_empty(), |el| {
                        el.child(
                            div()
                                .font_family(theme::SANS)
                                .text_size(s(unit::CARD_TEXT))
                                .line_height(s(23.0))
                                .text_color(if n.kind == NodeKind::Website {
                                    pal.muted
                                } else {
                                    pal.ink
                                })
                                .when(n.kind == NodeKind::Website, |el| el.child(body.clone()))
                                .when(n.kind != NodeKind::Website, |el| {
                                    el.child(formatted(&body, pal))
                                }),
                        )
                    })
                    .into_any_element()
            }
            NodeKind::Text => {
                let size = self.words_size(n);
                place
                    .font_family(ink::family(n.ink.font))
                    .text_size(s(size))
                    .line_height(s(size * unit::LINE_HEIGHT))
                    .text_color(ink::ink_colour(&n.ink, &pal))
                    .whitespace_normal()
                    .map(|el| match n.ink.align {
                        Align::Left => el,
                        Align::Center => el.text_center(),
                        Align::Right => el.text_right(),
                    })
                    .child(n.text.clone())
                    .into_any_element()
            }
            NodeKind::Box | NodeKind::Circle | NodeKind::Diamond | NodeKind::Drawing => {
                let sketch = self.sketch_of(n, (r.w / k).round(), (r.h / k).round());
                let ink = n.ink.clone();
                let stroke = ink::ink_colour(&ink, &pal);
                let fill = ink::fill_colours(&ink, &pal);
                let size = ink.size.units();
                // Words in a diamond keep to its middle half.
                let pad = if n.kind == NodeKind::Diamond {
                    r.w / 4.0
                } else {
                    10.0 * k
                };
                place
                    .h(px(r.h))
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                let o = bounds.origin;
                                let at = |p: (f32, f32)| o + point(px(p.0 * k), px(p.1 * k));
                                ink::paint(&sketch, &at, k, &ink, stroke, fill, window);
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .when(!n.text.is_empty(), |el| {
                        el.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .px(px(pad))
                                .py(s(6.0))
                                .font_family(ink::family(n.ink.font))
                                .text_size(s(size))
                                .line_height(s(size * unit::LINE_HEIGHT))
                                .text_color(stroke)
                                .text_center()
                                .child(n.text.clone()),
                        )
                    })
                    .into_any_element()
            }
            NodeKind::Frame => {
                let (x, y, size) = self.name_at(n, r, k);
                // Above it, the name never runs over the frame beside this one.
                let above = y < r.y;
                place
                    .h(px(r.h))
                    .rounded(s(unit::FRAME_CORNER))
                    .bg(pal.line)
                    .child(
                        div()
                            .absolute()
                            .left(px(x - r.x))
                            .top(px(y - r.y))
                            .font_family(theme::SANS)
                            .text_size(px(size))
                            .line_height(px(size * 1.41))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.text)
                            .whitespace_nowrap()
                            .when(above, |el| el.w(px(r.w.max(48.0))).truncate())
                            .child(n.text.clone()),
                    )
                    .into_any_element()
            }
            NodeKind::Arrow => return None,
        })
    }
}

fn note_excerpt(t: &Thing) -> String {
    if !t.words.is_empty() {
        return t.words.chars().take(400).collect();
    }
    let Some(path) = &t.path else {
        return String::new();
    };
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let body = match text.strip_prefix("---") {
        Some(rest) => rest.split_once("\n---").map_or(rest, |(_, b)| b),
        None => &text,
    };
    body.lines()
        .map(|l| l.trim_start_matches(['#', '>', ' ']))
        .filter(|l| !l.trim().is_empty() && !l.starts_with("```") && !l.starts_with("!["))
        .take(7)
        .collect::<Vec<_>>()
        .join("\n")
}

/// A note's first words as the note shows them: bold, italic and code, not their marks.
fn formatted(text: &str, pal: Palette) -> gpui::StyledText {
    let mut out = String::new();
    let mut looks = Vec::new();
    for s in crate::markdown::spans(text) {
        let from = out.len();
        out.push_str(&s.text);
        let look = gpui::HighlightStyle {
            color: (s.bold || s.code).then_some(pal.text),
            font_weight: s.bold.then_some(FontWeight::SEMIBOLD),
            font_style: s.italic.then_some(gpui::FontStyle::Italic),
            ..Default::default()
        };
        if look != gpui::HighlightStyle::default() {
            looks.push((from..out.len(), look));
        }
    }
    gpui::StyledText::new(out).with_highlights(looks)
}

impl Render for BoardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let began = Instant::now();
        if let Some(now) = self.seen.get()
            && Some(now) != self.last
        {
            self.resized(now, window, cx);
        }
        let pal = self.pal;
        let k = self.k(window);
        self.k_seen = k;
        self.sync_size(window, cx);
        self.fit_when_asked(window, cx);
        let ground = self.ground();
        let me = cx.entity();

        // What's near enough to draw, and the pictures it needs.
        let area = self.seen_area(window, KEEP_NEAR);
        let scale = window.scale_factor();
        let (cx0, cy0) = self.seen_area(window, 0.0).centre();
        let mut wanted = Vec::new();
        let mut shown: HashMap<String, PathBuf> = HashMap::new();
        let mut all_media = Vec::new();
        let nodes: Vec<BoardNode> = self
            .board
            .as_ref()
            .map(|b| b.nodes.clone())
            .unwrap_or_default();
        for n in nodes.iter().filter(|n| n.kind.is_media()) {
            let Some(path) = self.media_path(n) else {
                continue;
            };
            all_media.push(path.clone());
            let r = self.rect(n, window);
            if !r.meets(&area) {
                continue;
            }
            let playing = n.kind == NodeKind::Gif && self.hover.as_deref() == Some(n.id.as_str());
            // All of a cropped picture is decoded, so it needs a copy as sharp as that.
            let wide = match (&self.cropping, n.crop) {
                (Some(c), _) if c.id == n.id => c.whole.w,
                (_, Some(c)) => r.w / c[2].max(0.01),
                _ => r.w,
            };
            if let Some((copy, smaller)) = self.copy_for(&path, wide * k * scale, playing) {
                let (x, y) = r.centre();
                wanted.push((copy.clone(), (x - cx0).hypot(y - cy0), smaller));
                shown.insert(n.id.clone(), copy);
            }
        }
        if self.tray_open
            && let Some(b) = &self.board
        {
            all_media.extend(b.tray.iter().filter_map(|t| {
                self.things
                    .get(&t.item.to_ascii_uppercase())
                    .and_then(|x| x.path.clone())
            }));
        }
        all_media.extend(self.shelf_media(window));
        self.ask_for_copies(all_media, cx);
        let mut pictures = if self.hidden {
            HashMap::new()
        } else {
            self.load_pictures(wanted, window, cx)
        };
        let being_cropped = self
            .cropping
            .as_ref()
            .and_then(|c| pictures.get(shown.get(&c.id)?).cloned());
        self.cut_to_shape(&nodes, &mut shown, &mut pictures, window);
        let shown_t = self.reveal_step(&nodes, &shown, &pictures, window);

        let mut frames = Vec::new();
        let mut things = Vec::new();
        let mut rings = Vec::new();
        let mut labels = Vec::new();
        // Lines and arrows, hand-drawn, in screen px: each sketch with its ink and whether
        // it's selected.
        let mut lines: Vec<(Rc<rough::Sketch>, Ink, bool)> = Vec::new();
        let line_of = |pts: &[(f32, f32)], ink: &Ink, id: &str| {
            Rc::new(ink::line_sketch(pts, ink, rough::seed_of(id)))
        };
        let to_screen = |p: (f32, f32)| (p.0 * k + self.view.x, p.1 * k + self.view.y);
        for n in &nodes {
            let r = self.rect(n, window);
            let picked = self.sel.contains(&n.id);
            if n.kind == NodeKind::Arrow {
                if let Some((a, z)) = self.arrow_ends(n, window) {
                    lines.push((line_of(&[a, z], &n.ink, &n.id), n.ink.clone(), picked));
                    if !n.text.is_empty() && !self.writing_on(&n.id) {
                        let m = to_screen(((a.0 + z.0) / 2.0, (a.1 + z.1) / 2.0));
                        labels.push(self.label(&n.text, m, k));
                    }
                }
                continue;
            }
            if !r.meets(&area) || self.cropping.as_ref().is_some_and(|c| c.id == n.id) {
                continue;
            }
            let mut sr = self.screen(r, window);
            // A preview with the pointer on it lifts, and its words come underneath, as
            // Saved does.
            let lifted = n.preview.is_some() && self.hover.as_deref() == Some(n.id.as_str());
            if lifted {
                sr.y -= 6.0;
                if let Some((title, sentence)) =
                    n.preview.as_ref().and_then(|p| self.previews.get(p))
                {
                    labels.push(self.preview_words(title, sentence, sr));
                }
            }
            let quiet;
            let n = if self.writing_on(&n.id) {
                let mut q = n.clone();
                q.text.clear();
                quiet = q;
                &quiet
            } else {
                n
            };
            if let Some(el) = self.node_element(n, sr, k, &pictures, &shown) {
                if n.kind == NodeKind::Frame {
                    frames.push(el);
                } else {
                    things.push(el);
                }
            }
            if picked {
                let grip = self.sel.len() == 1 && !n.locked;
                rings.push(self.ring(sr, grip, grip && n.kind == NodeKind::Text, window));
            }
        }
        if let Some(b) = &self.board {
            for e in &b.edges {
                let Some(c) = self.curve(&e.from, &e.to, window) else {
                    continue;
                };
                let pts: Vec<(f32, f32)> = (0..=10).map(|i| bezier(&c, i as f32 / 10.0)).collect();
                let picked = self.edge.as_deref() == Some(e.id.as_str());
                if !e.label.is_empty() && !self.writing_on(&e.id) {
                    let m = to_screen(bezier(&c, 0.5));
                    labels.push(self.label(&e.label, m, k));
                }
                lines.push((line_of(&pts, &e.ink, &e.id), e.ink.clone(), picked));
            }
        }
        let mut draft = None;
        if let Some(Drag::Draw {
            tool,
            from,
            to,
            start,
            ..
        }) = &self.drag
        {
            if matches!(tool, Tool::Arrow | Tool::Line) {
                let a = start
                    .as_ref()
                    .and_then(|id| self.board.as_ref()?.node(id))
                    .map(|o| {
                        edge_point(
                            self.rect(o, window),
                            Rect {
                                x: to.0,
                                y: to.1,
                                w: 0.0,
                                h: 0.0,
                            },
                            10.0,
                        )
                    })
                    .unwrap_or(*from);
                let ink = self.next_for(*tool);
                lines.push((line_of(&[a, *to], &ink, "draft"), ink, true));
            } else if *tool == Tool::Text {
                let (a, b) = (to_screen(*from), to_screen(*to));
                draft = Some(
                    div()
                        .absolute()
                        .left(px(a.0.min(b.0)))
                        .top(px(a.1.min(b.1)))
                        .w(px((a.0 - b.0).abs()))
                        .h(px((a.1 - b.1).abs()))
                        .border(px(1.0))
                        .border_color(pal.accent)
                        .rounded(px(4.0))
                        .into_any_element(),
                );
            } else {
                let kind = match tool {
                    Tool::Circle => NodeKind::Circle,
                    Tool::Diamond => NodeKind::Diamond,
                    _ => NodeKind::Box,
                };
                let (w, h) = ((to.0 - from.0).abs(), (to.1 - from.1).abs());
                let ink = self.next_for(*tool);
                let sketch = ink::node_sketch(kind, &ink, w, h, &[], rough::seed_of("draft"));
                let corner = (from.0.min(to.0), from.1.min(to.1));
                let view = self.view;
                let stroke = ink::ink_colour(&ink, &pal);
                let fill = ink::fill_colours(&ink, &pal);
                draft = Some(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let o = bounds.origin;
                            let at = |p: (f32, f32)| {
                                o + point(
                                    px((corner.0 + p.0) * k + view.x),
                                    px((corner.1 + p.1) * k + view.y),
                                )
                            };
                            ink::paint(&sketch, &at, k, &ink, stroke, fill, window);
                        },
                    )
                    .absolute()
                    .size_full()
                    .into_any_element(),
                );
            }
        }
        if let Some(Drag::Pen { points }) = &self.drag {
            let ink = self.next_for(Tool::Pen);
            let sketch = rough::Sketch {
                ink_fill: vec![rough::pen_outline(points, ink::pen_size(&ink))],
                ..Default::default()
            };
            let view = self.view;
            let stroke = ink::ink_colour(&ink, &pal);
            draft = Some(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let o = bounds.origin;
                        let at =
                            |p: (f32, f32)| o + point(px(p.0 * k + view.x), px(p.1 * k + view.y));
                        ink::paint(&sketch, &at, k, &ink, stroke, None, window);
                    },
                )
                .absolute()
                .size_full()
                .into_any_element(),
            );
        }
        let pen = self.pen_element(k, window);
        let ink_panel = self.ink_panel(window, cx);
        let ctx_bar = self.ctx_bar(window, cx);
        let tray = self.tray_panel(window, cx);
        let shelf = self.shelf_panel(window, cx);
        let ghost = self.tray_ghost();
        let marquee = match &self.drag {
            Some(Drag::Marquee { from, to, .. }) => {
                let (a, b) = (to_screen(*from), to_screen(*to));
                Some(
                    div()
                        .absolute()
                        .left(px(a.0.min(b.0)))
                        .top(px(a.1.min(b.1)))
                        .w(px((a.0 - b.0).abs()))
                        .h(px((a.1 - b.1).abs()))
                        .border(px(1.0))
                        .border_color(pal.accent)
                        .bg(pal.accent.opacity(0.06)),
                )
            }
            _ => None,
        };

        // What lines up with the things being moved.
        let hair = theme::hairline(window);
        let guides: Vec<_> = self
            .guides
            .1
            .iter()
            .map(|(a, z)| {
                let (a, z) = (to_screen(*a), to_screen(*z));
                div()
                    .absolute()
                    .left(px(a.0))
                    .top(px(a.1))
                    .w(px(z.0 - a.0).max(hair))
                    .h(px(z.1 - a.1).max(hair))
                    .bg(pal.accent.opacity(0.6))
            })
            .collect();
        let crop_layer = self.crop_layer(being_cropped, window);
        let menu = self.menu_layer(window, cx);

        let accent = pal.accent;
        let colours: Vec<Hsla> = lines
            .iter()
            .map(|(_, ink, picked)| {
                if *picked {
                    accent
                } else {
                    ink::ink_colour(ink, &pal)
                }
            })
            .collect();
        let view = self.view;
        let wires_layer = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let o = bounds.origin;
                let at = |p: (f32, f32)| o + point(px(p.0 * k + view.x), px(p.1 * k + view.y));
                for ((sketch, ink, _), colour) in lines.iter().zip(&colours) {
                    ink::paint(sketch, &at, k, ink, *colour, None, window);
                }
            },
        )
        .absolute()
        .size_full();

        // Measures the board, and follows a drag outside it.
        let seen = self.seen.clone();
        let last = self.last;
        let dragging = self.drag.is_some();
        let costs = self.frames.clone();
        let watcher = canvas(
            move |bounds, _, _| {
                seen.set(Some(bounds));
                bounds
            },
            move |bounds, _, window, cx| {
                if Some(bounds) != last {
                    // A notify while painting can be folded into this frame and lost.
                    cx.notify(me.entity_id());
                    window.request_animation_frame();
                }
                let mover = me.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    if !dragging && !bounds.contains(&ev.position) {
                        return;
                    }
                    mover.update(cx, |b, cx| b.mouse_move(ev.position, window, cx));
                });
                // Always, not only while a drag was painted: a quick tap can press and let go
                // before the next frame, and the drag must still end.
                let upper = me.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        upper.update(cx, |b, cx| b.mouse_up(window, cx));
                    }
                });
                if let Some(c) = &costs {
                    c.borrow_mut()
                        .costs
                        .push(began.elapsed().as_secs_f32() * 1000.0);
                }
            },
        )
        .absolute()
        .size_full();

        let cursor = match &self.drag {
            Some(Drag::Pan { .. } | Drag::Tray { .. }) => CursorStyle::ClosedHand,
            None if self.space => CursorStyle::OpenHand,
            _ if !self.tool.holds() => CursorStyle::Crosshair,
            Some(Drag::Resize { side: true, .. }) => CursorStyle::ResizeLeftRight,
            Some(Drag::Resize { .. }) => CursorStyle::ResizeUpLeftDownRight,
            _ => CursorStyle::Arrow,
        };
        let empty = self.board.as_ref().is_some_and(|b| b.nodes.is_empty());
        div()
            .id(SharedString::from(format!("board-{}", self.slug)))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(ground)
            .cursor(cursor)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    this.mouse_down(ev, window, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    this.mouse_down(ev, window, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    this.right_click(ev, window, cx)
                }),
            )
            .on_scroll_wheel(
                cx.listener(|this, ev: &ScrollWheelEvent, window, cx| this.wheel(ev, window, cx)),
            )
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if crate::drag_out::is_out() {
                    return;
                }
                let at = this.pointer.get();
                this.put_files(paths.paths().to_vec(), at, window, cx)
            }))
            .child(watcher)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .when(shown_t < 1.0, |el| el.opacity(shown_t))
                    .children(frames)
                    .child(wires_layer)
                    .children(things)
                    .children(labels)
                    .children(rings)
                    .children(guides),
            )
            .children(crop_layer)
            .children(marquee)
            .children(draft)
            .children(pen)
            .when(empty, |el| el.child(self.empty_words(cx)))
            .when_some(self.error.clone(), |el, e| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_token(theme::BODY)
                        .text_color(pal.muted)
                        .child(e),
                )
            })
            .children(self.owner_tag(cx))
            .children(ink_panel)
            .children(tray)
            .children(shelf)
            .children(ghost)
            .children(ctx_bar)
            .child(self.dock(window, cx))
            .children(menu)
    }
}

impl Reveal {
    fn now() -> Self {
        Reveal {
            shown: Instant::now(),
            waited: false,
            ready: None,
        }
    }
}

impl BoardView {
    /// How far the items have faded in: 0 while the pictures in view are still loading (for
    /// a moment at most), then up to 1. Pictures already there show at once.
    fn reveal_step(
        &mut self,
        nodes: &[BoardNode],
        shown: &HashMap<String, PathBuf>,
        pictures: &HashMap<PathBuf, Arc<RenderImage>>,
        window: &mut Window,
    ) -> f32 {
        let Some(mut r) = self.reveal else {
            return 1.0;
        };
        if self.hidden {
            return 0.0;
        }
        if r.ready.is_none() {
            let view = self.seen_area(window, 0.0);
            let waiting = self.board.is_none()
                || !self.things_found
                || nodes.iter().filter(|n| n.kind.is_media()).any(|n| {
                    let Some(path) = self.media_path(n) else {
                        return false;
                    };
                    if !self.rect(n, window).meets(&view) {
                        return false;
                    }
                    match shown.get(&n.id) {
                        Some(p) => !pictures.contains_key(p),
                        // No copy to draw: waiting only until the copies are known.
                        None => !self.copies.contains_key(&path),
                    }
                });
            let late = r.shown.elapsed().as_millis() >= REVEAL_WAIT_MS;
            if waiting && !late {
                r.waited = true;
                self.reveal = Some(r);
                // Checks again next frame, so the wait ends on time with nothing to wake it.
                window.request_animation_frame();
                return 0.0;
            }
            if !r.waited {
                self.reveal = None;
                return 1.0;
            }
            r.ready = Some(Instant::now());
        }
        let t = r.ready.map_or(0.0, |at| {
            at.elapsed().as_secs_f32() * 1000.0 / REVEAL_FADE_MS
        });
        if t >= 1.0 {
            self.reveal = None;
            return 1.0;
        }
        self.reveal = Some(r);
        window.request_animation_frame();
        theme::ease(t.max(0.0))
    }

    fn label(&self, text: &str, at: (f32, f32), k: f32) -> AnyElement {
        let pal = self.pal;
        let size = (15.0 * k).max(9.0);
        div()
            .absolute()
            .left(px(at.0 - 200.0))
            .top(px(at.1 - size * 0.8))
            .w(px(400.0))
            .flex()
            .justify_center()
            .child(
                div()
                    .px(px(9.0 * k))
                    .rounded(px(6.0 * k))
                    .bg(self.ground())
                    .font_family(theme::SANS)
                    .text_size(px(size))
                    .line_height(px(size * 1.47))
                    .text_color(pal.text)
                    .whitespace_nowrap()
                    .child(text.to_string()),
            )
            .into_any_element()
    }

    /// The outline round what's selected, and the grip that resizes the one thing selected.
    fn ring(&self, r: Rect, grip: bool, side: bool, window: &Window) -> AnyElement {
        let pal = self.pal;
        let line = theme::to_pixels(window, 2.0);
        let gap = f32::from(theme::to_pixels(window, 3.0)) + f32::from(line);
        let g = f32::from(theme::to_pixels(window, 13.0));
        div()
            .absolute()
            .left(px(r.x - gap))
            .top(px(r.y - gap))
            .w(px(r.w + gap * 2.0))
            .h(px(r.h + gap * 2.0))
            .border(line)
            .border_color(pal.accent)
            .rounded(theme::to_pixels(window, 8.0))
            .when(grip, |el| {
                el.child(
                    div()
                        .absolute()
                        .right(px(-g / 2.0 - 1.0))
                        .bottom(px(-g / 2.0 - 1.0))
                        .size(px(g))
                        .rounded(theme::to_pixels(window, 4.0))
                        .bg(pal.accent)
                        .border(line)
                        .border_color(self.ground()),
                )
            })
            .when(side, |el| {
                // A short bar at the middle of its right side.
                let (w, h) = (g * 0.7, g * 1.6);
                el.child(
                    div()
                        .absolute()
                        .right(px(-w / 2.0 - 1.0))
                        .top(px((r.h + gap * 2.0 - h) / 2.0 - f32::from(line)))
                        .w(px(w))
                        .h(px(h))
                        .rounded(theme::to_pixels(window, 4.0))
                        .bg(pal.accent)
                        .border(line)
                        .border_color(self.ground()),
                )
            })
            .into_any_element()
    }

    /// The place's name in the corner, which goes there.
    fn owner_tag(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (about, title) = self.place.clone()?;
        let pal = self.pal;
        Some(
            div()
                .id("board-owner")
                .block_mouse_except_scroll()
                .absolute()
                .left(theme::r(16.0))
                .top(theme::r(14.0))
                .px(theme::r(12.0))
                .py(theme::r(5.0))
                .rounded(theme::r_ctl())
                .bg(pal.bar)
                .border_1()
                .border_color(pal.line)
                .cursor_pointer()
                .text_token(theme::BODY_MEDIUM)
                .text_color(pal.text)
                .child(title)
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(BoardEvent::Place(about.clone()));
                }))
                .into_any_element(),
        )
    }

    /// The bar that floats at the foot: how far in you are, and fit.
    fn dock(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        let zoom = format!("{}%", (self.view.z * 100.0).round());
        let waiting = self.board.as_ref().map_or(0, |b| b.tray.len());
        div()
            .absolute()
            .bottom(theme::r(18.0))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                float_panel(pal, window)
                    .id("board-dock")
                    .block_mouse_except_scroll()
                    .p(theme::r(5.0))
                    .flex()
                    .items_center()
                    .gap(theme::r(3.0))
                    .children(Tool::ALL.iter().map(|(tool, name, key, icon)| {
                        let tool = *tool;
                        let on = self.tool == tool;
                        let (name, key) = (*name, *key);
                        div()
                            .id(SharedString::from(format!("board-tool-{name}")))
                            .size(theme::ctl_height())
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme::r_ctl())
                            .cursor_pointer()
                            .bg(if on {
                                pal.accent.opacity(0.18)
                            } else {
                                pal.surface_hi.opacity(0.0)
                            })
                            .hover(|s| s.bg(pal.surface_hi))
                            .child(
                                svg()
                                    .path(*icon)
                                    .size(theme::icon_small())
                                    .text_color(if on { pal.text } else { pal.muted }),
                            )
                            .tooltip(move |_, cx| {
                                crate::components::tooltip_view(name, Some(key), pal, cx)
                            })
                            .on_click(cx.listener(move |this, _, _, cx| this.pick_tool(tool, cx)))
                    }))
                    .child(
                        div()
                            .w(theme::hairline(window))
                            .h(theme::r(20.0))
                            .mx(theme::r(5.0))
                            .bg(pal.line_strong),
                    )
                    .when(waiting > 0, |el| {
                        el.child(
                            Button::new("board-tray", format!("To place {waiting}"), pal)
                                .kind(ButtonKind::Quiet)
                                .icon(assets::TRAY)
                                .selected(self.tray_open)
                                .tooltip("Things not on the board yet", None)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tray_open = !this.tray_open;
                                    this.shelves.open &= !this.tray_open;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new("board-shelves", "References", pal)
                            .kind(ButtonKind::Quiet)
                            .icon(assets::SAVED)
                            .selected(self.shelves.open)
                            .tooltip("Drag pictures on from the side", None)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_shelves(cx))),
                    )
                    // One width for every zoom, so the bar doesn't change size as you zoom.
                    .child(
                        div().w(theme::r(64.0)).flex().justify_center().child(
                            Button::new("board-fit", zoom, pal)
                                .kind(ButtonKind::Quiet)
                                .tooltip("Show everything", Some("0"))
                                .on_click(cx.listener(|this, _, window, cx| this.fit(window, cx))),
                        ),
                    ),
            )
            .into_any_element()
    }
}

impl BoardView {
    /// The words being written, in place, at the size they'll have.
    fn pen_element(&self, k: f32, window: &Window) -> Option<AnyElement> {
        let pen = self.pen.as_ref()?;
        let pal = self.pal;
        let to_screen = |p: (f32, f32)| (p.0 * k + self.view.x, p.1 * k + self.view.y);
        let b = self.board.as_ref();
        let mut size = unit::TEXT;
        let mut least = 9.0;
        let mut bold = false;
        let mut boxed = false;
        let mut font = theme::SANS;
        let mut centred = false;
        let mut colour = pal.text;
        let (x, y, w) = match &pen.what {
            Writing::New { x, y, w } => {
                let ink = self.next_for(Tool::Text);
                size = ink.size.units();
                font = ink::family(ink.font);
                colour = ink::ink_colour(&ink, &pal);
                let (sx, sy) = to_screen((*x, *y));
                (sx, sy, w.unwrap_or(240.0) * k)
            }
            Writing::Node(id) => {
                let n = b?.node(id)?;
                if n.kind == NodeKind::Arrow {
                    let (a, z) = self.arrow_ends(n, window)?;
                    let (mx, my) = to_screen(((a.0 + z.0) / 2.0, (a.1 + z.1) / 2.0));
                    boxed = true;
                    (mx - 120.0 * k, my - 12.0 * k, 240.0 * k)
                } else {
                    let r = self.screen(self.rect(n, window), window);
                    match n.kind {
                        NodeKind::Frame => {
                            bold = true;
                            size = n.ink.size.units();
                            let (x, y, px) = self.name_at(n, r, k);
                            least = px;
                            (x, y, (r.w - (x - r.x) * 2.0).max(80.0))
                        }
                        NodeKind::Box | NodeKind::Circle | NodeKind::Diamond => {
                            size = n.ink.size.units();
                            font = ink::family(n.ink.font);
                            colour = ink::ink_colour(&n.ink, &pal);
                            centred = true;
                            (
                                r.x + 12.0 * k,
                                r.y + r.h / 2.0 - size * 0.7 * k,
                                (r.w - 24.0 * k).max(60.0),
                            )
                        }
                        _ => {
                            size = n.ink.size.units();
                            font = ink::family(n.ink.font);
                            colour = ink::ink_colour(&n.ink, &pal);
                            (r.x, r.y, r.w)
                        }
                    }
                }
            }
            Writing::Edge(id) => {
                let e = b?.edges.iter().find(|e| e.id == *id)?;
                let c = self.curve(&e.from, &e.to, window)?.map(to_screen);
                let (mx, my) = bezier(&c, 0.5);
                boxed = true;
                (mx - 120.0 * k, my - 12.0 * k, 240.0 * k)
            }
        };
        let line = if font == theme::SANS && size == unit::TEXT {
            1.4
        } else {
            unit::LINE_HEIGHT
        };
        Some(
            div()
                .absolute()
                .left(px(x - 4.0))
                .top(px(y - 3.0))
                .w(px(w + 8.0))
                .px(px(4.0))
                .py(px(2.0))
                .rounded(px(6.0))
                .border(px(1.0))
                .border_color(pal.accent.opacity(0.7))
                .when(boxed, |el| el.bg(self.ground()))
                .child(
                    Input::new(&pen.input)
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .p_0()
                        .font_family(font)
                        .text_size(px((size * k).max(least)))
                        .line_height(px((size * line * k).max(least * 1.35)))
                        .when(bold, |el| el.font_weight(FontWeight::SEMIBOLD))
                        .when(centred, |el| el.text_center())
                        .text_color(colour),
                )
                .into_any_element(),
        )
    }

    /// The selection's box on screen: what the bar under it hangs from.
    fn selection_box(&self, window: &Window) -> Option<Rect> {
        let b = self.board.as_ref()?;
        let to_screen = |p: (f32, f32)| {
            let k = self.k(window);
            (p.0 * k + self.view.x, p.1 * k + self.view.y)
        };
        let mut pts: Vec<(f32, f32)> = Vec::new();
        if let Some(e) = self
            .edge
            .as_ref()
            .and_then(|e| b.edges.iter().find(|x| x.id == *e))
        {
            let c = self.curve(&e.from, &e.to, window)?;
            pts.extend((0..=8).map(|i| to_screen(bezier(&c, i as f32 / 8.0))));
        }
        if let Some(c) = &self.cropping {
            let r = self.screen(c.part, window);
            return Some(r);
        }
        for n in b.nodes.iter().filter(|n| self.sel.contains(&n.id)) {
            if n.kind == NodeKind::Arrow {
                if let Some((a, z)) = self.arrow_ends(n, window) {
                    pts.push(to_screen(a));
                    pts.push(to_screen(z));
                }
                continue;
            }
            let r = self.screen(self.rect(n, window), window);
            pts.push((r.x, r.y));
            pts.push((r.x + r.w, r.y + r.h));
        }
        let first = *pts.first()?;
        let (x0, y0, x1, y1) = pts
            .iter()
            .fold((first.0, first.1, first.0, first.1), |a, p| {
                (a.0.min(p.0), a.1.min(p.1), a.2.max(p.0), a.3.max(p.1))
            });
        Some(Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        })
    }

    /// The small bar under what's selected, with only what fits it.
    fn ctx_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let acts = self.acts();
        if acts.is_empty() {
            return None;
        }
        let pal = self.pal;
        let sel = self.selection_box(window)?;
        let size = self.last?.size;
        let (bw, bh) = (f32::from(size.width), f32::from(size.height));
        let unit = unit_px(window);
        // About how wide it is: each button's words and padding.
        let wide = acts
            .iter()
            .map(|(_, l)| l.chars().count() as f32 * 7.4 + 34.0)
            .sum::<f32>()
            * unit
            + 12.0;
        let high = 42.0 * unit;
        let (floor, ceil) = (bh - 78.0 * unit, 12.0);
        let mut top = sel.y + sel.h + 14.0;
        if top + high > floor {
            top = sel.y - high - 14.0;
        }
        if top < ceil {
            top = (floor - high).max(ceil);
        }
        let mid = (sel.x + sel.w / 2.0).clamp(
            12.0 + wide / 2.0,
            (bw - 12.0 - wide / 2.0).max(12.0 + wide / 2.0),
        );
        Some(
            div()
                .absolute()
                .left(px(mid - 400.0))
                .top(px(top))
                .w(px(800.0))
                .flex()
                .justify_center()
                .child(
                    float_panel(pal, window)
                        .id("board-ctx")
                        .block_mouse_except_scroll()
                        .p(theme::r(4.0))
                        .flex()
                        .items_center()
                        .gap(theme::r(2.0))
                        .children(acts.into_iter().enumerate().map(|(i, (act, label))| {
                            Button::new(
                                gpui::ElementId::NamedInteger("board-act".into(), i as u64),
                                label,
                                pal,
                            )
                            .kind(ButtonKind::Quiet)
                            .on_click(
                                cx.listener(move |this, _, window, cx| this.act(act, window, cx)),
                            )
                        })),
                )
                .into_any_element(),
        )
    }

    /// To place: what agents added, waiting for you to put it on the board.
    fn tray_panel(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let b = self.board.as_ref()?;
        if !self.tray_open || b.tray.is_empty() {
            return None;
        }
        let pal = self.pal;
        let rows = b.tray.iter().map(|t| {
            let thing = self.things.get(&t.item.to_ascii_uppercase());
            let title = thing.map_or_else(|| t.item.clone(), |x| x.title.clone());
            let picture = thing
                .and_then(|x| x.path.as_ref())
                .and_then(|p| self.copies.get(p))
                .and_then(|c| c.small.clone().or_else(|| c.mid.clone()));
            let item = t.item.clone();
            div()
                .id(SharedString::from(format!("board-tray-{}", t.item)))
                .flex()
                .flex_col()
                .gap(theme::r(5.0))
                .cursor_pointer()
                .when_some(picture, |el, p| {
                    el.child(
                        crate::pictures::show(p)
                            .w_full()
                            .h(theme::r(104.0))
                            .rounded(theme::r(8.0))
                            .object_fit(ObjectFit::Cover),
                    )
                })
                .child(
                    div()
                        .px(theme::r(3.0))
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .truncate()
                        .child(title),
                )
                // Press to drag it onto the board; a click alone finds it a free spot.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.drag = Some(Drag::Tray {
                            item: item.clone(),
                            from: ev.position,
                            far: false,
                            shelf: false,
                        });
                        cx.notify();
                    }),
                )
        });
        let rows: Vec<_> = rows.collect();
        let close =
            crate::components::icon_button("board-tray-close", assets::CLOSE, pal, window, cx)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tray_open = false;
                    cx.notify();
                }));
        Some(
            float_panel(pal, window)
                .id("board-tray")
                .occlude()
                .absolute()
                .right(theme::r(14.0))
                .top(theme::r(14.0))
                .w(theme::r(TRAY_PX))
                .max_h(gpui::relative(0.8))
                .p(theme::r(10.0))
                .flex()
                .flex_col()
                .gap(theme::r(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .pl(theme::r(4.0))
                        .text_token(theme::BODY_MEDIUM)
                        .text_color(pal.text)
                        .child(div().flex_1().child("To place"))
                        .child(close),
                )
                .child(
                    div()
                        .id("board-tray-list")
                        .flex()
                        .flex_col()
                        .gap(theme::r(10.0))
                        .overflow_y_scroll()
                        .children(rows),
                )
                .into_any_element(),
        )
    }
}

/// How wide To place is, in design px.
const TRAY_PX: f32 = 184.0;

/// Beside a picture opened from a board: its name, your words and where it belongs.
pub fn picture_panel(
    pal: Palette,
    title: String,
    words: String,
    about: Option<String>,
    window: &Window,
) -> AnyElement {
    float_panel(pal, window)
        .id("board-picture-panel")
        .occlude()
        .w(theme::r(theme::VIEWER_PANEL_PX))
        .p(theme::r(22.0))
        .flex()
        .flex_col()
        .gap(theme::r(10.0))
        .on_click(|_, _, cx| cx.stop_propagation())
        .when(!words.is_empty(), |el| {
            el.child(
                div()
                    .text_token(theme::QUOTE)
                    .text_color(pal.text)
                    .child(format!("“{words}”")),
            )
        })
        .child(
            div()
                .text_token(theme::BODY_MEDIUM)
                .text_color(pal.text)
                .child(title),
        )
        .when_some(about, |el, about| {
            el.child(
                div()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(about),
            )
        })
        .into_any_element()
}

/// Screen units to one of a picture's pixels when it fills `node` and is cut to it.
fn cover_scale(node: Rect, (iw, ih): (u32, u32), crop: Option<inline_core::Crop>) -> f32 {
    let [_, _, w, _] = arrange::part_shown(
        crop,
        (iw.max(1) as f32, ih.max(1) as f32),
        node.w / node.h.max(1.0),
    );
    node.w / (w * iw.max(1) as f32).max(1.0)
}

/// A board point over a picture node, in the picture's own pixels, as it's drawn: filling
/// the node and cut to it.
fn on_picture(
    node: Rect,
    (iw, ih): (u32, u32),
    crop: Option<inline_core::Crop>,
    p: (f32, f32),
) -> (f32, f32) {
    let s = cover_scale(node, (iw, ih), crop);
    let [x, y, ..] = arrange::part_shown(
        crop,
        (iw.max(1) as f32, ih.max(1) as f32),
        node.w / node.h.max(1.0),
    );
    let ox = node.x - x * iw as f32 * s;
    let oy = node.y - y * ih as f32 * s;
    (
        ((p.0 - ox) / s).clamp(0.0, iw as f32),
        ((p.1 - oy) / s).clamp(0.0, ih as f32),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Another writer's edit that lands after our save wrote, but before the app heard back
    /// from it, still shows: the vault's notice came while the save was out, so the board is
    /// read again instead of showing only the copy our save returned.
    #[gpui::test]
    fn an_edit_landing_during_our_save_still_shows(cx: &mut gpui::TestAppContext) {
        let tmp = tempfile::tempdir().unwrap();
        let user = Vault::open(tmp.path()).unwrap().with_agent("app");
        let agent = Vault::open(tmp.path()).unwrap().with_agent("claude-code");
        user.new_board("Shared", None, Some(true)).unwrap();
        // A shared picture for the agent to add: agents' additions wait in To place.
        let png = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/pictures/shot.png"
        ))
        .unwrap();
        let theirs = user
            .save_item(inline_core::NewSaved {
                title: Some("Theirs".into()),
                image: Some(ImageInput::Bytes(png)),
                share: Some(true),
                ..Default::default()
            })
            .unwrap()
            .id;
        let view = cx.update(|cx| {
            cx.new(|cx| BoardView::new(user.clone(), "shared".into(), Palette::night(), cx))
        });
        cx.run_until_parked();
        view.update(cx, |b, cx| b.reload(cx));

        // Our save is out: it writes, and before the app hears back, the agent writes too.
        view.update(cx, |b, _| b.writing = true);
        let ours = user.edit_board(
            "shared",
            vec![BoardEdit::Add(
                NewNode::new(What::Text("mine".into())).at(0.0, 0.0),
            )],
        );
        agent
            .edit_board(
                "shared",
                vec![BoardEdit::Add(NewNode::new(What::Item(theirs)))],
            )
            .unwrap();
        // The vault says something changed while our save is still out.
        view.update(cx, |b, cx| b.reload(cx));
        // Our save comes back, with the board as it was when we wrote.
        view.update(cx, |b, cx| {
            b.writing = false;
            b.saved_job(ours, Keep::Undo, false, cx);
            b.pump(cx);
        });
        cx.run_until_parked();

        view.read_with(cx, |b, _| {
            let board = b.board.as_ref().expect("the board is open");
            assert!(
                board.nodes.iter().any(|n| n.text == "mine"),
                "our edit shows"
            );
            assert_eq!(board.tray.len(), 1, "the agent's edit shows, in To place");
            assert!(!b.stale, "nothing is left waiting to be read");
        });
    }

    /// A pick in the panel restyles what's selected, with its own undo, and becomes how the
    /// next shape starts, kept with the board.
    #[gpui::test]
    fn a_pick_styles_the_selection_and_the_next_shape(cx: &mut gpui::TestAppContext) {
        let tmp = tempfile::tempdir().unwrap();
        let user = Vault::open(tmp.path()).unwrap().with_agent("app");
        user.new_board("Sketch", None, None).unwrap();
        let id = user
            .edit_board(
                "sketch",
                vec![BoardEdit::Add(
                    NewNode::new(What::Box("A".into())).at(0.0, 0.0),
                )],
            )
            .unwrap()
            .ids[0]
            .clone()
            .unwrap();
        let view = cx.update(|cx| {
            cx.new(|cx| BoardView::new(user.clone(), "sketch".into(), Palette::night(), cx))
        });
        cx.run_until_parked();
        view.update(cx, |b, cx| {
            b.sel = vec![id.clone()];
            b.pick(ink::Pick::Color(Some("1".into())), cx);
            b.pick(ink::Pick::Bg(Some("5".into())), cx);
        });
        cx.run_until_parked();
        let board = user.find_board("sketch").unwrap();
        let n = board.node(&id).unwrap();
        assert_eq!(n.ink.color.as_deref(), Some("1"));
        assert_eq!(n.ink.bg.as_deref(), Some("5"));
        assert_eq!(
            board.next.bg.as_deref(),
            Some("5"),
            "the next shape starts the same"
        );
        view.read_with(cx, |b, _| {
            assert_eq!(b.next_for(Tool::Diamond).color.as_deref(), Some("1"));
            assert!(!b.next_for(Tool::Line).head, "a line has no head");
        });
        // Ctrl+Z takes the fill back off, then the colour.
        view.update(cx, |b, cx| b.undo(cx));
        cx.run_until_parked();
        let n = user
            .find_board("sketch")
            .unwrap()
            .node(&id)
            .cloned()
            .unwrap();
        assert_eq!(n.ink.bg, None);
        assert_eq!(n.ink.color.as_deref(), Some("1"));
    }

    #[test]
    fn a_mark_lands_where_the_picture_shows_under_the_pointer() {
        // A wide picture in a square node is cut at its sides.
        let node = r(100.0, 100.0, 200.0, 200.0);
        let pic = (400, 200);
        assert_eq!(on_picture(node, pic, None, (200.0, 200.0)), (200.0, 100.0));
        // The node's left edge is a quarter of the way into the picture.
        assert_eq!(on_picture(node, pic, None, (100.0, 100.0)), (100.0, 0.0));
        // Past the picture, it stops at its edge.
        assert_eq!(on_picture(node, pic, None, (0.0, 400.0)), (0.0, 200.0));
        // Only its right half shows, so the middle of the node is three quarters across.
        let square = r(100.0, 100.0, 200.0, 200.0);
        let half = Some([0.5, 0.0, 0.5, 1.0]);
        assert_eq!(
            on_picture(square, (400, 200), half, (200.0, 200.0)),
            (300.0, 100.0)
        );
    }

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn arrows_leave_level_when_things_sit_side_by_side() {
        let a = r(0.0, 0.0, 100.0, 100.0);
        let b = r(300.0, 20.0, 100.0, 100.0);
        assert_eq!(edge_point(a, b, 10.0), (110.0, 60.0));
        assert_eq!(edge_point(b, a, 12.0), (288.0, 60.0));
        let c = edge_curve(a, b);
        assert_eq!(c[0].1, c[1].1, "a level start");
    }

    #[test]
    fn fit_shows_everything_and_never_zooms_past_115() {
        let v = fit(r(0.0, 0.0, 2000.0, 1000.0), 1000.0, 800.0, 1.0);
        assert!(v.z < 1.0);
        let k = v.z;
        assert!(v.x >= 47.0 && v.x + 2000.0 * k <= 1000.0 - 47.0);
        let tiny = fit(r(0.0, 0.0, 10.0, 10.0), 1000.0, 800.0, 1.0);
        assert_eq!(tiny.z, 1.15);
    }

    #[test]
    fn pictures_load_at_the_size_shown() {
        assert_eq!(tier_for(120.0), Tier::Small);
        assert_eq!(tier_for(500.0), Tier::Mid);
        assert_eq!(tier_for(1400.0), Tier::Full);
    }

    #[test]
    fn a_point_near_a_line_is_on_it() {
        assert!(segment_distance((5.0, 1.0), (0.0, 0.0), (10.0, 0.0)) <= 1.0);
        assert!(segment_distance((20.0, 0.0), (0.0, 0.0), (10.0, 0.0)) >= 10.0);
    }
}
