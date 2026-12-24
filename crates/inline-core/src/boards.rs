//! Boards: `boards/<slug>.canvas`, in JSON Canvas 1.0 (https://jsoncanvas.org/spec/1.0/).
//!
//! A board holds ids and positions, never copies: a picture on a board is a `file` node with
//! its path and `inline.item`, its id, so it's found again after a move. Inline's own facts
//! live under one key, `inline`, on the board, a node or an edge. Keys Inline doesn't know
//! survive every write, because edits change the parsed JSON in place.
//!
//! Every change is a small edit on item ids ([`BoardEdit`]), made under the vault lock on a
//! fresh read of the file, so two writers editing different things both keep their work.
//! Who may do what lives here: an agent adds to the tray (To place) or to a frame it made,
//! and never moves, changes or removes what the user placed.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::notes::{NOTES_DIR, Note, SavedKind};
use crate::ops::ImageInput;
use crate::store::{Change, sha256_hex};
use crate::util::{new_id, now_rfc3339, one_line, slug, truncate};
use crate::{Error, NewSaved, Result, Target, Vault};

pub const BOARDS_DIR: &str = "boards";
const EXT: &str = "canvas";

/// The user, the app, `inl` without `--agent` and SEED.md; everyone else is an agent.
fn is_user(agent: &str) -> bool {
    crate::declined::is_the_user(agent)
}

pub(crate) fn caller_is_user_named(agent: &str) -> bool {
    is_user(agent)
}

/// What a node on a board is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeKind {
    Picture,
    Gif,
    Video,
    Note,
    Website,
    /// Any other file in the vault.
    File,
    Text,
    Frame,
    Box,
    Circle,
    /// An arrow with at least one loose end, kept as a node because a JSON Canvas edge
    /// must name a node at both ends. Without a head it's a line.
    Arrow,
    Diamond,
    /// A pen stroke.
    Drawing,
}

impl NodeKind {
    pub fn word(self) -> &'static str {
        match self {
            NodeKind::Picture => "Picture",
            NodeKind::Gif => "GIF",
            NodeKind::Video => "Video",
            NodeKind::Note => "Note",
            NodeKind::Website => "Website",
            NodeKind::File => "File",
            NodeKind::Text => "Text",
            NodeKind::Frame => "Frame",
            NodeKind::Box => "Box",
            NodeKind::Circle => "Circle",
            NodeKind::Arrow => "Arrow",
            NodeKind::Diamond => "Diamond",
            NodeKind::Drawing => "Drawing",
        }
    }
    /// Shown as a picture: pictures, GIFs and videos.
    pub fn is_media(self) -> bool {
        matches!(self, NodeKind::Picture | NodeKind::Gif | NodeKind::Video)
    }
    /// Has words you write on it: text, shapes, a frame's name and an arrow's words.
    pub fn takes_words(self) -> bool {
        matches!(
            self,
            NodeKind::Text
                | NodeKind::Box
                | NodeKind::Circle
                | NodeKind::Diamond
                | NodeKind::Frame
                | NodeKind::Arrow
        )
    }
    /// Drawn by hand, with ink: shapes, arrows and pen strokes.
    pub fn is_drawn(self) -> bool {
        matches!(
            self,
            NodeKind::Box
                | NodeKind::Circle
                | NodeKind::Diamond
                | NodeKind::Arrow
                | NodeKind::Drawing
        )
    }
}

/// A shape's fill, as in Excalidraw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Fill {
    #[default]
    None,
    /// Pencil lines at a slant.
    Hachure,
    /// Pencil lines both ways.
    Cross,
    Solid,
}

/// How thick a stroke is: thin, bold or extra bold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Width {
    #[default]
    Thin,
    Bold,
    Extra,
}

impl Width {
    /// The stroke's width in board units.
    pub fn units(self) -> f32 {
        match self {
            Width::Thin => 1.0,
            Width::Bold => 2.0,
            Width::Extra => 4.0,
        }
    }
}

/// A stroke's style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Dash {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

/// The board's fonts: Excalifont (hand-drawn), Nunito, Comic Shanns for code, and Geist,
/// the app's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Font {
    #[default]
    Hand,
    Normal,
    Code,
    Sans,
}

/// How large words are: S, M, L, XL, or any number of board units. The four names stay in
/// the file, so an Inline from before the numbers reads them; it reads a number as M.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextSize {
    S,
    #[default]
    M,
    L,
    Xl,
    /// Never one of the four above: [`TextSize::of`] gives those their names.
    Units(u16),
}

impl TextSize {
    /// The smallest and the largest words can be, in board units.
    pub const LEAST: u16 = 6;
    pub const MOST: u16 = 4000;
    /// A frame's name, unless you give it a size.
    pub const FRAME: TextSize = TextSize::Units(17);

    /// The words' size in board units; the names are Excalidraw's 16, 20, 28 and 36.
    pub fn units(self) -> f32 {
        match self {
            TextSize::S => 16.0,
            TextSize::M => 20.0,
            TextSize::L => 28.0,
            TextSize::Xl => 36.0,
            TextSize::Units(n) => n as f32,
        }
    }

    /// The size nearest to so many board units, by its name where it has one.
    pub fn of(units: f32) -> TextSize {
        let n = if units.is_finite() { units } else { 20.0 };
        match (n.round()).clamp(Self::LEAST as f32, Self::MOST as f32) as u16 {
            16 => TextSize::S,
            20 => TextSize::M,
            28 => TextSize::L,
            36 => TextSize::Xl,
            n => TextSize::Units(n),
        }
    }

    /// A size as someone writes it: `s`, `m`, `l`, `xl` or a number.
    pub fn parse(s: &str) -> Option<TextSize> {
        match s.trim().to_ascii_lowercase().as_str() {
            "s" => Some(TextSize::S),
            "m" => Some(TextSize::M),
            "l" => Some(TextSize::L),
            "xl" => Some(TextSize::Xl),
            n => n
                .parse::<f32>()
                .ok()
                .filter(|n| n.is_finite() && *n > 0.0)
                .map(TextSize::of),
        }
    }

    /// The next size up or down: a tenth, and at least one unit.
    pub fn step(self, up: bool) -> TextSize {
        let n = self.units();
        let by = (n * 0.1).round().max(1.0);
        TextSize::of(if up { n + by } else { n - by })
    }

    fn json(self) -> Value {
        match self {
            TextSize::S => json!("s"),
            TextSize::M => json!("m"),
            TextSize::L => json!("l"),
            TextSize::Xl => json!("xl"),
            TextSize::Units(n) => json!(n),
        }
    }

    fn from_json(v: &Value) -> Option<TextSize> {
        match v {
            Value::String(s) => TextSize::parse(s),
            Value::Number(n) => n
                .as_f64()
                .filter(|n| *n > 0.0)
                .map(|n| TextSize::of(n as f32)),
            _ => None,
        }
    }
}

impl Serialize for TextSize {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        self.json().serialize(s)
    }
}

/// Which side words keep to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// How a shape, a line or words are drawn, as in Excalidraw. In the file the stroke colour
/// is the node's own JSON Canvas `color`, the size is `inline.size`, an edge without a head
/// is JSON Canvas's `toEnd: "none"`, and the rest sits under `inline.ink`, each only when
/// it isn't the default.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Ink {
    /// The stroke's and the words' colour: "1" to "6" or `#rrggbb`. None is the board's ink.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// The fill's colour, the same way. None is no fill.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    pub fill: Fill,
    pub width: Width,
    pub dash: Dash,
    /// Sloppiness: 0 architect, 1 artist, 2 cartoonist.
    pub rough: u8,
    /// Round corners on boxes and diamonds.
    pub round: bool,
    pub font: Font,
    pub size: TextSize,
    pub align: Align,
    /// A line or arrow ends in a head.
    pub head: bool,
    /// A pen stroke is a highlighter's: wide, and you see through it.
    pub highlight: bool,
}

impl Default for Ink {
    fn default() -> Self {
        Ink {
            color: None,
            bg: None,
            fill: Fill::Hachure,
            width: Width::Thin,
            dash: Dash::Solid,
            rough: 1,
            round: true,
            font: Font::Hand,
            size: TextSize::M,
            align: Align::Left,
            head: true,
            highlight: false,
        }
    }
}

impl Ink {
    /// Excalidraw's start for a new board: artist sloppiness, a thin stroke, no fill colour.
    pub fn is_default(&self) -> bool {
        *self == Ink::default()
    }

    fn read(o: &Map<String, Value>, edge: bool) -> Ink {
        let mut ink = Ink {
            color: str_of(o, "color"),
            ..Ink::default()
        };
        if edge {
            ink.head = str_of(o, "toEnd").as_deref() != Some("none");
        } else {
            ink.size = inline_of(o)
                .and_then(|i| i.get("size"))
                .and_then(TextSize::from_json)
                .unwrap_or(usual_size(o));
        }
        let Some(i) = inline_of(o)
            .and_then(|i| i.get("ink"))
            .and_then(Value::as_object)
        else {
            return ink;
        };
        let word = |k: &str| i.get(k).and_then(Value::as_str);
        ink.bg = word("bg").map(str::to_owned);
        ink.fill = match word("fill") {
            Some("none") => Fill::None,
            Some("cross") => Fill::Cross,
            Some("solid") => Fill::Solid,
            _ => Fill::Hachure,
        };
        ink.width = match word("width") {
            Some("bold") => Width::Bold,
            Some("extra") => Width::Extra,
            _ => Width::Thin,
        };
        ink.dash = match word("dash") {
            Some("dashed") => Dash::Dashed,
            Some("dotted") => Dash::Dotted,
            _ => Dash::Solid,
        };
        ink.rough = i
            .get("rough")
            .and_then(Value::as_u64)
            .map_or(1, |r| r.min(2) as u8);
        ink.round = i.get("round").and_then(Value::as_bool).unwrap_or(true);
        ink.font = match word("font") {
            Some("normal") => Font::Normal,
            Some("code") => Font::Code,
            Some("sans") => Font::Sans,
            _ => Font::Hand,
        };
        ink.align = match word("align") {
            Some("center") => Align::Center,
            Some("right") => Align::Right,
            _ => Align::Left,
        };
        if !edge {
            ink.head = i.get("head").and_then(Value::as_bool).unwrap_or(true);
            ink.highlight = i.get("highlight").and_then(Value::as_bool) == Some(true);
        }
        ink
    }

    fn write(&self, o: &mut Map<String, Value>, edge: bool) {
        match &self.color {
            Some(c) => {
                o.insert("color".into(), json!(c));
            }
            None => {
                o.remove("color");
            }
        }
        let d = Ink::default();
        let mut i = Map::new();
        fn word<T: Serialize>(v: &T) -> Value {
            serde_json::to_value(v).unwrap_or(Value::Null)
        }
        if let Some(bg) = &self.bg {
            i.insert("bg".into(), json!(bg));
        }
        if self.fill != d.fill {
            i.insert("fill".into(), word(&self.fill));
        }
        if self.width != d.width {
            i.insert("width".into(), word(&self.width));
        }
        if self.dash != d.dash {
            i.insert("dash".into(), word(&self.dash));
        }
        if self.rough != d.rough {
            i.insert("rough".into(), json!(self.rough.min(2)));
        }
        if self.round != d.round {
            i.insert("round".into(), json!(self.round));
        }
        if self.font != d.font {
            i.insert("font".into(), word(&self.font));
        }
        if self.align != d.align {
            i.insert("align".into(), word(&self.align));
        }
        if edge {
            if self.head {
                o.remove("toEnd");
            } else {
                o.insert("toEnd".into(), json!("none"));
            }
        } else {
            if !self.head {
                i.insert("head".into(), json!(false));
            }
            if self.highlight {
                i.insert("highlight".into(), json!(true));
            }
            let size = (self.size != usual_size(o)).then(|| self.size.json());
            set_inline(o, "size", size);
        }
        set_inline(o, "ink", (!i.is_empty()).then_some(Value::Object(i)));
    }
}

/// The size words have when the file doesn't say: a frame's name is smaller than text.
fn usual_size(o: &Map<String, Value>) -> TextSize {
    if o.get("type").and_then(Value::as_str) == Some("group") {
        TextSize::FRAME
    } else {
        TextSize::M
    }
}

/// The part of a picture a node shows: left, top, width and height, as parts of the whole
/// picture from 0 to 1. The picture itself stays as it is.
pub type Crop = [f32; 4];

fn crop_json(c: &Crop) -> Value {
    Value::Array(
        c.iter()
            .map(|v| json!(((*v as f64) * 10_000.0).round() / 10_000.0))
            .collect(),
    )
}

/// A crop that's a real part of the picture, or None: nothing, everything and nonsense
/// all show the whole of it.
fn sound_crop(c: Crop) -> Option<Crop> {
    if c.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let (x, y) = (c[0].clamp(0.0, 0.99), c[1].clamp(0.0, 0.99));
    let (w, h) = (c[2].min(1.0 - x), c[3].min(1.0 - y));
    let whole = x < 0.001 && y < 0.001 && w > 0.999 && h > 0.999;
    (w >= 0.01 && h >= 0.01 && !whole).then_some([x, y, w, h])
}

fn read_crop(o: &Map<String, Value>) -> Option<Crop> {
    let a = inline_of(o)?.get("crop")?.as_array()?;
    let v: Vec<f32> = a
        .iter()
        .filter_map(Value::as_f64)
        .map(|v| v as f32)
        .collect();
    sound_crop(v.try_into().ok()?)
}

/// A pen stroke's points, relative to its node's corner, in board units: kept as a flat
/// list `[x0, y0, x1, y1, …]` with one decimal.
fn points_json(points: &[(f32, f32)]) -> Value {
    let r = |v: f32| ((v * 10.0).round() / 10.0) as f64;
    Value::Array(
        points
            .iter()
            .flat_map(|&(x, y)| [json!(r(x)), json!(r(y))])
            .collect(),
    )
}

fn read_points(o: &Map<String, Value>) -> Vec<(f32, f32)> {
    let Some(list) = inline_of(o)
        .and_then(|i| i.get("points"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    list.as_chunks::<2>()
        .0
        .iter()
        .filter_map(|[x, y]| {
            let near = |v: &Value| Some(v.as_f64()?.clamp(-FAR as f64, FAR as f64) as f32);
            Some((near(x)?, near(y)?))
        })
        .collect()
}

/// Where an arrow ends: on a node, or at a point on the board.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum End {
    Node(String),
    Point(i64, i64),
}

impl End {
    fn to_json(&self) -> Value {
        match self {
            End::Node(id) => json!(id),
            End::Point(x, y) => json!([x, y]),
        }
    }
    fn from_json(v: &Value) -> Option<End> {
        match v {
            Value::String(s) => Some(End::Node(s.clone())),
            Value::Array(a) if a.len() == 2 => Some(End::Point(num(a.first()?)?, num(a.get(1)?)?)),
            _ => None,
        }
    }
    pub fn node(&self) -> Option<&str> {
        match self {
            End::Node(id) => Some(id),
            End::Point(..) => None,
        }
    }
}

/// One node, read from the file.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardNode {
    pub id: String,
    pub kind: NodeKind,
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
    /// A text's words, a shape's or a loose arrow's words, or a frame's name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The Inline item it shows, by id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// Its file, relative to the vault.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The agent that added it. None when the user did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// The preview it shows: its newest version, so a new version takes the old
    /// one's place. `file` is that version's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    /// A frame any agent may put things in, as on a project's own board.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    /// A JSON Canvas colour: "1" to "6" or `#rrggbb`. "1" is red.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Text shown large.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub big: bool,
    /// A loose arrow's two ends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends: Option<(End, End)>,
    /// How it's drawn.
    #[serde(skip_serializing_if = "Ink::is_default")]
    pub ink: Ink,
    /// A pen stroke's points, relative to the node's corner. Agents don't get them.
    #[serde(skip)]
    pub points: Vec<(f32, f32)>,
    /// Stays where it is until you unlock it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// The part of its picture it shows. None is all of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crop: Option<Crop>,
}

impl BoardNode {
    pub fn right(&self) -> i64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i64 {
        self.y + self.h
    }
    /// True when `o` sits wholly inside this node, with a little slack.
    pub fn holds(&self, o: &BoardNode) -> bool {
        o.id != self.id
            && o.x >= self.x - 4
            && o.y >= self.y - 4
            && o.right() <= self.right() + 4
            && o.bottom() <= self.bottom() + 4
    }
    pub fn overlaps(&self, x: i64, y: i64, w: i64, h: i64) -> bool {
        self.x < x + w && x < self.right() && self.y < y + h && y < self.bottom()
    }
}

/// An arrow between two nodes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardEdge {
    pub id: String,
    pub from: String,
    pub to: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// How it's drawn.
    #[serde(skip_serializing_if = "Ink::is_default")]
    pub ink: Ink,
}

/// Something an agent added that waits in To place until the user puts it on the board.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrayEntry {
    pub item: String,
    pub by: String,
    pub at: String,
}

/// A board as read from its file.
#[derive(Debug, Clone, Serialize)]
pub struct Board {
    /// The file name without `.canvas`.
    pub slug: String,
    /// `boards/<slug>.canvas`.
    pub rel: String,
    pub id: String,
    pub title: String,
    /// `profile:<name>` or `project:<name>`, for a board that belongs to a place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// One more board for that place, besides the one its pictures are sent to.
    #[serde(skip)]
    pub beside: bool,
    /// Agents may read it and add to it.
    pub shared: bool,
    /// Lowest first: the order of `nodes` is the stacking order.
    pub nodes: Vec<BoardNode>,
    pub edges: Vec<BoardEdge>,
    pub tray: Vec<TrayEntry>,
    /// A place's board: every picture of the place it has been given, laid out or sent to
    /// To place, so one the user takes off doesn't come back. The app's, not agents'.
    #[serde(skip)]
    pub seen: Vec<String>,
    /// How the next shape, line or words start: what the user picked last. The app's.
    #[serde(skip)]
    pub next: Ink,
    #[serde(skip)]
    pub modified: Option<SystemTime>,
}

impl BoardSummary {
    /// Whether it's the board this place's pictures are sent to, or could be.
    pub fn is_place_board(&self, about: &str) -> bool {
        !self.beside && self.about.as_deref() == Some(about)
    }
}

impl Board {
    pub fn node(&self, id: &str) -> Option<&BoardNode> {
        self.nodes.iter().find(|n| n.id == id)
    }
    pub fn about_target(&self) -> Option<Target> {
        self.about.as_deref().and_then(|a| Target::parse(a).ok())
    }
    /// The smallest box around every node, or None for an empty board.
    pub fn bounds(&self) -> Option<(i64, i64, i64, i64)> {
        let mut it = self.nodes.iter();
        let f = it.next()?;
        Some(it.fold((f.x, f.y, f.right(), f.bottom()), |b, n| {
            (
                b.0.min(n.x),
                b.1.min(n.y),
                b.2.max(n.right()),
                b.3.max(n.bottom()),
            )
        }))
    }
    /// Item ids on the board and in its tray.
    pub fn item_ids(&self) -> Vec<String> {
        let mut out: Vec<String> = self.nodes.iter().filter_map(|n| n.item.clone()).collect();
        out.extend(self.tray.iter().map(|t| t.item.clone()));
        out.sort();
        out.dedup();
        out
    }
}

/// A board in the list, without its nodes.
#[derive(Debug, Clone, Serialize)]
pub struct BoardSummary {
    pub slug: String,
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// One more board for that place, besides the one its pictures are sent to.
    #[serde(skip)]
    pub beside: bool,
    pub shared: bool,
    pub items: usize,
    pub waiting: usize,
    /// When an agent last added something to To place, if anything of an agent's waits there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub newest: Option<String>,
    #[serde(skip)]
    pub modified: Option<SystemTime>,
}

/// What a new node shows.
#[derive(Debug, Clone)]
pub enum What {
    /// A saved picture, website or note, or a profile's reference, by id.
    Item(String),
    /// A website: linked to the saved one with this address, else saved first.
    Url(String),
    /// A picture that isn't in Inline yet: saved first, about the board's place.
    Image(ImageInput),
    /// Any file already in the vault, by its relative path.
    File(String),
    Text(String),
    Frame(String),
    Box(String),
    Circle(String),
    Diamond(String),
    /// A pen stroke: its points in board units, anywhere; the node is fitted round them.
    /// For the user.
    Drawing(Vec<(f32, f32)>),
    /// An agent's preview, by its id: it shows the newest version. For the user (the app
    /// puts previews on their project's board).
    Preview(String),
}

/// A node to add. Positions are in board units; missing ones are chosen for you.
#[derive(Debug, Clone)]
pub struct NewNode {
    pub what: What,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub w: Option<f64>,
    pub h: Option<f64>,
    /// Put it in this frame.
    pub frame: Option<String>,
    /// For a picture or website saved on the way: its title.
    pub title: Option<String>,
    /// How a shape, text or stroke is drawn. None is the default.
    pub ink: Option<Ink>,
    /// For a frame: any agent may put things in it.
    pub open: bool,
}

impl NewNode {
    pub fn new(what: What) -> Self {
        NewNode {
            what,
            x: None,
            y: None,
            w: None,
            h: None,
            frame: None,
            title: None,
            ink: None,
            open: false,
        }
    }
    pub fn open(mut self) -> Self {
        self.open = true;
        self
    }
    pub fn ink(mut self, ink: Ink) -> Self {
        self.ink = Some(ink);
        self
    }
    pub fn at(mut self, x: f64, y: f64) -> Self {
        self.x = Some(x);
        self.y = Some(y);
        self
    }
    pub fn size(mut self, w: f64, h: f64) -> Self {
        self.w = Some(w);
        self.h = Some(h);
        self
    }
}

/// One small change to a board.
#[derive(Debug, Clone)]
pub enum BoardEdit {
    Add(NewNode),
    /// Move or resize. Missing values stay as they are.
    Place {
        id: String,
        x: Option<f64>,
        y: Option<f64>,
        w: Option<f64>,
        h: Option<f64>,
    },
    /// A text's or shape's words, a frame's name or an arrow's words.
    Words {
        id: String,
        text: String,
    },
    /// Large text, and a colour (`Some(None)` takes it off).
    Style {
        id: String,
        big: Option<bool>,
        color: Option<Option<String>>,
    },
    /// How a node or an arrow is drawn, all of it at once.
    Ink {
        id: String,
        ink: Ink,
    },
    /// Turn an arrow around.
    Flip {
        id: String,
    },
    /// Take a node or an arrow off the board. A picture stays in Inline.
    Remove {
        id: String,
    },
    /// An arrow. Between two nodes it's an edge; with a loose end it's an arrow node.
    Connect {
        from: End,
        to: End,
        label: Option<String>,
        /// How it's drawn; None is the default, with a head.
        ink: Option<Ink>,
    },
    /// Puts back what a removal took, for undo: nodes at their old places in the stacking
    /// order (or over the node with the same id), and edges.
    Restore {
        nodes: Vec<(usize, Value)>,
        edges: Vec<Value>,
    },
    /// Puts something waiting in To place on the board. For the user. A width or height of
    /// 0 gives the thing its own size.
    FromTray {
        item: String,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    },
    /// Puts an item back in To place as it was, for undo. For the user.
    BackToTray {
        entry: TrayEntry,
    },
    /// Puts an item in To place, unless it's on the board or waiting already.
    Wait {
        item: String,
    },
    /// The pictures a place's board has been given so far (`Board::seen`). For the user.
    Seen {
        items: Vec<String>,
    },
    /// How the next shape starts (`Board::next`). For the user.
    Next {
        ink: Ink,
    },
    /// Over or under everything else, keeping the order these have among themselves.
    Order {
        ids: Vec<String>,
        front: bool,
    },
    /// The whole stacking order, lowest first, for undo. Nodes it doesn't name go on top.
    Restack {
        ids: Vec<String>,
    },
    /// Stays where it is, or can be moved again.
    Lock {
        id: String,
        on: bool,
    },
    /// The part of a picture that shows; None is all of it.
    Crop {
        id: String,
        crop: Option<Crop>,
    },
    /// Copies of things, moved by so much, on top of the rest. They're the user's own: who
    /// added the original isn't copied. For the user.
    Paste {
        copy: BoardCopy,
        dx: f64,
        dy: f64,
    },
}

/// Things taken off a board to be put on one again ([`BoardEdit::Paste`]), arrows between
/// them included.
#[derive(Debug, Clone, Default)]
pub struct BoardCopy {
    nodes: Vec<Value>,
    edges: Vec<Value>,
}

/// One thing an agent, or you in a terminal, changes about something on a board, by its id
/// (`inl board change` and the board tool's `change`). What's None stays.
#[derive(Debug, Clone, Default)]
pub struct BoardChange {
    pub at: Option<(f64, f64)>,
    pub size: Option<(f64, f64)>,
    pub text: Option<String>,
    /// `s`, `m`, `l`, `xl` or a number.
    pub text_size: Option<String>,
    /// Over everything (true) or under it.
    pub front: Option<bool>,
    pub lock: Option<bool>,
}

impl Vault {
    /// Changes something on a board. Agents change only what they added.
    pub fn change_on_board(&self, spec: &str, id: &str, c: BoardChange) -> Result<BoardEdited> {
        let mut edits = Vec::new();
        let id = id.trim().to_string();
        // Unlocking comes first and locking last, so both go with other changes.
        if c.lock == Some(false) {
            edits.push(BoardEdit::Lock {
                id: id.clone(),
                on: false,
            });
        }
        if c.at.is_some() || c.size.is_some() {
            edits.push(BoardEdit::Place {
                id: id.clone(),
                x: c.at.map(|p| p.0),
                y: c.at.map(|p| p.1),
                w: c.size.map(|p| p.0),
                h: c.size.map(|p| p.1),
            });
        }
        if let Some(text) = c.text {
            edits.push(BoardEdit::Words {
                id: id.clone(),
                text,
            });
        }
        if let Some(s) = &c.text_size {
            let size = text_size_arg(s)?;
            let b = self.find_board(spec)?;
            let Some(n) = b.node(&id) else {
                return Err(Error::NotFound(format!(
                    "There's nothing with the id {id} on this board."
                )));
            };
            if !n.kind.takes_words() {
                return Err(Error::Invalid(format!(
                    "A {} has no words of its own on a board.",
                    n.kind.word()
                )));
            }
            edits.push(BoardEdit::Ink {
                id: id.clone(),
                ink: Ink {
                    size,
                    ..n.ink.clone()
                },
            });
        }
        if let Some(front) = c.front {
            edits.push(BoardEdit::Order {
                ids: vec![id.clone()],
                front,
            });
        }
        if c.lock == Some(true) {
            edits.push(BoardEdit::Lock { id, on: true });
        }
        if edits.is_empty() {
            return Err(Error::Invalid(
                "Say what to change: at, size, text, text size, front, back, lock or unlock."
                    .into(),
            ));
        }
        self.edit_board(spec, edits)
    }
}

/// A text size as someone wrote it, or what's allowed.
pub fn text_size_arg(s: &str) -> Result<TextSize> {
    TextSize::parse(s)
        .ok_or_else(|| Error::Invalid("A text size is s, m, l, xl or a number, like 48.".into()))
}

impl BoardCopy {
    pub fn len(&self) -> usize {
        self.nodes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
    /// The smallest box around it: left, top, right, bottom.
    pub fn bounds(&self) -> Option<(i64, i64, i64, i64)> {
        self.nodes.iter().filter_map(read_node).fold(None, |b, n| {
            let (l, t, r, m) = b.unwrap_or((n.x, n.y, n.right(), n.bottom()));
            Some((l.min(n.x), t.min(n.y), r.max(n.right()), m.max(n.bottom())))
        })
    }
}

/// What one call to [`Vault::edit_board`] did.
#[derive(Debug, Clone, Serialize)]
pub struct BoardEdited {
    pub board: Board,
    /// For each edit: the id it made (an added node or arrow), if any.
    pub ids: Vec<Option<String>>,
    /// The things a paste made, lowest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub made: Vec<String>,
    /// Edits that did nothing, and why: "n3 was already removed".
    pub skipped: Vec<String>,
    /// Edits that went to To place instead of the board.
    pub to_place: usize,
    /// The edits that reverse this one, newest first, for the board's own undo.
    #[serde(skip)]
    pub undo: Vec<BoardEdit>,
    /// The log's op id, or None when nothing changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub op: Option<String>,
}

/// What a node's item is, for drawing and for agents.
#[derive(Debug, Clone, Serialize)]
pub struct Thing {
    pub id: String,
    pub title: String,
    /// The picture, GIF, video or note file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The user's words about it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub words: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// Agents may not see it.
    pub private: bool,
    pub note: bool,
}

// ---- reading -------------------------------------------------------------------------

/// As far from the middle as anything on a board can be, and as big. A file from somewhere else
/// can say any number, and drawing between places that far apart never ends.
const FAR: i64 = 10_000_000;

fn num(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_f64().map(|f| f.round() as i64))
        .map(|n| n.clamp(-FAR, FAR))
}

fn str_of(o: &Map<String, Value>, k: &str) -> Option<String> {
    o.get(k).and_then(Value::as_str).map(str::to_owned)
}

fn inline_of(o: &Map<String, Value>) -> Option<&Map<String, Value>> {
    o.get("inline").and_then(Value::as_object)
}

fn inline_str(o: &Map<String, Value>, k: &str) -> Option<String> {
    inline_of(o).and_then(|i| str_of(i, k))
}

fn ext_kind(path: &str) -> NodeKind {
    let ext = path
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "bmp" => NodeKind::Picture,
        "gif" => NodeKind::Gif,
        "mp4" | "webm" | "mov" | "mkv" | "avi" | "m4v" => NodeKind::Video,
        "md" => NodeKind::Note,
        _ => NodeKind::File,
    }
}

fn read_node(v: &Value) -> Option<BoardNode> {
    let o = v.as_object()?;
    let id = str_of(o, "id")?;
    let ty = str_of(o, "type")?;
    let file = str_of(o, "file");
    let shape = inline_str(o, "shape");
    let kind = match (ty.as_str(), shape.as_deref()) {
        ("text", Some("box")) => NodeKind::Box,
        ("text", Some("circle")) => NodeKind::Circle,
        ("text", Some("arrow")) => NodeKind::Arrow,
        ("text", Some("diamond")) => NodeKind::Diamond,
        ("text", Some("draw")) => NodeKind::Drawing,
        ("text", _) => NodeKind::Text,
        ("file", _) => ext_kind(file.as_deref().unwrap_or_default()),
        ("link", _) => NodeKind::Website,
        ("group", _) => NodeKind::Frame,
        _ => return None,
    };
    let text = match kind {
        NodeKind::Frame => str_of(o, "label"),
        NodeKind::Text | NodeKind::Box | NodeKind::Circle | NodeKind::Diamond | NodeKind::Arrow => {
            str_of(o, "text")
        }
        _ => None,
    }
    .unwrap_or_default();
    let ends = (kind == NodeKind::Arrow)
        .then(|| {
            let i = inline_of(o)?;
            Some((
                End::from_json(i.get("from")?)?,
                End::from_json(i.get("to")?)?,
            ))
        })
        .flatten();
    Some(BoardNode {
        id,
        kind,
        x: o.get("x").and_then(num).unwrap_or(0),
        y: o.get("y").and_then(num).unwrap_or(0),
        w: o.get("width").and_then(num).unwrap_or(0).max(1),
        h: o.get("height").and_then(num).unwrap_or(0).max(1),
        text,
        item: inline_str(o, "item"),
        // A board can come from someone else. A file outside the vault isn't theirs to show, and
        // looking for one on another PC would tell that PC who's asking.
        file: file.filter(|f| crate::util::inside_the_vault(f)),
        url: str_of(o, "url"),
        by: inline_str(o, "by"),
        preview: inline_str(o, "preview"),
        open: kind == NodeKind::Frame
            && inline_of(o)
                .and_then(|i| i.get("open"))
                .and_then(Value::as_bool)
                == Some(true),
        color: str_of(o, "color"),
        big: kind != NodeKind::Frame && Ink::read(o, false).size.units() >= 28.0,
        ends,
        ink: Ink::read(o, false),
        points: if kind == NodeKind::Drawing {
            read_points(o)
        } else {
            Vec::new()
        },
        locked: inline_of(o)
            .and_then(|i| i.get("lock"))
            .and_then(Value::as_bool)
            == Some(true),
        crop: read_crop(o),
    })
}

fn read_edge(v: &Value) -> Option<BoardEdge> {
    let o = v.as_object()?;
    Some(BoardEdge {
        id: str_of(o, "id")?,
        from: str_of(o, "fromNode")?,
        to: str_of(o, "toNode")?,
        label: str_of(o, "label").unwrap_or_default(),
        by: inline_str(o, "by"),
        ink: Ink::read(o, true),
    })
}

fn read_board(slug: &str, root: &Value, modified: Option<SystemTime>) -> Board {
    let empty = Map::new();
    let o = root.as_object().unwrap_or(&empty);
    let meta = inline_of(o).unwrap_or(&empty);
    let arr = |k: &str| {
        o.get(k)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let tray = meta
        .get("tray")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|t| {
                    let t = t.as_object()?;
                    Some(TrayEntry {
                        item: str_of(t, "item")?,
                        by: str_of(t, "by").unwrap_or_default(),
                        at: str_of(t, "at").unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Board {
        slug: slug.to_string(),
        rel: format!("{BOARDS_DIR}/{slug}.{EXT}"),
        id: str_of(meta, "id").unwrap_or_else(|| slug.to_string()),
        title: str_of(meta, "title").unwrap_or_else(|| slug.replace('-', " ")),
        about: str_of(meta, "about"),
        beside: meta.get("beside").and_then(Value::as_bool) == Some(true),
        shared: str_of(meta, "share").as_deref() == Some("agents"),
        nodes: arr("nodes").iter().filter_map(read_node).collect(),
        edges: arr("edges").iter().filter_map(read_edge).collect(),
        tray,
        seen: meta
            .get("seen")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
        next: meta
            .get("next")
            .and_then(Value::as_object)
            .map(|n| Ink::read(n, false))
            .unwrap_or_default(),
        modified,
    }
}

// ---- the vault -----------------------------------------------------------------------

impl Vault {
    fn board_files(&self) -> Vec<(String, PathBuf)> {
        let Ok(entries) = fs::read_dir(self.path(BOARDS_DIR)) else {
            return Vec::new();
        };
        let mut out: Vec<(String, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let slug = name.strip_suffix(&format!(".{EXT}"))?.to_string();
                (!slug.is_empty()).then(|| (slug, e.path()))
            })
            .collect();
        out.sort();
        out
    }

    fn read_board_file(&self, slug: &str) -> Result<(Board, Value, Vec<u8>)> {
        let path = self.path(&format!("{BOARDS_DIR}/{slug}.{EXT}"));
        let bytes = fs::read(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Error::NotFound(format!("There's no board {slug}.")),
            _ => Error::io(path.display(), e),
        })?;
        let root: Value = serde_json::from_slice(&bytes).map_err(|e| {
            Error::Invalid(format!("boards/{slug}.{EXT} isn't valid JSON Canvas: {e}"))
        })?;
        if !root.is_object() {
            return Err(Error::Invalid(format!(
                "boards/{slug}.{EXT} isn't valid JSON Canvas."
            )));
        }
        let modified = fs::metadata(&path).and_then(|m| m.modified()).ok();
        let mut board = read_board(slug, &root, modified);
        self.newest_previews(&mut board);
        Ok((board, root, bytes))
    }

    /// A preview's node shows its newest version, whatever version it went on with.
    fn newest_previews(&self, board: &mut Board) {
        for n in board.nodes.iter_mut() {
            let Some(id) = &n.preview else { continue };
            if let Some(v) = self
                .read_preview(id)
                .and_then(|p| p.latest().cloned())
                .filter(|v| crate::util::inside_the_vault(&v.file))
            {
                n.kind = ext_kind(&v.file);
                n.file = Some(v.file);
            }
        }
    }

    /// When the newest version of a preview on the board came, if any.
    fn newest_preview_on(&self, board: &Board) -> Option<String> {
        board
            .nodes
            .iter()
            .filter_map(|n| n.preview.as_deref())
            .filter_map(|id| self.read_preview(id))
            .filter_map(|p| p.latest().map(|v| v.created.clone()))
            .max()
    }

    /// Puts every preview that isn't on its project's board yet there, in a free spot to the
    /// right of what's on it, without moving anything. One the user took off doesn't come
    /// back. For the user. Returns how many went on.
    pub fn place_previews(&self) -> Result<usize> {
        if !self.caller_is_user() {
            return Err(Error::Invalid(
                "Only the app puts previews on boards.".into(),
            ));
        }
        let mut by_project: std::collections::BTreeMap<String, Vec<crate::Preview>> =
            Default::default();
        for p in self.previews() {
            if let Some(project) = p.project.clone() {
                by_project.entry(project).or_default().push(p);
            }
        }
        let mut placed = 0;
        for (project, mut previews) in by_project {
            let about = format!("project:{project}");
            let found = self
                .boards()
                .into_iter()
                .filter(|b| b.is_place_board(&about))
                .min_by(|a, b| a.slug.cmp(&b.slug));
            // A board that can't be read or written doesn't stop the other projects'.
            let board = match found {
                Some(b) => match self.find_board(&b.slug) {
                    Ok(b) => b,
                    Err(_) => continue,
                },
                None => match self.place_board(&Target::Project(project.clone())) {
                    Ok(b) => b,
                    Err(_) => continue,
                },
            };
            let have: HashSet<String> = board
                .nodes
                .iter()
                .filter_map(|n| n.preview.clone())
                .chain(board.seen.iter().cloned())
                .map(|i| i.to_ascii_uppercase())
                .collect();
            previews.retain(|p| !have.contains(&p.id.to_ascii_uppercase()));
            if previews.is_empty() {
                continue;
            }
            previews.sort_by(|a, b| a.id.cmp(&b.id));
            let mut seen = board.seen.clone();
            seen.extend(previews.iter().map(|p| p.id.clone()));
            // On a project's own board, work goes where the user looks for it.
            let frame = board
                .nodes
                .iter()
                .find(|n| n.open && n.text == crate::project_board::WORK_FRAME)
                .map(|n| n.id.clone());
            let edits: Vec<BoardEdit> = previews
                .iter()
                .map(|p| {
                    BoardEdit::Add(NewNode {
                        frame: frame.clone(),
                        ..NewNode::new(What::Preview(p.id.clone()))
                    })
                })
                .chain(std::iter::once(BoardEdit::Seen { items: seen }))
                .collect();
            if self.edit_board_as(PLACED, &board.slug, edits).is_ok() {
                placed += previews.len();
            }
        }
        Ok(placed)
    }

    pub(crate) fn caller_is_user(&self) -> bool {
        is_user(self.agent())
    }

    /// Every board this caller may see, most recently changed first.
    pub fn boards(&self) -> Vec<BoardSummary> {
        let user = self.caller_is_user();
        let mut out: Vec<BoardSummary> = self
            .board_files()
            .into_iter()
            .filter_map(|(slug, _)| self.read_board_file(&slug).ok())
            .filter(|(b, _, _)| user || b.shared)
            .map(|(b, _, _)| (self.newest_preview_on(&b), b))
            .map(|(preview, b)| BoardSummary {
                slug: b.slug,
                id: b.id,
                title: b.title,
                about: b.about,
                beside: b.beside,
                shared: b.shared,
                items: b.nodes.len(),
                waiting: b.tray.len(),
                newest: b
                    .tray
                    .iter()
                    .filter(|t| !is_user(&t.by))
                    .map(|t| t.at.clone())
                    .chain(preview)
                    .max(),
                modified: b.modified,
            })
            .collect();
        out.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.title.cmp(&b.title)));
        out
    }

    /// Finds a board by its file name, id or title. Agents never find a private one.
    pub fn find_board(&self, spec: &str) -> Result<Board> {
        let slug = self.board_slug(spec)?;
        let (b, _, _) = self.read_board_file(&slug)?;
        if !self.caller_is_user() && !b.shared {
            return Err(Error::NotFound(format!(
                "There's no board {}.",
                spec.trim()
            )));
        }
        Ok(b)
    }

    fn board_slug(&self, spec: &str) -> Result<String> {
        let spec = spec.trim();
        let missing = || Error::NotFound(format!("There's no board {spec}."));
        if spec.is_empty() {
            return Err(missing());
        }
        let files = self.board_files();
        let want = spec
            .strip_suffix(&format!(".{EXT}"))
            .unwrap_or(spec)
            .trim_start_matches("boards/");
        if let Some((s, _)) = files.iter().find(|(s, _)| s.eq_ignore_ascii_case(want)) {
            return Ok(s.clone());
        }
        for (s, _) in &files {
            if let Ok((b, _, _)) = self.read_board_file(s)
                && (b.id.eq_ignore_ascii_case(spec) || b.title.eq_ignore_ascii_case(spec))
            {
                return Ok(s.clone());
            }
        }
        Err(missing())
    }

    /// Makes a board. One about a profile or project starts shared, since agents add to it;
    /// a loose one starts private, unless an agent makes it. `share` overrides both.
    pub fn new_board(
        &self,
        title: &str,
        about: Option<&str>,
        share: Option<bool>,
    ) -> Result<Board> {
        self.make_board("new_board", title, about, share, false)
    }

    /// One more board for a profile or a project: the place's pictures aren't sent to it.
    /// For the user.
    pub fn new_board_beside(&self, title: &str, about: &str) -> Result<Board> {
        if !self.caller_is_user() {
            return Err(Error::Invalid(
                "Only the user makes a place more boards this way.".into(),
            ));
        }
        self.make_board("new_board", title, Some(about), None, true)
    }

    pub(crate) fn new_board_as(
        &self,
        action: &str,
        title: &str,
        about: Option<&str>,
        share: Option<bool>,
    ) -> Result<Board> {
        self.make_board(action, title, about, share, false)
    }

    fn make_board(
        &self,
        action: &str,
        title: &str,
        about: Option<&str>,
        share: Option<bool>,
        beside: bool,
    ) -> Result<Board> {
        let title = one_line(title.trim());
        if title.is_empty() {
            return Err(Error::Invalid("Give the board a name.".into()));
        }
        let about = about
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .map(|a| self.check_board_about(a))
            .transpose()?;
        let shared = share.unwrap_or(about.is_some() || !self.caller_is_user());
        let id = new_id();
        let lock = self.write_lock()?;
        let base = slug(&title);
        let mut n = 1;
        let slug = loop {
            let s = if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            };
            if !self.path(&format!("{BOARDS_DIR}/{s}.{EXT}")).exists() {
                break s;
            }
            n += 1;
        };
        let mut meta = Map::new();
        meta.insert("id".into(), json!(id));
        meta.insert("title".into(), json!(title));
        if let Some(a) = &about {
            meta.insert("about".into(), json!(a));
        }
        if beside {
            meta.insert("beside".into(), json!(true));
        }
        meta.insert(
            "share".into(),
            json!(if shared { "agents" } else { "private" }),
        );
        let root = json!({ "nodes": [], "edges": [], "inline": meta });
        let rel = format!("{BOARDS_DIR}/{slug}.{EXT}");
        self.commit_locked(
            &lock,
            action,
            vec![],
            vec![format!("board:{id}")],
            vec![Change::write(&rel, to_bytes(&root)?).if_unchanged(None)],
            None,
        )?;
        drop(lock);
        let (b, _, _) = self.read_board_file(&slug)?;
        Ok(b)
    }

    fn check_board_about(&self, about: &str) -> Result<String> {
        let t = Target::parse(about)?;
        match &t {
            Target::Profile(p) => {
                self.load(p)?;
                if !self.caller_is_user() && !self.visible(p) {
                    return Err(Error::NotFound(format!("There's no profile {p}.")));
                }
            }
            Target::Project(p) => {
                self.project(p)?;
            }
            _ => {
                return Err(Error::Invalid(
                    "A board is about a profile or a project: profile:<name> or project:<name>."
                        .into(),
                ));
            }
        }
        Ok(t.to_string())
    }

    /// Renames a board, or shares it with agents or makes it private. For the user only.
    pub fn set_board(&self, spec: &str, title: Option<&str>, share: Option<bool>) -> Result<Board> {
        if !self.caller_is_user() {
            return Err(Error::Invalid(
                "Only the user renames a board or changes who sees it.".into(),
            ));
        }
        let slug = self.board_slug(spec)?;
        let lock = self.write_lock()?;
        let (b, mut root, bytes) = self.read_board_file(&slug)?;
        let mut parts = Parts::take(&mut root);
        let meta = &mut parts.meta;
        if let Some(t) = title.map(|t| one_line(t.trim())).filter(|t| !t.is_empty()) {
            meta.insert("title".into(), json!(t));
        }
        if let Some(s) = share {
            meta.insert("share".into(), json!(if s { "agents" } else { "private" }));
        }
        parts.put(&mut root);
        self.commit_locked(
            &lock,
            if title.is_some() {
                "rename_board"
            } else {
                "share_board"
            },
            vec![],
            vec![format!("board:{}", b.id)],
            vec![Change::write(&b.rel, to_bytes(&root)?).if_unchanged(Some(sha256_hex(&bytes)))],
            None,
        )?;
        drop(lock);
        Ok(self.read_board_file(&slug)?.0)
    }

    /// Has a board belong to a profile or project (`profile:<name>`, `project:<name>`), or to
    /// nothing. The first one a place gets is the one on its Board tab; more stand beside it.
    /// Who sees the board stays as it was. Returns the op, for Undo.
    pub fn link_board(&self, spec: &str, about: Option<&str>) -> Result<(Board, String)> {
        if !self.caller_is_user() {
            return Err(Error::Invalid(
                "Only the user says what a board belongs to.".into(),
            ));
        }
        let slug = self.board_slug(spec)?;
        let about = about.map(|a| self.check_board_about(a)).transpose()?;
        let beside = about.as_ref().is_some_and(|a| {
            self.boards()
                .iter()
                .any(|b| b.slug != slug && b.is_place_board(a))
        });
        let lock = self.write_lock()?;
        let (b, mut root, bytes) = self.read_board_file(&slug)?;
        let mut parts = Parts::take(&mut root);
        for key in ["about", "beside"] {
            parts.meta.remove(key);
        }
        if let Some(a) = about {
            parts.meta.insert("about".into(), json!(a));
        }
        if beside {
            parts.meta.insert("beside".into(), json!(true));
        }
        parts.put(&mut root);
        let op = self.commit_locked(
            &lock,
            "link_board",
            vec![],
            vec![format!("board:{}", b.id)],
            vec![Change::write(&b.rel, to_bytes(&root)?).if_unchanged(Some(sha256_hex(&bytes)))],
            None,
        )?;
        drop(lock);
        Ok((self.read_board_file(&slug)?.0, op))
    }

    /// Removes a board. Only the user may. Its pictures and notes stay in Inline, and the
    /// file goes to history, so `undo` with the returned op brings the board back.
    pub fn remove_board(&self, spec: &str) -> Result<(Board, String)> {
        if !self.caller_is_user() {
            return Err(Error::Invalid("Only the user removes a board.".into()));
        }
        let slug = self.board_slug(spec)?;
        let lock = self.write_lock()?;
        let (b, _, bytes) = self.read_board_file(&slug)?;
        let op = self.commit_locked(
            &lock,
            "remove_board",
            vec![],
            vec![format!("board:{}", b.id)],
            vec![Change::delete(b.rel.clone()).if_unchanged(Some(sha256_hex(&bytes)))],
            None,
        )?;
        Ok((b, op))
    }

    /// The board as this caller may read it. For an agent, anything that shows a private
    /// item is left out, with the arrows that touch it, and private items leave the tray.
    pub fn board_for_caller(&self, spec: &str) -> Result<(Board, HashMap<String, Thing>)> {
        let mut b = self.find_board(spec)?;
        let things = self.board_things(&b);
        if !self.caller_is_user() {
            hide_private(&mut b, &things);
        }
        let things = things
            .into_iter()
            .filter(|(_, t)| !t.private || self.caller_is_user())
            .collect();
        Ok((b, things))
    }

    /// What every item on a board and in its tray is. Items that can't be found are left out.
    pub fn board_things(&self, b: &Board) -> HashMap<String, Thing> {
        let want: HashSet<String> = b
            .item_ids()
            .into_iter()
            .map(|i| i.to_ascii_uppercase())
            .collect();
        let mut out = HashMap::new();
        if want.is_empty() {
            return out;
        }
        let (notes, _) = self.notes_by_meta(|m| want.contains(&m.id.to_ascii_uppercase()));
        for n in notes {
            out.insert(n.id.to_ascii_uppercase(), self.note_thing(&n));
        }
        if out.len() < want.len()
            && let Ok(names) = self.profile_names()
        {
            for name in names {
                let Ok(p) = self.load(&name) else { continue };
                let visible = self.visible(&name);
                for item in p.items() {
                    let key = item.id.to_ascii_uppercase();
                    if !want.contains(&key) || out.contains_key(&key) {
                        continue;
                    }
                    let path = crate::gallery::item_image_rel(item).map(|r| self.path(&r));
                    out.insert(
                        key,
                        Thing {
                            id: item.id.clone(),
                            title: item.title(),
                            path,
                            url: item.doc.get_str("url"),
                            words: item.doc.get_str("summary").unwrap_or_default(),
                            about: Some(format!("profile:{name}")),
                            private: !visible || item.is_proposed(),
                            note: false,
                        },
                    );
                }
            }
        }
        out
    }

    /// The note or saved item whose own file this is (a note's Markdown, a saved picture's
    /// image), if any.
    fn item_with_file(&self, rel: &str) -> Option<String> {
        let want = self.path(rel);
        let (notes, _) = self.notes_by_meta(|_| true);
        notes
            .iter()
            .find(|n| self.path(&n.rel) == want || self.note_thing(n).path.as_ref() == Some(&want))
            .map(|n| n.id.clone())
    }

    /// What these items are, by id in capitals. One that can't be found is left out.
    pub(crate) fn things(&self, ids: &[String]) -> HashMap<String, Thing> {
        self.board_things_for_ids(ids).unwrap_or_default()
    }

    /// What these items are, as `board_things` finds them.
    fn board_things_for_ids(&self, ids: &[String]) -> Option<HashMap<String, Thing>> {
        let probe = Board {
            slug: String::new(),
            rel: String::new(),
            id: String::new(),
            title: String::new(),
            about: None,
            beside: false,
            shared: false,
            nodes: Vec::new(),
            edges: Vec::new(),
            tray: ids
                .iter()
                .map(|i| TrayEntry {
                    item: i.clone(),
                    by: String::new(),
                    at: String::new(),
                })
                .collect(),
            seen: Vec::new(),
            next: Ink::default(),
            modified: None,
        };
        Some(self.board_things(&probe))
    }

    fn note_thing(&self, n: &Note) -> Thing {
        let saved = n.saved_kind();
        let path = match saved {
            Some(SavedKind::Picture) => self.note_first_image(n).map(|(_, p)| p),
            Some(SavedKind::Website) => None,
            None => Some(self.path(&n.rel)),
        };
        Thing {
            id: n.id.clone(),
            title: n.title(),
            path,
            url: n.saved_url(),
            words: if saved.is_some() {
                n.saved_note()
            } else {
                String::new()
            },
            about: n.about().map(|t| t.to_string()),
            private: !self.agent_can_see_note(n) || n.is_proposed(),
            note: saved.is_none(),
        }
    }

    /// Applies edits to a board as one write. Pictures and websites that aren't in Inline
    /// yet are saved first, about the board's place.
    pub fn edit_board(&self, spec: &str, edits: Vec<BoardEdit>) -> Result<BoardEdited> {
        self.edit_board_as("edit_board", spec, edits)
    }

    pub(crate) fn edit_board_as(
        &self,
        action: &str,
        spec: &str,
        edits: Vec<BoardEdit>,
    ) -> Result<BoardEdited> {
        let slug = self.board_slug(spec)?;
        let user = self.caller_is_user();
        // Saving takes the vault lock itself, so it happens before the board's write.
        let mut edits = edits;
        let needs_save = edits.iter().any(|e| {
            matches!(
                e,
                BoardEdit::Add(NewNode {
                    what: What::Image(_) | What::Url(_),
                    ..
                })
            )
        });
        if needs_save {
            let (b, mut probe_root, _) = self.read_board_file(&slug)?;
            if !user && !b.shared {
                return Err(Error::NotFound(format!(
                    "There's no board {}.",
                    spec.trim()
                )));
            }
            // Try the batch first, on a copy, without what's to be saved: one refused edit
            // stops the batch, and then nothing should have been saved either.
            let is_save = |e: &BoardEdit| {
                matches!(
                    e,
                    BoardEdit::Add(NewNode {
                        what: What::Image(_) | What::Url(_),
                        ..
                    })
                )
            };
            let rest: Vec<BoardEdit> = edits.iter().filter(|e| !is_save(e)).cloned().collect();
            let mut probe = Editor {
                vault: self,
                user,
                agent: self.agent().to_string(),
                parts: Parts::take(&mut probe_root),
                things: self.board_things_for(&b, &rest),
                skipped: Vec::new(),
                made: Vec::new(),
                undo: Vec::new(),
                to_place: 0,
                changed: false,
            };
            for e in &edits {
                if let BoardEdit::Add(n) = e
                    && is_save(e)
                {
                    probe.frame_for(&n.frame)?;
                }
            }
            for e in rest {
                probe.apply(e)?;
            }
            for e in &mut edits {
                if let BoardEdit::Add(n) = e {
                    n.what = self.save_for_board(&b, n.what.clone(), n.title.clone())?;
                }
            }
        }

        let lock = self.write_lock()?;
        let (before, mut root, bytes) = self.read_board_file(&slug)?;
        if !user && !before.shared {
            return Err(Error::NotFound(format!(
                "There's no board {}.",
                spec.trim()
            )));
        }
        let things = self.board_things_for(&before, &edits);
        let mut ed = Editor {
            vault: self,
            user,
            agent: self.agent().to_string(),
            parts: Parts::take(&mut root),
            things,
            skipped: Vec::new(),
            made: Vec::new(),
            undo: Vec::new(),
            to_place: 0,
            changed: false,
        };
        let mut ids = Vec::with_capacity(edits.len());
        for e in edits {
            ids.push(ed.apply(e)?);
        }
        let Editor {
            parts,
            skipped,
            made,
            mut undo,
            to_place,
            changed,
            ..
        } = ed;
        parts.put(&mut root);
        undo.reverse();
        let op = if changed {
            Some(self.commit_locked(
                &lock,
                action,
                vec![],
                vec![format!("board:{}", before.id)],
                vec![Change::write(&before.rel, to_bytes(&root)?)
                    .if_unchanged(Some(sha256_hex(&bytes)))],
                None,
            )?)
        } else {
            None
        };
        drop(lock);
        let (board, _, _) = self.read_board_file(&slug)?;
        Ok(BoardEdited {
            board,
            ids,
            made,
            skipped,
            to_place,
            undo,
            op,
        })
    }

    /// Things on the board plus the ones these edits add, so adds can check what they show.
    fn board_things_for(&self, b: &Board, edits: &[BoardEdit]) -> HashMap<String, Thing> {
        let mut probe = b.clone();
        for e in edits {
            match e {
                BoardEdit::Add(NewNode {
                    what: What::Item(id),
                    ..
                }) => probe.tray.push(TrayEntry {
                    item: id.clone(),
                    by: String::new(),
                    at: String::new(),
                }),
                BoardEdit::FromTray { item, .. } | BoardEdit::Wait { item } => {
                    probe.tray.push(TrayEntry {
                        item: item.clone(),
                        by: String::new(),
                        at: String::new(),
                    })
                }
                _ => {}
            }
        }
        self.board_things(&probe)
    }

    fn save_for_board(&self, b: &Board, what: What, title: Option<String>) -> Result<What> {
        let about = b.about.clone();
        match what {
            What::Image(img) => {
                let saved = self.save_item(NewSaved {
                    title,
                    image: Some(img),
                    about,
                    share: Some(b.shared),
                    ..Default::default()
                })?;
                Ok(What::Item(saved.id))
            }
            What::Url(url) => {
                let want = url.trim().trim_end_matches('/').to_ascii_lowercase();
                let found = self.saved_items().into_iter().find(|n| {
                    n.saved_url()
                        .is_some_and(|u| u.trim_end_matches('/').to_ascii_lowercase() == want)
                        && (self.caller_is_user() || self.agent_can_see_note(n))
                });
                if let Some(n) = found {
                    return Ok(What::Item(n.id));
                }
                let saved = self.save_item(NewSaved {
                    title,
                    url: Some(url),
                    about,
                    share: Some(b.shared),
                    ..Default::default()
                })?;
                Ok(What::Item(saved.id))
            }
            other => Ok(other),
        }
    }

    /// These things as they are on the board, to put on this or another board. An arrow
    /// between two of them comes along; a loose arrow's end on something that doesn't come
    /// stays where that was. For the user.
    pub fn copy_from_board(&self, spec: &str, ids: &[String]) -> Result<BoardCopy> {
        if !self.caller_is_user() {
            return Err(Error::Invalid("Copying is the user's.".into()));
        }
        let slug = self.board_slug(spec)?;
        let (b, mut root, _) = self.read_board_file(&slug)?;
        let Parts { nodes, edges, .. } = Parts::take(&mut root);
        let wanted = |id: &str| ids.iter().any(|i| i == id);
        let mut out = BoardCopy::default();
        for mut v in nodes {
            let Some(n) = read_node(&v).filter(|n| wanted(&n.id)) else {
                continue;
            };
            if let (Some((a, z)), Some(o)) = (&n.ends, v.as_object_mut()) {
                for (key, end) in [("from", a), ("to", z)] {
                    if let Some(gone) = end.node().filter(|i| !wanted(i))
                        && let Some(g) = b.node(gone)
                    {
                        let at = End::Point(g.x + g.w / 2, g.y + g.h / 2);
                        set_inline(o, key, Some(at.to_json()));
                    }
                }
            }
            out.nodes.push(v);
        }
        out.edges = edges
            .into_iter()
            .filter(|v| read_edge(v).is_some_and(|e| wanted(&e.from) && wanted(&e.to)))
            .collect();
        Ok(out)
    }

    /// The board as agents read it, in words.
    pub fn board_text(&self, spec: &str) -> Result<String> {
        let (b, things) = self.board_for_caller(spec)?;
        Ok(render_text(self, &b, &things))
    }
}

fn hide_private(b: &mut Board, things: &HashMap<String, Thing>) {
    let hidden = |item: &Option<String>| {
        item.as_ref().is_some_and(|i| {
            things
                .get(&i.to_ascii_uppercase())
                .is_none_or(|t| t.private)
        })
    };
    let gone: HashSet<String> = b
        .nodes
        .iter()
        .filter(|n| hidden(&n.item))
        .map(|n| n.id.clone())
        .collect();
    b.nodes.retain(|n| {
        !gone.contains(&n.id)
            && !n.ends.as_ref().is_some_and(|(a, z)| {
                a.node().is_some_and(|i| gone.contains(i))
                    || z.node().is_some_and(|i| gone.contains(i))
            })
    });
    b.edges
        .retain(|e| !gone.contains(&e.from) && !gone.contains(&e.to));
    b.tray.retain(|t| !hidden(&Some(t.item.clone())));
}

fn to_bytes(root: &Value) -> Result<Vec<u8>> {
    let mut s = serde_json::to_string_pretty(root)
        .map_err(|e| Error::Invalid(format!("Couldn't write the board: {e}")))?;
    s.push('\n');
    Ok(s.into_bytes())
}

/// The parts of a board file that edits change, taken out of the parsed file and put back
/// after, so every other key stays as it was and where it was.
struct Parts {
    nodes: Vec<Value>,
    edges: Vec<Value>,
    meta: Map<String, Value>,
}

impl Parts {
    fn take(root: &mut Value) -> Parts {
        let mut take = |k: &str| root.get_mut(k).map(Value::take);
        let nodes = match take("nodes") {
            Some(Value::Array(a)) => a,
            _ => Vec::new(),
        };
        let edges = match take("edges") {
            Some(Value::Array(a)) => a,
            _ => Vec::new(),
        };
        let meta = match take("inline") {
            Some(Value::Object(o)) => o,
            _ => Map::new(),
        };
        Parts { nodes, edges, meta }
    }

    fn put(self, root: &mut Value) {
        if let Some(o) = root.as_object_mut() {
            o.insert("nodes".into(), Value::Array(self.nodes));
            o.insert("edges".into(), Value::Array(self.edges));
            if self.meta.is_empty() {
                o.remove("inline");
            } else {
                o.insert("inline".into(), Value::Object(self.meta));
            }
        }
    }
}

fn tray_of(meta: &Map<String, Value>) -> Vec<TrayEntry> {
    let mut m = Map::new();
    m.insert("inline".into(), Value::Object(meta.clone()));
    read_board("", &Value::Object(m), None).tray
}

fn tray_json(tray: &[TrayEntry]) -> Value {
    Value::Array(
        tray.iter()
            .map(|e| json!({ "item": e.item, "by": e.by, "at": e.at }))
            .collect(),
    )
}

fn id_of_map(o: &Map<String, Value>) -> String {
    str_of(o, "id").unwrap_or_default()
}

fn node_is_drawing(o: &Map<String, Value>) -> bool {
    inline_str(o, "shape").as_deref() == Some("draw")
}

fn set_inline(o: &mut Map<String, Value>, k: &str, v: Option<Value>) {
    if !o.get("inline").is_some_and(Value::is_object) {
        o.insert("inline".into(), json!({}));
    }
    if let Some(i) = o.get_mut("inline").and_then(Value::as_object_mut) {
        match v {
            Some(v) => {
                i.insert(k.into(), v);
            }
            None => {
                i.remove(k);
            }
        }
        if i.is_empty() {
            o.remove("inline");
        }
    }
}

fn short_id(taken: &HashSet<String>) -> String {
    loop {
        let id = new_id().to_ascii_lowercase();
        let id = id[id.len() - 12..].to_string();
        if !taken.contains(&id) {
            return id;
        }
    }
}

fn round(v: f64) -> i64 {
    if v.is_finite() {
        v.round().clamp(-1e9, 1e9) as i64
    } else {
        0
    }
}

fn id_of(v: &Value) -> Option<&str> {
    v.get("id").and_then(Value::as_str)
}

struct Editor<'a> {
    vault: &'a Vault,
    user: bool,
    agent: String,
    parts: Parts,
    things: HashMap<String, Thing>,
    skipped: Vec<String>,
    made: Vec<String>,
    undo: Vec<BoardEdit>,
    to_place: usize,
    changed: bool,
}

impl Editor<'_> {
    fn nodes(&self) -> Vec<BoardNode> {
        self.parts.nodes.iter().filter_map(read_node).collect()
    }

    fn taken(&self) -> HashSet<String> {
        self.parts
            .nodes
            .iter()
            .chain(&self.parts.edges)
            .filter_map(id_of)
            .map(str::to_owned)
            .collect()
    }

    fn bounds(&self) -> Option<(i64, i64, i64, i64)> {
        let b = Board {
            slug: String::new(),
            rel: String::new(),
            id: String::new(),
            title: String::new(),
            about: None,
            beside: false,
            shared: false,
            nodes: self.nodes(),
            edges: Vec::new(),
            tray: Vec::new(),
            seen: Vec::new(),
            next: Ink::default(),
            modified: None,
        };
        b.bounds()
    }

    /// The item, if this caller may see it. The user sees everything that exists.
    fn thing(&self, id: &str) -> Option<&Thing> {
        self.things
            .get(&id.to_ascii_uppercase())
            .filter(|t| self.user || !t.private)
    }

    fn item_visible(&self, n: &BoardNode) -> bool {
        self.user || n.item.as_ref().is_none_or(|i| self.thing(i).is_some())
    }

    /// An arrow end this caller may see: a point, or a node whose item it may see.
    fn end_visible(&self, node_id: &str) -> bool {
        self.user
            || self
                .parts
                .nodes
                .iter()
                .filter_map(read_node)
                .find(|n| n.id == node_id)
                .is_none_or(|n| self.item_visible(&n))
    }

    /// A node this caller may see: its item, and for an arrow both of its ends. What agents
    /// read leaves the rest out (`hide_private`), so editing it must answer as if it's gone.
    fn node_visible(&self, n: &BoardNode) -> bool {
        self.item_visible(n)
            && n.ends.as_ref().is_none_or(|(a, z)| {
                a.node().is_none_or(|i| self.end_visible(i))
                    && z.node().is_none_or(|i| self.end_visible(i))
            })
    }

    /// A node this caller may see, with its place in the stacking order.
    fn find_node(&self, id: &str) -> Option<(usize, BoardNode)> {
        let i = self.parts.nodes.iter().position(|v| id_of(v) == Some(id))?;
        let n = read_node(&self.parts.nodes[i])?;
        self.node_visible(&n).then_some((i, n))
    }

    fn find_edge(&self, id: &str) -> Option<(usize, BoardEdge)> {
        let i = self.parts.edges.iter().position(|v| id_of(v) == Some(id))?;
        let e = read_edge(&self.parts.edges[i])?;
        (self.end_visible(&e.from) && self.end_visible(&e.to)).then_some((i, e))
    }

    fn node_mut(&mut self, i: usize) -> Option<&mut Map<String, Value>> {
        self.parts.nodes.get_mut(i).and_then(Value::as_object_mut)
    }

    fn edge_mut(&mut self, i: usize) -> Option<&mut Map<String, Value>> {
        self.parts.edges.get_mut(i).and_then(Value::as_object_mut)
    }

    fn refuse_unless_mine(&self, by: &Option<String>, what: &str) -> Result<()> {
        if self.user
            || by
                .as_deref()
                .is_some_and(|b| b.eq_ignore_ascii_case(&self.agent))
        {
            return Ok(());
        }
        Err(Error::Invalid(format!(
            "{what} was placed by {}. Agents never move, change or remove what they didn't add: add to To place, or to a frame you made.",
            by.as_deref().unwrap_or("the user")
        )))
    }

    /// As above, and not while it's locked. The user's app says that itself, before it asks.
    fn refuse_to_change(&self, n: &BoardNode) -> Result<()> {
        let what = format!("{} {}", n.kind.word(), n.id);
        self.refuse_unless_mine(&n.by, &what)?;
        if n.locked && !self.user {
            return Err(Error::Invalid(format!(
                "{what} is locked. Unlock it first."
            )));
        }
        Ok(())
    }

    fn gone(&mut self, id: &str) -> Result<Option<String>> {
        self.skipped.push(format!("{id} was already removed."));
        Ok(None)
    }

    fn apply(&mut self, e: BoardEdit) -> Result<Option<String>> {
        match e {
            BoardEdit::Add(n) => self.add(n),
            BoardEdit::Place { id, x, y, w, h } => self.place(&id, [x, y, w, h]),
            BoardEdit::Words { id, text } => self.words(&id, text),
            BoardEdit::Style { id, big, color } => self.style(&id, big, color),
            BoardEdit::Ink { id, ink } => self.set_ink(&id, ink),
            BoardEdit::Flip { id } => self.flip(&id),
            BoardEdit::Remove { id } => self.remove(&id),
            BoardEdit::Connect {
                from,
                to,
                label,
                ink,
            } => self.connect(from, to, label, ink),
            BoardEdit::Restore { nodes, edges } => self.restore(nodes, edges),
            BoardEdit::FromTray { item, x, y, w, h } => self.take_from_tray(&item, x, y, w, h),
            BoardEdit::BackToTray { entry } => self.back_to_tray(entry),
            BoardEdit::Seen { items } => self.set_seen(items),
            BoardEdit::Next { ink } => self.set_next(ink),
            BoardEdit::Order { ids, front } => self.order(&ids, front),
            BoardEdit::Restack { ids } => self.restack(&ids),
            BoardEdit::Lock { id, on } => self.lock(&id, on),
            BoardEdit::Crop { id, crop } => self.crop(&id, crop),
            BoardEdit::Paste { copy, dx, dy } => self.paste(copy, dx, dy),
            BoardEdit::Wait { item } => match self.thing(&item).map(|t| t.id.clone()) {
                Some(id) => self.wait_in_tray(&id),
                None => Err(Error::NotFound(format!(
                    "Nothing in Inline has the id {item}."
                ))),
            },
        }
    }

    /// The frame something goes in, if this caller may put things in it.
    fn frame_for(&self, frame: &Option<String>) -> Result<Option<BoardNode>> {
        let Some(f) = frame else {
            return Ok(None);
        };
        // By its id, or by its name.
        let found = self.find_node(f).map(|(_, o)| o).or_else(|| {
            let named = |o: &BoardNode| o.text.trim().eq_ignore_ascii_case(f.trim());
            self.nodes()
                .into_iter()
                .find(|o| o.kind == NodeKind::Frame && named(o))
        });
        let Some(fr) = found.filter(|o| o.kind == NodeKind::Frame) else {
            return Err(Error::NotFound(format!(
                "There's no frame {f} on this board."
            )));
        };
        if !fr.open {
            self.refuse_unless_mine(&fr.by, &format!("The frame {}", fr.id))?;
        }
        Ok(Some(fr))
    }

    fn add(&mut self, n: NewNode) -> Result<Option<String>> {
        let frame = self.frame_for(&n.frame)?;
        let id = short_id(&self.taken());
        let mut node = Map::new();
        node.insert("id".into(), json!(id));
        let (w, h): (i64, i64);
        match &n.what {
            What::Item(item) => {
                let Some(t) = self.thing(item).cloned() else {
                    return Err(Error::NotFound(format!(
                        "Nothing in Inline has the id {item}."
                    )));
                };
                // An agent's things wait in To place, unless they go in its own frame.
                if !self.user && frame.is_none() {
                    return self.wait_in_tray(&t.id);
                }
                (w, h) = self.thing_node(&mut node, &t);
            }
            What::File(rel) => {
                if !self.user {
                    return Err(Error::Invalid(
                        "Agents add things by their Inline id.".into(),
                    ));
                }
                let rel = rel.replace('\\', "/");
                let safe = !rel.contains("..") && !rel.starts_with('/') && !rel.contains(':');
                if !safe || !self.vault.path(&rel).is_file() {
                    return Err(Error::NotFound(format!(
                        "There's no file {rel} in the vault."
                    )));
                }
                // A saved picture's or a note's own file goes on as that item, so its
                // privacy follows it and agents never see a private one.
                if let Some(id) = self.vault.item_with_file(&rel) {
                    let n = NewNode {
                        what: What::Item(id.clone()),
                        ..n
                    };
                    if let Some(t) = self.vault.board_things_for_ids(&[id]) {
                        self.things.extend(t);
                    }
                    return self.add(n);
                }
                node.insert("type".into(), json!("file"));
                node.insert("file".into(), json!(rel));
                (w, h) = media_size(&self.vault.path(&rel), 340);
            }
            What::Preview(pid) => {
                if !self.user {
                    return Err(Error::Invalid(
                        "Publish a preview with `inl preview`; it goes on its project's board by itself."
                            .into(),
                    ));
                }
                let Some(p) = self.vault.read_preview(pid) else {
                    return Err(Error::NotFound(format!("There's no preview {pid}.")));
                };
                let Some(v) = p.latest() else {
                    return Err(Error::NotFound(format!("{pid} has no versions.")));
                };
                node.insert("type".into(), json!("file"));
                node.insert("file".into(), json!(v.file));
                set_inline(&mut node, "preview", Some(json!(p.id)));
                set_inline(&mut node, "by", Some(json!(p.from)));
                (w, h) = media_size(&v.path, 340);
                // To the right of everything, near the top, clear of the user's things.
                let n = match (n.x, n.y, self.bounds()) {
                    (None, None, Some((_, top, right, _))) => {
                        let (x, y) =
                            free_spot(&self.nodes(), (right + 48 + w / 2, top + h / 2), w, h);
                        NewNode {
                            x: Some(x as f64),
                            y: Some(y as f64),
                            ..n.clone()
                        }
                    }
                    _ => n.clone(),
                };
                return self.place_new(node, &n, frame, w, h, false);
            }
            What::Drawing(points) => {
                if !self.user {
                    return Err(Error::Invalid(
                        "Agents don't draw with the pen; add a shape or words instead.".into(),
                    ));
                }
                if points.is_empty() {
                    return Err(Error::Invalid("A drawing needs at least one point.".into()));
                }
                let (mut x0, mut y0) = (f32::MAX, f32::MAX);
                let (mut x1, mut y1) = (f32::MIN, f32::MIN);
                for &(x, y) in points {
                    (x0, y0) = (x0.min(x), y0.min(y));
                    (x1, y1) = (x1.max(x), y1.max(y));
                }
                let rel: Vec<(f32, f32)> = points.iter().map(|&(x, y)| (x - x0, y - y0)).collect();
                node.insert("type".into(), json!("text"));
                node.insert("text".into(), json!(""));
                set_inline(&mut node, "shape", Some(json!("draw")));
                set_inline(&mut node, "points", Some(points_json(&rel)));
                // Kept where it was drawn; the box round it is at least one unit.
                let n = NewNode {
                    x: Some(x0 as f64),
                    y: Some(y0 as f64),
                    w: Some(((x1 - x0) as f64).max(1.0)),
                    h: Some(((y1 - y0) as f64).max(1.0)),
                    what: What::Text(String::new()),
                    ..n.clone()
                };
                return self.place_new(node, &n, frame, 1, 1, false);
            }
            What::Text(s) | What::Box(s) | What::Circle(s) | What::Diamond(s) => {
                if !self.user && frame.is_none() {
                    return Err(Error::Invalid(
                        "Agents add words and shapes only inside a frame they made. Add a frame first.".into(),
                    ));
                }
                node.insert("type".into(), json!("text"));
                node.insert("text".into(), json!(s));
                (w, h) = match &n.what {
                    What::Text(s) => {
                        let size = n.ink.as_ref().map_or(TextSize::M, |i| i.size).units();
                        let longest = s.lines().map(|l| l.chars().count()).max().unwrap_or(0);
                        let lines = s.lines().count().max(1) as f32;
                        let w = if size > TextSize::M.units() {
                            (longest as f32 * size * 0.56 + 8.0).clamp(240.0, size * 24.0)
                        } else {
                            240.0
                        };
                        (w.round() as i64, (size * 1.4 * lines).round() as i64 + 8)
                    }
                    What::Box(_) => (200, 120),
                    _ => (160, 160),
                };
                match &n.what {
                    What::Box(_) => set_inline(&mut node, "shape", Some(json!("box"))),
                    What::Circle(_) => set_inline(&mut node, "shape", Some(json!("circle"))),
                    What::Diamond(_) => set_inline(&mut node, "shape", Some(json!("diamond"))),
                    _ => {}
                }
            }
            What::Frame(label) => {
                node.insert("type".into(), json!("group"));
                node.insert("label".into(), json!(one_line(label)));
                if n.open && self.user {
                    set_inline(&mut node, "open", Some(json!(true)));
                }
                (w, h) = (480, 360);
            }
            What::Image(_) | What::Url(_) => {
                return Err(Error::Invalid("Save the picture or website first.".into()));
            }
        }
        let is_frame = matches!(n.what, What::Frame(_));
        self.place_new(node, &n, frame, w, h, is_frame)
    }

    /// Sizes, places and stacks a new node, then keeps its undo.
    fn place_new(
        &mut self,
        mut node: Map<String, Value>,
        n: &NewNode,
        frame: Option<BoardNode>,
        mut w: i64,
        mut h: i64,
        is_frame: bool,
    ) -> Result<Option<String>> {
        let id = id_of_map(&node);
        let least = if matches!(n.what, What::Drawing(_)) || node_is_drawing(&node) {
            1
        } else {
            8
        };
        if let Some(v) = n.w {
            w = round(v).max(least);
        }
        if let Some(v) = n.h {
            h = round(v).max(least);
        }
        if let Some(ink) = &n.ink {
            ink.write(&mut node, false);
        }
        let (x, y) = self.choose_spot(n, frame.as_ref(), w, h);
        node.insert("x".into(), json!(x));
        node.insert("y".into(), json!(y));
        node.insert("width".into(), json!(w));
        node.insert("height".into(), json!(h));
        if !self.user {
            set_inline(&mut node, "by", Some(json!(self.agent)));
        }
        let nodes = &mut self.parts.nodes;
        if is_frame {
            // Frames sit under everything.
            let at = nodes
                .iter()
                .position(|v| v.get("type").and_then(Value::as_str) != Some("group"))
                .unwrap_or(nodes.len());
            nodes.insert(at, Value::Object(node));
        } else {
            nodes.push(Value::Object(node));
        }
        if let Some(fr) = &frame {
            self.grow_frame(&fr.id, x, y, w, h);
        }
        self.undo.push(BoardEdit::Remove { id: id.clone() });
        self.changed = true;
        Ok(Some(id))
    }

    fn choose_spot(&self, n: &NewNode, frame: Option<&BoardNode>, w: i64, h: i64) -> (i64, i64) {
        let asked = n.x.zip(n.y).map(|(x, y)| (round(x), round(y)));
        if let Some(fr) = frame {
            return match asked {
                Some((x, y))
                    if x >= fr.x && y >= fr.y && x + w <= fr.right() && y + h <= fr.bottom() =>
                {
                    (x, y)
                }
                _ => spot_in_frame(&self.nodes(), fr, w, h),
            };
        }
        if let Some((x, y)) = asked
            && (self.user || !self.nodes().iter().any(|o| o.overlaps(x, y, w, h)))
        {
            return (x, y);
        }
        match self.bounds() {
            None => (0, 0),
            // An agent's frame goes to the right of everything, clear of the user's things.
            Some((_, top, right, _)) if !self.user => (right + 80, top),
            Some((left, _, _, bottom)) => (left, bottom + 50),
        }
    }

    fn wait_in_tray(&mut self, item: &str) -> Result<Option<String>> {
        let mut tray = tray_of(&self.parts.meta);
        let on_board = self.nodes().iter().any(|o| {
            o.item
                .as_ref()
                .is_some_and(|i| i.eq_ignore_ascii_case(item))
        });
        if on_board || tray.iter().any(|e| e.item.eq_ignore_ascii_case(item)) {
            self.skipped
                .push(format!("{item} is already on this board."));
            return Ok(None);
        }
        tray.push(TrayEntry {
            item: item.to_string(),
            by: self.agent.clone(),
            at: now_rfc3339(),
        });
        self.parts.meta.insert("tray".into(), tray_json(&tray));
        self.to_place += 1;
        self.changed = true;
        Ok(None)
    }

    /// Fills a node for a thing and returns its size.
    fn thing_node(&self, node: &mut Map<String, Value>, t: &Thing) -> (i64, i64) {
        if let Some(url) = &t.url {
            node.insert("type".into(), json!("link"));
            node.insert("url".into(), json!(url));
            set_inline(node, "item", Some(json!(t.id)));
            return (300, 96);
        }
        node.insert("type".into(), json!("file"));
        let rel = t
            .path
            .as_ref()
            .and_then(|p| p.strip_prefix(self.vault.root()).ok())
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| format!("{NOTES_DIR}/{}", t.id));
        node.insert("file".into(), json!(rel));
        set_inline(node, "item", Some(json!(t.id)));
        thing_size(t)
    }

    /// An agent's frame grows to hold what it put in it.
    fn grow_frame(&mut self, frame: &str, x: i64, y: i64, w: i64, h: i64) {
        let Some((i, fr)) = self.find_node(frame) else {
            return;
        };
        let (r, btm) = (fr.right().max(x + w + 24), fr.bottom().max(y + h + 24));
        if let Some(o) = self.node_mut(i) {
            o.insert("width".into(), json!(r - fr.x));
            o.insert("height".into(), json!(btm - fr.y));
        }
    }

    fn place(&mut self, id: &str, to: [Option<f64>; 4]) -> Result<Option<String>> {
        let Some((i, n)) = self.find_node(id) else {
            return self.gone(id);
        };
        self.refuse_to_change(&n)?;
        let [x, y, w, h] = to;
        let next = (
            x.map_or(n.x, round),
            y.map_or(n.y, round),
            w.map_or(n.w, |v| round(v).max(8)),
            h.map_or(n.h, |v| round(v).max(8)),
        );
        if next == (n.x, n.y, n.w, n.h) {
            return Ok(None);
        }
        let (dx, dy) = (next.0 - n.x, next.1 - n.y);
        let Some(o) = self.node_mut(i) else {
            return Ok(None);
        };
        o.insert("x".into(), json!(next.0));
        o.insert("y".into(), json!(next.1));
        o.insert("width".into(), json!(next.2));
        o.insert("height".into(), json!(next.3));
        // A loose arrow's own points move with it.
        if let Some((a, z)) = &n.ends {
            let shift = |e: &End| match e {
                End::Point(px, py) => End::Point(px + dx, py + dy),
                other => other.clone(),
            };
            set_inline(o, "from", Some(shift(a).to_json()));
            set_inline(o, "to", Some(shift(z).to_json()));
        }
        self.undo.push(BoardEdit::Place {
            id: id.into(),
            x: Some(n.x as f64),
            y: Some(n.y as f64),
            w: Some(n.w as f64),
            h: Some(n.h as f64),
        });
        self.changed = true;
        Ok(None)
    }

    fn words(&mut self, id: &str, text: String) -> Result<Option<String>> {
        if let Some((i, e)) = self.find_edge(id) {
            self.refuse_unless_mine(&e.by, &format!("The arrow {id}"))?;
            let text = one_line(&text);
            if e.label == text {
                return Ok(None);
            }
            if let Some(o) = self.edge_mut(i) {
                if text.trim().is_empty() {
                    o.remove("label");
                } else {
                    o.insert("label".into(), json!(text));
                }
            }
            self.undo.push(BoardEdit::Words {
                id: id.into(),
                text: e.label,
            });
            self.changed = true;
            return Ok(None);
        }
        let Some((i, n)) = self.find_node(id) else {
            return self.gone(id);
        };
        self.refuse_to_change(&n)?;
        let key = match n.kind {
            NodeKind::Frame => "label",
            NodeKind::Text
            | NodeKind::Box
            | NodeKind::Circle
            | NodeKind::Diamond
            | NodeKind::Arrow => "text",
            other => {
                return Err(Error::Invalid(format!(
                    "A {} has no words of its own on a board.",
                    other.word()
                )));
            }
        };
        let text = if key == "label" {
            one_line(&text)
        } else {
            text
        };
        if n.text == text {
            return Ok(None);
        }
        if let Some(o) = self.node_mut(i) {
            o.insert(key.into(), json!(text));
        }
        self.undo.push(BoardEdit::Words {
            id: id.into(),
            text: n.text,
        });
        self.changed = true;
        Ok(None)
    }

    fn style(
        &mut self,
        id: &str,
        big: Option<bool>,
        color: Option<Option<String>>,
    ) -> Result<Option<String>> {
        let Some((i, n)) = self.find_node(id) else {
            return self.gone(id);
        };
        self.refuse_to_change(&n)?;
        if big.is_none_or(|b| b == n.big) && color.as_ref().is_none_or(|c| *c == n.color) {
            return Ok(None);
        }
        if let Some(o) = self.node_mut(i) {
            if let Some(b) = big {
                // Words that are larger than L stay as large as they are.
                if b != n.big {
                    set_inline(o, "size", b.then(|| json!("l")));
                }
            }
            match &color {
                Some(Some(c)) => {
                    o.insert("color".into(), json!(c));
                }
                Some(None) => {
                    o.remove("color");
                }
                None => {}
            }
        }
        self.undo.push(BoardEdit::Style {
            id: id.into(),
            big: big.map(|_| n.big),
            color: color.map(|_| n.color.clone()),
        });
        self.changed = true;
        Ok(None)
    }

    fn set_ink(&mut self, id: &str, ink: Ink) -> Result<Option<String>> {
        if let Some((i, e)) = self.find_edge(id) {
            self.refuse_unless_mine(&e.by, &format!("The arrow {id}"))?;
            if e.ink == ink {
                return Ok(None);
            }
            if let Some(o) = self.edge_mut(i) {
                ink.write(o, true);
            }
            self.undo.push(BoardEdit::Ink {
                id: id.into(),
                ink: e.ink,
            });
            self.changed = true;
            return Ok(None);
        }
        let Some((i, n)) = self.find_node(id) else {
            return self.gone(id);
        };
        self.refuse_to_change(&n)?;
        if n.ink == ink {
            return Ok(None);
        }
        if let Some(o) = self.node_mut(i) {
            ink.write(o, false);
        }
        self.undo.push(BoardEdit::Ink {
            id: id.into(),
            ink: n.ink,
        });
        self.changed = true;
        Ok(None)
    }

    /// The ids of every node, lowest first.
    fn stacking(&self) -> Vec<String> {
        self.parts
            .nodes
            .iter()
            .filter_map(id_of)
            .map(str::to_owned)
            .collect()
    }

    /// Frames stay under everything that isn't one, so a frame brought forward is over the
    /// other frames only.
    fn order(&mut self, ids: &[String], front: bool) -> Result<Option<String>> {
        for id in ids {
            let Some((_, n)) = self.find_node(id) else {
                return self.gone(id);
            };
            self.refuse_unless_mine(&n.by, &format!("{} {id}", n.kind.word()))?;
        }
        let was = self.stacking();
        let is_frame = |v: &Value| v.get("type").and_then(Value::as_str) == Some("group");
        let (mut frames, mut rest): (Vec<Value>, Vec<Value>) =
            std::mem::take(&mut self.parts.nodes)
                .into_iter()
                .partition(is_frame);
        for part in [&mut frames, &mut rest] {
            let (moved, stay): (Vec<Value>, Vec<Value>) = std::mem::take(part)
                .into_iter()
                .partition(|v| id_of(v).is_some_and(|i| ids.iter().any(|x| x == i)));
            *part = if front {
                stay.into_iter().chain(moved).collect()
            } else {
                moved.into_iter().chain(stay).collect()
            };
        }
        frames.append(&mut rest);
        self.parts.nodes = frames;
        if self.stacking() != was {
            self.undo.push(BoardEdit::Restack { ids: was });
            self.changed = true;
        }
        Ok(None)
    }

    fn restack(&mut self, ids: &[String]) -> Result<Option<String>> {
        if !self.user {
            return Err(Error::Invalid(
                "Only the user's own undo puts things back.".into(),
            ));
        }
        let was = self.stacking();
        let place: HashMap<&str, usize> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        self.parts.nodes.sort_by_key(|v| {
            id_of(v)
                .and_then(|i| place.get(i).copied())
                .unwrap_or(usize::MAX)
        });
        if self.stacking() != was {
            self.undo.push(BoardEdit::Restack { ids: was });
            self.changed = true;
        }
        Ok(None)
    }

    fn lock(&mut self, id: &str, on: bool) -> Result<Option<String>> {
        let Some((i, n)) = self.find_node(id) else {
            return self.gone(id);
        };
        self.refuse_unless_mine(&n.by, &format!("{} {id}", n.kind.word()))?;
        if n.locked == on {
            return Ok(None);
        }
        if let Some(o) = self.node_mut(i) {
            set_inline(o, "lock", on.then_some(json!(true)));
        }
        self.undo.push(BoardEdit::Lock {
            id: id.into(),
            on: !on,
        });
        self.changed = true;
        Ok(None)
    }

    fn crop(&mut self, id: &str, crop: Option<Crop>) -> Result<Option<String>> {
        let Some((i, n)) = self.find_node(id) else {
            return self.gone(id);
        };
        self.refuse_to_change(&n)?;
        if n.kind != NodeKind::Picture {
            return Err(Error::Invalid("Only a picture can be cropped.".into()));
        }
        let crop = crop.and_then(sound_crop);
        if crop == n.crop {
            return Ok(None);
        }
        if let Some(o) = self.node_mut(i) {
            set_inline(o, "crop", crop.as_ref().map(crop_json));
        }
        self.undo.push(BoardEdit::Crop {
            id: id.into(),
            crop: n.crop,
        });
        self.changed = true;
        Ok(None)
    }

    fn paste(&mut self, copy: BoardCopy, dx: f64, dy: f64) -> Result<Option<String>> {
        if !self.user {
            return Err(Error::Invalid(
                "Agents add things one by one; copying is the user's.".into(),
            ));
        }
        let (dx, dy) = (round(dx), round(dy));
        let mut taken = self.taken();
        let mut new_ids: HashMap<String, String> = HashMap::new();
        for id in copy.nodes.iter().chain(&copy.edges).filter_map(id_of) {
            let new = short_id(&taken);
            taken.insert(new.clone());
            new_ids.insert(id.to_owned(), new);
        }
        let mut frames = Vec::new();
        for mut v in copy.nodes {
            let Some(n) = read_node(&v) else { continue };
            let (Some(o), Some(id)) = (v.as_object_mut(), new_ids.get(&n.id)) else {
                continue;
            };
            o.insert("id".into(), json!(id));
            o.insert("x".into(), json!(n.x + dx));
            o.insert("y".into(), json!(n.y + dy));
            set_inline(o, "by", None);
            set_inline(o, "lock", None);
            if let Some((a, z)) = &n.ends {
                let moved = |e: &End| match e {
                    End::Point(x, y) => End::Point(x + dx, y + dy),
                    // `copy_from_board` keeps only ends that came along.
                    End::Node(i) => End::Node(new_ids.get(i).cloned().unwrap_or(i.clone())),
                };
                set_inline(o, "from", Some(moved(a).to_json()));
                set_inline(o, "to", Some(moved(z).to_json()));
            }
            self.made.push(id.clone());
            self.undo.push(BoardEdit::Remove { id: id.clone() });
            if n.kind == NodeKind::Frame {
                frames.push(v);
            } else {
                self.parts.nodes.push(v);
            }
        }
        // Frames sit under everything.
        let at = self
            .parts
            .nodes
            .iter()
            .position(|v| v.get("type").and_then(Value::as_str) != Some("group"))
            .unwrap_or(self.parts.nodes.len());
        self.parts.nodes.splice(at..at, frames);
        for mut v in copy.edges {
            let Some(e) = read_edge(&v) else { continue };
            let (Some(id), Some(from), Some(to)) =
                (new_ids.get(&e.id), new_ids.get(&e.from), new_ids.get(&e.to))
            else {
                continue;
            };
            if let Some(o) = v.as_object_mut() {
                o.insert("id".into(), json!(id));
                o.insert("fromNode".into(), json!(from));
                o.insert("toNode".into(), json!(to));
                set_inline(o, "by", None);
            }
            self.parts.edges.push(v);
        }
        self.changed |= !self.made.is_empty();
        Ok(None)
    }

    fn flip(&mut self, id: &str) -> Result<Option<String>> {
        if let Some((i, e)) = self.find_edge(id) {
            self.refuse_unless_mine(&e.by, &format!("The arrow {id}"))?;
            if let Some(o) = self.edge_mut(i) {
                o.insert("fromNode".into(), json!(e.to));
                o.insert("toNode".into(), json!(e.from));
                // Sides belong to their ends.
                let (fs, ts) = (o.remove("fromSide"), o.remove("toSide"));
                if let Some(s) = ts {
                    o.insert("fromSide".into(), s);
                }
                if let Some(s) = fs {
                    o.insert("toSide".into(), s);
                }
            }
        } else {
            let Some((i, n)) = self
                .find_node(id)
                .filter(|(_, n)| n.kind == NodeKind::Arrow)
            else {
                return self.gone(id);
            };
            self.refuse_unless_mine(&n.by, &format!("The arrow {id}"))?;
            let Some((a, z)) = n.ends else {
                return Ok(None);
            };
            if let Some(o) = self.node_mut(i) {
                set_inline(o, "from", Some(z.to_json()));
                set_inline(o, "to", Some(a.to_json()));
            }
        }
        self.undo.push(BoardEdit::Flip { id: id.into() });
        self.changed = true;
        Ok(None)
    }

    fn remove(&mut self, id: &str) -> Result<Option<String>> {
        if let Some((i, e)) = self.find_edge(id) {
            self.refuse_unless_mine(&e.by, &format!("The arrow {id}"))?;
            let v = self.parts.edges.remove(i);
            self.undo.push(BoardEdit::Restore {
                nodes: vec![],
                edges: vec![v],
            });
            self.changed = true;
            return Ok(None);
        }
        let Some((i, n)) = self.find_node(id) else {
            return self.gone(id);
        };
        self.refuse_to_change(&n)?;
        let mut nodes = vec![(i, self.parts.nodes.remove(i))];
        // Arrows to it go too. A loose arrow from it keeps its other end and stays.
        let mut gone = Vec::new();
        self.parts.edges.retain(|v| {
            let hit = ["fromNode", "toNode"]
                .iter()
                .any(|k| v.get(k).and_then(Value::as_str) == Some(id));
            if hit {
                gone.push(v.clone());
            }
            !hit
        });
        let (cx, cy) = (n.x + n.w / 2, n.y + n.h / 2);
        for (k, v) in self.parts.nodes.iter_mut().enumerate() {
            let ends: Vec<&str> = ["from", "to"]
                .into_iter()
                .filter(|end| {
                    v.get("inline")
                        .and_then(|i| i.get(*end))
                        .and_then(Value::as_str)
                        == Some(id)
                })
                .collect();
            if ends.is_empty() {
                continue;
            }
            nodes.push((k, v.clone()));
            if let Some(o) = v.as_object_mut() {
                for end in ends {
                    set_inline(o, end, Some(json!([cx, cy])));
                }
            }
        }
        self.undo.push(BoardEdit::Restore { nodes, edges: gone });
        self.changed = true;
        Ok(None)
    }

    fn connect(
        &mut self,
        from: End,
        to: End,
        label: Option<String>,
        ink: Option<Ink>,
    ) -> Result<Option<String>> {
        let mut points = Vec::new();
        for end in [&from, &to] {
            match end {
                End::Node(id) => match self.find_node(id) {
                    Some((_, n)) => points.push((n.x + n.w / 2, n.y + n.h / 2)),
                    None => return self.gone(id),
                },
                End::Point(x, y) => points.push((*x, *y)),
            }
        }
        if from.node().is_some() && from.node() == to.node() {
            return Err(Error::Invalid(
                "An arrow joins two different things.".into(),
            ));
        }
        let id = short_id(&self.taken());
        let label = label.map(|l| one_line(l.trim())).filter(|l| !l.is_empty());
        if let (End::Node(a), End::Node(z)) = (&from, &to) {
            let mut e = Map::new();
            e.insert("id".into(), json!(id));
            e.insert("fromNode".into(), json!(a));
            e.insert("toNode".into(), json!(z));
            if let Some(l) = &label {
                e.insert("label".into(), json!(l));
            }
            if !self.user {
                set_inline(&mut e, "by", Some(json!(self.agent)));
            }
            if let Some(ink) = &ink {
                ink.write(&mut e, true);
            }
            self.parts.edges.push(Value::Object(e));
        } else {
            if !self.user {
                return Err(Error::Invalid(
                    "Agents join two things with an arrow; it can't end in empty space.".into(),
                ));
            }
            let (p, q) = (points[0], points[1]);
            let mut o = Map::new();
            o.insert("id".into(), json!(id));
            o.insert("type".into(), json!("text"));
            o.insert("text".into(), json!(label.clone().unwrap_or_default()));
            o.insert("x".into(), json!(p.0.min(q.0)));
            o.insert("y".into(), json!(p.1.min(q.1)));
            o.insert("width".into(), json!((p.0 - q.0).abs().max(1)));
            o.insert("height".into(), json!((p.1 - q.1).abs().max(1)));
            set_inline(&mut o, "shape", Some(json!("arrow")));
            set_inline(&mut o, "from", Some(from.to_json()));
            set_inline(&mut o, "to", Some(to.to_json()));
            if let Some(ink) = &ink {
                ink.write(&mut o, false);
            }
            self.parts.nodes.push(Value::Object(o));
        }
        self.undo.push(BoardEdit::Remove { id: id.clone() });
        self.changed = true;
        Ok(Some(id))
    }

    fn restore(&mut self, nodes: Vec<(usize, Value)>, edges: Vec<Value>) -> Result<Option<String>> {
        if !self.user {
            return Err(Error::Invalid(
                "Only the user's own undo puts things back.".into(),
            ));
        }
        let mut added = Vec::new();
        for (at, v) in nodes {
            let Some(id) = id_of(&v).map(str::to_owned) else {
                continue;
            };
            match self.parts.nodes.iter().position(|o| id_of(o) == Some(&id)) {
                Some(i) => self.parts.nodes[i] = v,
                None => {
                    let at = at.min(self.parts.nodes.len());
                    self.parts.nodes.insert(at, v);
                    added.push(id);
                }
            }
        }
        let ids = self.taken();
        for v in edges {
            let Some(e) = read_edge(&v) else {
                continue;
            };
            if !ids.contains(&e.id) && ids.contains(&e.from) && ids.contains(&e.to) {
                self.parts.edges.push(v);
                added.push(e.id);
            }
        }
        for id in added {
            self.undo.push(BoardEdit::Remove { id });
        }
        self.changed = true;
        Ok(None)
    }

    fn take_from_tray(
        &mut self,
        item: &str,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    ) -> Result<Option<String>> {
        if !self.user {
            return Err(Error::Invalid(
                "Only the user puts things from To place on the board.".into(),
            ));
        }
        let tray = tray_of(&self.parts.meta);
        let Some(entry) = tray
            .iter()
            .find(|t| t.item.eq_ignore_ascii_case(item))
            .cloned()
        else {
            self.skipped
                .push(format!("{item} isn't waiting in To place."));
            return Ok(None);
        };
        let left: Vec<TrayEntry> = tray
            .into_iter()
            .filter(|t| !t.item.eq_ignore_ascii_case(item))
            .collect();
        self.parts.meta.insert("tray".into(), tray_json(&left));
        self.changed = true;
        // Gone from Inline since: off To place, or it would wait there for ever.
        if self.thing(item).is_none() {
            self.skipped.push(format!(
                "{item} isn't in Inline any more, so it's off To place."
            ));
            self.undo.push(BoardEdit::BackToTray { entry });
            return Ok(None);
        }
        // No size: the thing's own.
        let n = NewNode::new(What::Item(item.into())).at(x, y);
        let made = self.add(if w > 0.0 && h > 0.0 { n.size(w, h) } else { n })?;
        // Undone, it goes back to To place, not out of the board altogether.
        self.undo.push(BoardEdit::BackToTray { entry });
        Ok(made)
    }

    fn set_seen(&mut self, mut items: Vec<String>) -> Result<Option<String>> {
        if !self.user {
            return Err(Error::Invalid("Only the user's app keeps this.".into()));
        }
        items.sort();
        items.dedup();
        let now = json!(items);
        if self.parts.meta.get("seen") != Some(&now) {
            self.parts.meta.insert("seen".into(), now);
            self.changed = true;
        }
        Ok(None)
    }

    fn set_next(&mut self, ink: Ink) -> Result<Option<String>> {
        if !self.user {
            return Err(Error::Invalid("Only the user's app keeps this.".into()));
        }
        let mut o = Map::new();
        ink.write(&mut o, false);
        let now = (!o.is_empty()).then_some(Value::Object(o));
        if self.parts.meta.get("next") != now.as_ref() {
            match now {
                Some(v) => {
                    self.parts.meta.insert("next".into(), v);
                }
                None => {
                    self.parts.meta.remove("next");
                }
            }
            self.changed = true;
        }
        Ok(None)
    }

    fn back_to_tray(&mut self, entry: TrayEntry) -> Result<Option<String>> {
        if !self.user {
            return Err(Error::Invalid(
                "Agents add to To place by adding the item.".into(),
            ));
        }
        let mut tray = tray_of(&self.parts.meta);
        if !tray
            .iter()
            .any(|t| t.item.eq_ignore_ascii_case(&entry.item))
        {
            tray.push(entry);
            self.parts.meta.insert("tray".into(), tray_json(&tray));
            self.changed = true;
        }
        Ok(None)
    }
}

/// What a board can take from at its side: a place's pictures, or Saved.
#[derive(Debug, Clone)]
pub struct Shelf {
    pub title: String,
    /// `profile:<name>` or `project:<name>`. None: Saved.
    pub about: Option<String>,
    /// Newest first.
    pub things: Vec<Thing>,
}

impl Vault {
    /// Every profile and project that has pictures, then Saved. For the user.
    pub fn shelves(&self) -> Vec<Shelf> {
        if !self.caller_is_user() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let profiles = self.profile_names().unwrap_or_default();
        let places = profiles
            .into_iter()
            .filter_map(|n| {
                let title = format!("{} references", self.load(&n).ok()?.title());
                Some((Target::Profile(n), title))
            })
            .chain(self.projects().0.into_iter().map(|p| {
                let title = format!("{} pictures", p.title());
                (Target::Project(p.name), title)
            }));
        for (target, title) in places {
            let ids: Vec<String> = self
                .place_pictures(&target)
                .unwrap_or_default()
                .into_iter()
                .rev()
                .map(|p| p.id)
                .collect();
            let things = self.shelf_things(ids);
            if !things.is_empty() {
                out.push(Shelf {
                    title,
                    about: Some(target.to_string()),
                    things,
                });
            }
        }
        let mut saved = self.saved_items();
        saved.sort_by_key(|n| std::cmp::Reverse(n.created()));
        let things = self.shelf_things(saved.into_iter().map(|n| n.id).collect());
        if !things.is_empty() {
            out.push(Shelf {
                title: "Saved".into(),
                about: None,
                things,
            });
        }
        out
    }

    fn shelf_things(&self, ids: Vec<String>) -> Vec<Thing> {
        let mut found = self.things(&ids);
        ids.iter()
            .filter_map(|i| found.remove(&i.to_ascii_uppercase()))
            .collect()
    }
}

/// One picture that belongs to a profile or project, and the group a grid shows it in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacePicture {
    pub id: String,
    pub group: &'static str,
}

impl Vault {
    /// The pictures that belong to a profile (its References, in the grid's order) or a
    /// project (the saved pictures about it), oldest first.
    pub fn place_pictures(&self, target: &Target) -> Result<Vec<PlacePicture>> {
        match target {
            Target::Profile(name) => {
                let p = self.load(name)?;
                Ok(self
                    .profile_photos(&p)
                    .into_iter()
                    .map(|ph| PlacePicture {
                        id: ph.id,
                        group: match ph.kind {
                            crate::PhotoKind::Disliked => "You don't",
                            crate::PhotoKind::Liked => "You like",
                            crate::PhotoKind::Reference => "References",
                        },
                    })
                    .collect())
            }
            Target::Project(name) => {
                self.project(name)?;
                let mut notes = self.saved_pictures_about(target);
                notes.sort_by(|a, b| a.created().cmp(&b.created()).then(a.id.cmp(&b.id)));
                Ok(notes
                    .into_iter()
                    .map(|n| PlacePicture {
                        id: n.id,
                        group: "Pictures",
                    })
                    .collect())
            }
            _ => Err(Error::Invalid(
                "Only a profile or a project has its own board.".into(),
            )),
        }
    }

    /// The board a profile's or project's pictures live on: the first board about it, by name.
    /// When there's none it's made, with every picture laid out in rows under its group's name.
    /// After that, pictures that arrive wait in To place. For the user.
    pub fn place_board(&self, target: &Target) -> Result<Board> {
        if !self.caller_is_user() {
            return Err(Error::Invalid(
                "Only the user opens a place's board this way.".into(),
            ));
        }
        let about = target.to_string();
        let pictures = self.place_pictures(target)?;
        let found = self
            .boards()
            .into_iter()
            .filter(|b| b.is_place_board(&about))
            .min_by(|a, b| a.slug.cmp(&b.slug));
        let Some(found) = found else {
            let title = match target {
                Target::Profile(n) => format!("{} references", self.load(n)?.title()),
                Target::Project(n) => format!("{} pictures", self.project(n)?.title()),
                _ => unreachable!("place_pictures takes only a profile or a project"),
            };
            let b = self.new_board_as(PLACED, &title, Some(&about), None)?;
            let ids: Vec<String> = pictures.iter().map(|p| p.id.clone()).collect();
            let things = self.board_things_for_ids(&ids).unwrap_or_default();
            let mut edits = first_layout(&pictures, &things);
            if edits.is_empty() {
                return Ok(b);
            }
            edits.push(BoardEdit::Seen { items: ids });
            return Ok(self.edit_board_as(PLACED, &b.slug, edits)?.board);
        };
        let b = self.find_board(&found.slug)?;
        // Pictures the board already has, or was given and the user took off, stay as they are.
        let have: HashSet<String> = b
            .item_ids()
            .into_iter()
            .chain(b.seen.iter().cloned())
            .map(|i| i.to_ascii_uppercase())
            .collect();
        let ids: Vec<String> = pictures.iter().map(|p| p.id.clone()).collect();
        let mut edits: Vec<BoardEdit> = pictures
            .into_iter()
            .filter(|p| !have.contains(&p.id.to_ascii_uppercase()))
            .map(|p| BoardEdit::Wait { item: p.id })
            .collect();
        // Previews it was given stay seen, so one the user took off doesn't come back.
        let previews: Vec<String> = b
            .seen
            .iter()
            .filter(|i| self.read_preview(i).is_some())
            .cloned()
            .collect();
        let mut seen: Vec<String> = ids.iter().cloned().chain(previews).collect();
        seen.sort();
        let mut was = b.seen.clone();
        was.sort();
        if edits.is_empty() && seen == was {
            return Ok(b);
        }
        edits.push(BoardEdit::Seen { items: seen });
        Ok(self.edit_board_as(PLACED, &b.slug, edits)?.board)
    }
}

/// The log's word for what Inline does to a place's board on its own when you open it, so
/// neither History nor Ctrl+Z takes it for something you did.
pub(crate) const PLACED: &str = "place_board";

/// A new place board's first layout: each group's name, then its pictures in rows of one
/// height, as wide as a screen, oldest first.
fn first_layout(pictures: &[PlacePicture], things: &HashMap<String, Thing>) -> Vec<BoardEdit> {
    const ROW_H: i64 = 220;
    const GAP: i64 = 24;
    const ROW_W: i64 = 1400;
    let mut edits = Vec::new();
    let mut y = 0;
    let mut groups: Vec<&'static str> = Vec::new();
    for p in pictures {
        if !groups.contains(&p.group) {
            groups.push(p.group);
        }
    }
    let named = groups.len() > 1;
    for g in groups {
        let here: Vec<(&PlacePicture, &Thing)> = pictures
            .iter()
            .filter(|p| p.group == g)
            .filter_map(|p| Some((p, things.get(&p.id.to_ascii_uppercase())?)))
            .collect();
        if here.is_empty() {
            continue;
        }
        if named {
            edits.push(BoardEdit::Add(
                NewNode::new(What::Text(g.to_string()))
                    .at(0.0, y as f64)
                    .size(400.0, 40.0),
            ));
            y += 40 + GAP / 2;
        }
        let mut x = 0;
        for (p, t) in here {
            let (tw, th) = thing_size(t);
            let w = (ROW_H * tw / th.max(1)).clamp(ROW_H / 3, ROW_W);
            if x > 0 && x + w > ROW_W {
                x = 0;
                y += ROW_H + GAP;
            }
            edits.push(BoardEdit::Add(
                NewNode::new(What::Item(p.id.clone()))
                    .at(x as f64, y as f64)
                    .size(w as f64, ROW_H as f64),
            ));
            x += w + GAP;
        }
        y += ROW_H + GAP * 3;
    }
    edits
}

/// The size a thing takes on a board when put on at its own size.
pub fn thing_size(t: &Thing) -> (i64, i64) {
    if t.url.is_some() {
        (300, 96)
    } else if t.note {
        (300, 220)
    } else {
        t.path.as_ref().map_or((340, 240), |p| media_size(p, 340))
    }
}

/// The top left of the free spot nearest to `centre` for something `w` by `h`, clear of
/// everything on the board by a small gap. Looks outward in rings, and gives up far out.
pub fn free_spot(nodes: &[BoardNode], centre: (i64, i64), w: i64, h: i64) -> (i64, i64) {
    const GAP: i64 = 24;
    let solid: Vec<&BoardNode> = nodes.iter().filter(|n| n.kind != NodeKind::Arrow).collect();
    let start = (centre.0 - w / 2, centre.1 - h / 2);
    let free = |x: i64, y: i64| {
        !solid
            .iter()
            .any(|n| n.overlaps(x - GAP, y - GAP, w + 2 * GAP, h + 2 * GAP))
    };
    let step = 24;
    for ring in 0..160_i64 {
        let mut best: Option<(i64, (i64, i64))> = None;
        for i in -ring..=ring {
            for (dx, dy) in [(i, -ring), (i, ring), (-ring, i), (ring, i)] {
                let (x, y) = (start.0 + dx * step, start.1 + dy * step);
                let d = dx * dx + dy * dy;
                if best.is_none_or(|(b, _)| d < b) && free(x, y) {
                    best = Some((d, (x, y)));
                }
            }
        }
        if let Some((_, at)) = best {
            return at;
        }
    }
    start
}

/// A free spot inside a frame for something `w` by `h`, in rows from the top left.
fn spot_in_frame(nodes: &[BoardNode], fr: &BoardNode, w: i64, h: i64) -> (i64, i64) {
    let inside: Vec<&BoardNode> = nodes.iter().filter(|n| fr.holds(n)).collect();
    let (pad, top) = (24, 56);
    let mut y = fr.y + top;
    while y < fr.bottom() + 4000 {
        let mut x = fr.x + pad;
        while x + w <= fr.right().max(fr.x + pad + w) {
            if !inside.iter().any(|n| n.overlaps(x, y, w, h)) {
                return (x, y);
            }
            x += 24;
        }
        y += 24;
    }
    (fr.x + pad, fr.bottom() + 24)
}

/// A picture's size on a board: `width` wide, keeping its shape.
fn media_size(path: &std::path::Path, width: i64) -> (i64, i64) {
    match crate::markup::image_size(path) {
        Ok((w, h)) if w > 0 && h > 0 => {
            (width, (width as f64 * h as f64 / w as f64).round() as i64)
        }
        _ => (width, (width * 3) / 4),
    }
}

fn render_text(v: &Vault, b: &Board, things: &HashMap<String, Thing>) -> String {
    let mut out = format!("# {} (board {})\n", b.title, b.slug);
    let about = b
        .about_target()
        .map(|t| format!("About {}. ", v.about_label(&t)))
        .unwrap_or_default();
    out.push_str(&format!(
        "{about}{}\n",
        if b.shared {
            if b.nodes.iter().any(|n| n.open) {
                "Shared with agents: put things in the frames marked open, by name or id. Anything else waits in To place."
            } else {
                "Shared with agents: you may add to To place, or to a frame you made."
            }
        } else {
            "Private."
        }
    ));
    let label = |n: &BoardNode| -> String {
        let thing = n
            .item
            .as_ref()
            .and_then(|i| things.get(&i.to_ascii_uppercase()));
        match (n.kind, thing) {
            (NodeKind::Frame, _) => format!("Frame \"{}\"", truncate(&n.text, 80)),
            (NodeKind::Text | NodeKind::Box | NodeKind::Circle | NodeKind::Arrow, _) => {
                let words = truncate(&one_line(&n.text), 120);
                if words.is_empty() {
                    n.kind.word().to_string()
                } else {
                    format!("{} \"{words}\"", n.kind.word())
                }
            }
            (k, Some(t)) => {
                let mut s = format!("{} \"{}\" (get {})", k.word(), truncate(&t.title, 80), t.id);
                if let Some(u) = &t.url {
                    s.push_str(&format!(" {u}"));
                }
                if k == NodeKind::Picture
                    && let Some(words) = t.path.as_deref().and_then(|p| v.marks_words_for(p))
                {
                    s.push_str(&format!(". {}", words.trim_end_matches('.')));
                }
                s
            }
            (k, None) => match &n.item {
                Some(i) => format!("{} {i}, missing", k.word()),
                None => format!(
                    "{} {}",
                    k.word(),
                    n.file.as_deref().or(n.url.as_deref()).unwrap_or("")
                ),
            },
        }
    };
    if b.nodes.is_empty() {
        out.push_str("\nNothing on it yet.\n");
    } else {
        out.push_str("\n## On the board\n");
        let mut order: Vec<&BoardNode> = b.nodes.iter().collect();
        order.sort_by_key(|n| (n.y / 40, n.x));
        for n in order {
            let mut line = format!(
                "- {}: {} at {},{} size {}x{}",
                n.id,
                label(n),
                n.x,
                n.y,
                n.w,
                n.h
            );
            if n.open {
                line.push_str(", open");
            }
            if n.locked {
                line.push_str(", locked");
            }
            if let Some([x, y, w, h]) = n.crop {
                let pc = |v: f32| (v * 100.0).round();
                line.push_str(&format!(
                    ", shows only the part from {}%,{}% that is {}% wide and {}% tall",
                    pc(x),
                    pc(y),
                    pc(w),
                    pc(h)
                ));
            }
            if n.kind.takes_words() && !n.text.trim().is_empty() {
                let usual = if n.kind == NodeKind::Frame {
                    TextSize::FRAME
                } else {
                    TextSize::M
                };
                if n.ink.size != usual {
                    line.push_str(&format!(", words {} high", n.ink.size.units()));
                }
            }
            if n.kind == NodeKind::Frame {
                let inside: Vec<&str> = b
                    .nodes
                    .iter()
                    .filter(|o| n.holds(o))
                    .map(|o| o.id.as_str())
                    .collect();
                if !inside.is_empty() {
                    line.push_str(&format!(", holds {}", inside.join(" ")));
                }
            }
            if let Some(by) = &n.by {
                line.push_str(&format!(", added by {by}"));
            }
            out.push_str(&line);
            out.push('\n');
        }
    }
    let arrows: Vec<String> = b
        .edges
        .iter()
        .map(|e| {
            let words = if e.label.is_empty() {
                String::new()
            } else {
                format!(" \"{}\"", truncate(&e.label, 80))
            };
            format!("- {}: {} -> {}{words}", e.id, e.from, e.to)
        })
        .collect();
    if !arrows.is_empty() {
        out.push_str("\n## Arrows\n");
        out.push_str(&arrows.join("\n"));
        out.push('\n');
    }
    if !b.tray.is_empty() {
        out.push_str("\n## To place\n");
        for t in &b.tray {
            let name = things
                .get(&t.item.to_ascii_uppercase())
                .map(|t| t.title.clone())
                .unwrap_or_default();
            out.push_str(&format!(
                "- {} \"{}\" from {}\n",
                t.item,
                truncate(&name, 80),
                t.by
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_spec_example_kinds() {
        let v = json!({
            "nodes": [
                {"id":"g","type":"group","x":0,"y":0,"width":500,"height":400,"label":"Lighting"},
                {"id":"t","type":"text","x":10,"y":10,"width":100,"height":40,"text":"hi"},
                {"id":"p","type":"file","x":10,"y":60,"width":100,"height":80,"file":"notes/a/b.PNG"},
                {"id":"l","type":"link","x":10,"y":160,"width":100,"height":80,"url":"https://x.dev"},
                {"id":"s","type":"text","x":200,"y":10,"width":100.4,"height":40,"text":"","inline":{"shape":"circle"}},
                {"id":"a","type":"text","x":0,"y":0,"width":1,"height":1,"text":"","inline":{"shape":"arrow","from":"t","to":[300,300]}}
            ],
            "edges": [{"id":"e","fromNode":"t","toNode":"p","label":"this"}]
        });
        let b = read_board("x", &v, None);
        let kinds: Vec<NodeKind> = b.nodes.iter().map(|n| n.kind).collect();
        assert_eq!(
            kinds,
            [
                NodeKind::Frame,
                NodeKind::Text,
                NodeKind::Picture,
                NodeKind::Website,
                NodeKind::Circle,
                NodeKind::Arrow
            ]
        );
        assert_eq!(b.nodes[4].w, 100);
        assert_eq!(
            b.nodes[5].ends,
            Some((End::Node("t".into()), End::Point(300, 300)))
        );
        assert!(b.nodes[0].holds(&b.nodes[1]));
        assert_eq!(b.edges[0].label, "this");
        assert!(!b.shared);
    }

    #[test]
    fn a_board_from_elsewhere_stays_in_bounds() {
        let file = |f: &str| json!({"id":"p","type":"file","x":1e300,"y":-1e300,"width":1e300,"height":0,"file":f});
        for away in [
            "../../outside.png",
            "C:/Users/pic.png",
            "//127.0.0.1/share/x.png",
            r"\\127.0.0.1\share\x.png",
            "/x.png",
        ] {
            let b = read_board("x", &json!({"nodes": [file(away)]}), None);
            assert_eq!(b.nodes[0].file, None, "{away}");
        }
        let b = read_board("x", &json!({"nodes": [file("notes/a.png")]}), None);
        let n = &b.nodes[0];
        assert_eq!(n.file.as_deref(), Some("notes/a.png"));
        assert_eq!((n.x, n.y, n.w, n.h), (FAR, -FAR, FAR, 1));
    }
}
