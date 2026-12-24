//! The sidebar: one column for getting anywhere. Home at the top, then your
//! projects and profiles, each by its own picture and name, then the library of things
//! that belong to no one place (Knock, notes, saved things, boards, plugins) as keys with
//! their icons, two beside each other, and Settings at the foot.
//!
//! That's how it starts. Hold a row or a heading and drag it to put it anywhere; a
//! right-click bookmarks it, which takes it to the top of its group, or hides it (side.rs has
//! the order, side_motion.rs the movement). Each group folds away under its arrow, and so does
//! a profile with others inside it, keeping the place you're in and the bookmarks. The name over Projects and Profiles opens the page of every one of them.
//!
//! Its names can be hidden: it then narrows to the pictures and icons alone, each with its
//! name as a tooltip. A board or a note is reached from its place or from the library, so
//! there is no second list beside the page.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, ElementId, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Render, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Transformation, Window, deferred, div, percentage, point,
    prelude::FluentBuilder, svg,
};

use crate::assets;
use crate::components::side_cover::{self as cover, Cover};
use crate::components::side_motion::{self as moves, Landing, SideMotion, Tiles};
use crate::components::{
    Button, ButtonKind, ClickHandler, icon_button, keyboard_target, motion, raised, sunk,
    tooltip_view,
};
use crate::tabs::Address;
use crate::theme::{self, Palette, TextStyled};

/// A click on somewhere to go.
pub type GoHandler = Rc<dyn Fn(&Address, How, &mut Window, &mut App) + 'static>;
/// A right-click on somewhere to go.
pub type GoMenuHandler = Rc<dyn Fn(&Address, &MouseDownEvent, &mut Window, &mut App) + 'static>;
/// A press on the sidebar's edge, which starts dragging it wider or narrower.
pub type ResizeHandler = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>;
/// A right-click in the sidebar: on a row or a heading, by its key, or on its empty part.
pub type SideMenuHandler =
    Rc<dyn Fn(Option<&str>, &MouseDownEvent, &mut Window, &mut App) + 'static>;
/// A held row or heading let go of, by its key, and where it lands.
pub type DropHandler = Rc<dyn Fn(&str, &Landing, &mut Window, &mut App) + 'static>;
/// The + of a category you made, by its key.
pub type OwnHandler = Rc<dyn Fn(&str, &ClickEvent, &mut Window, &mut App) + 'static>;

/// Something done to a row or a heading, by its key.
pub type KeyHandler = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;
/// What the sidebar keeps between frames about what's moving in it.
pub type SideMoves = Rc<RefCell<SideMotion>>;

/// Where a click opens something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Here,
    NewTab,
    /// A tab of its own that doesn't come forward.
    Behind,
}

/// Makes any element open an address: a click opens it here, Ctrl+click in a new tab, the
/// middle button behind this one, and a right-click offers what can be done with it.
pub fn goes_to<E>(el: E, address: Address, go: Option<GoHandler>, menu: Option<GoMenuHandler>) -> E
where
    E: StatefulInteractiveElement + FluentBuilder,
{
    let (middle_at, middle) = (address.clone(), go.clone());
    let menu_at = address.clone();
    el.when_some(go, |el, f| {
        el.on_click(move |ev, window, cx| {
            let how = if ev.modifiers().control {
                How::NewTab
            } else {
                How::Here
            };
            f(&address, how, window, cx)
        })
    })
    .when_some(middle, |el, f| {
        el.on_mouse_down(MouseButton::Middle, move |_, window, cx| {
            f(&middle_at, How::Behind, window, cx)
        })
    })
    .when_some(menu, |el, f| {
        el.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
            f(&menu_at, ev, window, cx)
        })
    })
}

/// Design px. The sidebar with its names hidden.
const BARE_PX: f32 = 60.0;
/// What stands before a name is this wide, whatever it is, so names line up. A cover fills it.
const LEAD_PX: f32 = 38.0;
/// The raised square with a place's letter, beside its name and alone.
const LETTER_PX: f32 = 22.0;
const LETTER_ALONE_PX: f32 = 30.0;
/// The key a place sits in when the names are hidden.
const BARE_KEY_W: f32 = 42.0;
/// A row: its left padding, the gap after its picture, its right padding.
const ROW_PAD_L: f32 = 8.0;
const ROW_GAP: f32 = 10.0;
/// The bookmark beside a bookmarked place's name.
const MARK_PX: f32 = 12.0;
const ROW_PAD_R: f32 = 10.0;
/// The arrow of a row with others inside it, which stands a little into the right padding.
const ARROW_PX: f32 = 22.0;
const ARROW_OUT: f32 = 6.0;
/// How faint what goes along with a held row is: the rows of its group, the ones inside it.
const ALONG: f32 = 0.45;
/// How much of the mouse's way sideways a held row follows.
const SIDEWAYS: f32 = 0.15;
/// How faint a hidden row is while you look for what's hidden.
const FAINT: f32 = 0.45;
/// The sidebar's own padding each side.
const SIDE_PAD_L: f32 = 8.0;
const SIDE_PAD_R: f32 = 10.0;

/// A library key's icon, and the room between it and its name.
const TILE_ICON_PX: f32 = 19.0;
const TILE_LINE_PX: f32 = 15.0;
const TILE_PAD_PX: f32 = 2.0;

/// One of the library's places with its name beside its icon.
const BESIDE_PAD: f32 = 5.0;
/// A long name may come this near the right edge.
const BESIDE_END: f32 = 2.0;
const BESIDE_GAP: f32 = 6.0;
const BESIDE_ICON: f32 = 13.0;
const BESIDE_SQUARE: f32 = 20.0;
const BESIDE_MARK: f32 = 9.0;

/// How the library stands in a sidebar this wide: as keys, or as names beside their icons.
pub fn tiles_in(width: f32, keys: bool) -> Tiles {
    // The list is cut off at its right padding: any wider and a raised key lost its edge there.
    Tiles::new(keys, width - SIDE_PAD_L - SIDE_PAD_R)
}

/// How wide the sidebar is, in design px: its own width with names, or the narrow one.
pub fn width_px(names: bool, width: f32) -> f32 {
    if names { width } else { BARE_PX }
}

/// What stands before a name.
#[derive(Debug, Clone)]
pub enum Lead {
    /// Its pictures, on a raised piece.
    Cover(Rc<Cover>),
    /// It has none: its first letter, or its initials when it stands alone.
    Letter,
    Icon(&'static str),
}

/// A place in the sidebar.
#[derive(Debug, Clone)]
pub struct SideRow {
    pub key: String,
    pub address: Address,
    pub title: String,
    pub lead: Lead,
    /// The icon of what kind of place it is, when its lead doesn't say so.
    pub kind: Option<&'static str>,
    /// It stands outside the group of its kind, so its heading doesn't say what it is.
    pub away: bool,
    /// A profile inside another steps in.
    pub depth: usize,
    /// You're in it.
    pub on: bool,
    /// Bookmarked: it carries a small mark and stays when its group is folded.
    pub bookmarked: bool,
    /// Hidden, and here only while you look for what's hidden: a click brings it back.
    pub hidden: bool,
}

/// A group's heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Head {
    Projects,
    Profiles,
    Library,
    /// One you made: its key (`#own:1`) and its name.
    Own(SharedString, SharedString),
}

impl Head {
    /// One of the three every sidebar has.
    pub fn parse(key: &str) -> Option<Head> {
        [Head::Projects, Head::Profiles, Head::Library]
            .into_iter()
            .find(|h| h.key() == key)
    }

    pub fn key(&self) -> &str {
        match self {
            Head::Own(key, _) => key,
            Head::Projects => crate::side::PROJECTS,
            Head::Profiles => crate::side::PROFILES,
            Head::Library => crate::side::LIBRARY,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Head::Own(_, name) => name,
            Head::Projects => "Projects",
            Head::Profiles => "Profiles",
            Head::Library => "Library",
        }
    }

    /// What settings call it when it's folded.
    pub fn fold_key(&self) -> &str {
        match self {
            Head::Own(key, _) => key.trim_start_matches('#'),
            Head::Projects => "projects",
            Head::Profiles => "profiles",
            Head::Library => "library",
        }
    }

    /// The page its name opens.
    fn page(&self) -> Option<Address> {
        match self {
            Head::Projects => Some(Address::Projects),
            Head::Profiles => Some(Address::Profiles),
            Head::Library | Head::Own(..) => None,
        }
    }
}

/// A heading with its rows, or the rows over the first heading.
#[derive(Debug, Clone)]
pub struct SideGroup {
    pub head: Option<Head>,
    pub hidden: bool,
    pub rows: Vec<SideRow>,
}

/// A row or a heading held with the mouse, by its key.
#[derive(Debug, Clone)]
pub struct SideDrag {
    pub key: String,
    /// As it's drawn: cut to its room.
    title: SharedString,
    lead: Option<Lead>,
    kind: Option<&'static str>,
    /// How tall it is, in design px.
    tall: f32,
    /// A wide cover with its name on it.
    wide: bool,
    /// One of the library's keys, which goes anywhere, not only up and down.
    tile: bool,
    /// Its icon is over its name.
    keys: bool,
    indent: f32,
    bookmarked: bool,
    names: bool,
    /// Design px.
    width: f32,
    /// It came from a card on a page, so it goes along with the mouse, not only up and down.
    card: bool,
    palette: Palette,
}

/// Where the mouse holds what came from a card: near its left end.
const CARD_GRAB_PX: f32 = 20.0;

impl SideDrag {
    /// A plugin held by its card, as the row it would be. `names` and `width` are the
    /// sidebar's.
    pub fn card(
        address: &Address,
        title: &str,
        icon: &'static str,
        (names, width): (bool, f32),
        palette: Palette,
        window: &Window,
    ) -> Self {
        let width = match names {
            true => width - SIDE_PAD_L - SIDE_PAD_R,
            false => BARE_KEY_W,
        };
        let room = width - ROW_PAD_L - LEAD_PX - ROW_GAP - ROW_PAD_R - 2.0;
        Self {
            key: address.to_string(),
            title: theme::cut_to(title, theme::SMALL_MEDIUM, room, window).into(),
            lead: Some(Lead::Icon(icon)),
            kind: None,
            tall: if names { moves::ROW_PX } else { moves::BARE_PX },
            wide: false,
            tile: false,
            keys: false,
            indent: 0.0,
            bookmarked: false,
            names,
            width,
            card: true,
            palette,
        }
    }

    /// Lets a card be picked up and put in the sidebar.
    pub fn held_by<E: StatefulInteractiveElement>(self, el: E, moving: SideMoves) -> E {
        el.on_drag(self, move |drag, under, window, cx| {
            let grab = point(
                theme::to_pixels(window, CARD_GRAB_PX),
                theme::to_pixels(window, drag.tall / 2.0),
            );
            moving.borrow_mut().pick(drag, grab, window);
            let (drag, from) = (drag.clone(), window.mouse_position().x);
            cx.new(|_| SideGhost {
                drag,
                from,
                off: under - grab,
            })
        })
    }

    /// Whether it's a page, which a tab can show. A category of your own isn't.
    pub fn opens(&self) -> bool {
        place_of(&self.key).is_some()
    }
}

/// The page a row or a heading in the sidebar stands for.
pub fn place_of(key: &str) -> Option<Address> {
    match key {
        "#projects" => Some(Address::Projects),
        "#profiles" => Some(Address::Profiles),
        _ => Address::parse(key),
    }
}

/// What follows the mouse while something is held: the row itself, lifted off the sidebar.
struct SideGhost {
    drag: SideDrag,
    /// Where the mouse was when it was picked up.
    from: Pixels,
    /// How far from the corner of what was picked up it stands.
    off: Point<Pixels>,
}

impl Render for SideGhost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let d = &self.drag;
        let pal = d.palette;
        // It stays over its column, so it's clear where it goes.
        // Up at the tabs it comes along, since that's where it goes then.
        let bar = theme::to_pixels(window, theme::TITLE_BAR_PX);
        let below = ((window.mouse_position().y - bar) / bar).clamp(0.0, 1.0);
        let back = match d.card {
            true => Pixels::ZERO,
            false => (window.mouse_position().x - self.from) * (1.0 - SIDEWAYS) * below,
        };
        let off = self.off;
        let still = SideMoves::default();
        let lead = d.lead.as_ref().map(|l| {
            lead_of(
                l,
                (&still, &d.key),
                &d.title,
                d.names,
                true,
                pal,
                window,
                cx,
            )
        });
        // The root of what's held can't be moved itself, so it's held by one that can.
        let shifted =
            |el: gpui::Div| div().child(div().relative().left(off.x - back).top(off.y).child(el));
        let el = div()
            .flex()
            .items_center()
            .bg(pal.control)
            .shadow(pal.shadow_lifted(window))
            .text_token(theme::SMALL_MEDIUM)
            .text_color(pal.text);
        if d.tile
            && let Some(Lead::Icon(icon)) = d.lead
        {
            let face = if d.keys {
                tile_face(div(), icon, &d.title, pal.text, d.width)
            } else {
                beside_face(div(), icon, &d.title, pal.text, pal)
            };
            return div().child(
                face.w(theme::r(d.width))
                    .h(theme::r(d.tall))
                    .bg(pal.control)
                    .shadow(pal.shadow_lifted(window)),
            );
        }
        if !d.names {
            return shifted(
                el.w(theme::r(BARE_KEY_W))
                    .h(theme::r(d.tall))
                    .justify_center()
                    .rounded(theme::r_row())
                    .children(lead),
            );
        }
        if d.wide
            && let Some(Lead::Cover(c)) = &d.lead
        {
            let title = d.title.clone();
            let face = cover::wide(
                &still,
                &d.key,
                c,
                (title, d.kind),
                false,
                None,
                pal,
                window,
                cx,
            );
            let el = div()
                .w(theme::r(d.width - d.indent))
                .h(theme::r(d.tall))
                .rounded(theme::r_row())
                .shadow(pal.shadow_lifted(window));
            return shifted(el.child(face));
        }
        let el = el
            .w(theme::r(d.width))
            .h(theme::r(d.tall))
            .pl(theme::r(ROW_PAD_L + d.indent))
            .pr(theme::r(ROW_PAD_R))
            .gap(theme::r(ROW_GAP))
            .rounded(theme::r_ctl())
            .children(lead)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(d.title.clone()),
            )
            .when(d.bookmarked, |el| {
                el.child(small_mark(assets::BOOKMARK_FULL, pal.text))
            });
        shifted(el)
    }
}

/// An icon over its name: what one of the library's keys shows. A name of one word is cut to
/// the key; one of more goes on under itself.
fn tile_face<E>(el: E, icon: &'static str, title: &str, ink: gpui::Hsla, width: f32) -> E
where
    E: Styled + ParentElement,
{
    el.relative()
        .px(theme::r(TILE_PAD_PX))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(theme::r(6.0))
        .rounded(theme::r_ctl())
        .overflow_hidden()
        .text_token(theme::KEY_NAME)
        .line_height(theme::r(TILE_LINE_PX))
        .text_color(ink)
        .child(
            svg()
                .flex_shrink_0()
                .path(icon)
                .size(theme::r(TILE_ICON_PX))
                .text_color(ink),
        )
        .child(
            div()
                .flex_shrink_0()
                .w(theme::r(width - 2.0 * TILE_PAD_PX))
                .text_center()
                .line_clamp(2)
                .child(SharedString::from(title.to_string())),
        )
}

/// An icon in its raised square with the name beside it.
fn beside_face<E>(el: E, icon: &'static str, title: &str, ink: gpui::Hsla, pal: Palette) -> E
where
    E: Styled + ParentElement,
{
    el.pl(theme::r(BESIDE_PAD))
        .pr(theme::r(BESIDE_END))
        .flex()
        .items_center()
        .gap(theme::r(BESIDE_GAP))
        .rounded(theme::r_ctl())
        .text_token(theme::SMALL_MEDIUM)
        .text_color(ink)
        .child(
            div()
                .flex_shrink_0()
                .size(theme::r(BESIDE_SQUARE))
                .rounded(theme::r(BESIDE_SQUARE * 0.27))
                .border(theme::r(1.0))
                .border_color(pal.line)
                .bg(pal.surface_hi)
                .flex()
                .items_center()
                .justify_center()
                .child(svg().path(icon).size(theme::r(BESIDE_ICON)).text_color(ink)),
        )
        .child(
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .child(SharedString::from(title.to_string())),
        )
}

/// The small picture after a name: its bookmark, or that it's hidden.
fn small_mark(path: &'static str, colour: gpui::Hsla) -> gpui::Svg {
    svg()
        .flex_shrink_0()
        .path(path)
        .size(theme::r(MARK_PX))
        .text_color(colour)
}

/// What stands before a name, or alone in a key.
#[allow(clippy::too_many_arguments)]
fn lead_of(
    lead: &Lead,
    at: (&SideMoves, &str),
    title: &str,
    names: bool,
    on: bool,
    pal: Palette,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let colour = if on { pal.text } else { pal.muted };
    let inner = match lead {
        Lead::Cover(c) => {
            return cover::square(at.0, at.1, c, LEAD_PX, pal, window, cx);
        }
        Lead::Icon(path) => svg()
            .path(*path)
            .size(theme::icon_small())
            .text_color(colour)
            .into_any_element(),
        // Beside its name one letter is enough; alone it gets two.
        Lead::Letter => {
            let short = initials(title);
            let short = if names {
                short.chars().take(1).collect()
            } else {
                short
            };
            // The small raised square every place without a picture has.
            let size = if names { LETTER_PX } else { LETTER_ALONE_PX };
            div()
                .size(theme::r(size))
                .rounded(theme::r(size * 0.27))
                .border(theme::r(1.0))
                .border_color(pal.line)
                .bg(pal.surface_hi)
                .flex()
                .items_center()
                .justify_center()
                .text_token(if names {
                    theme::TINY
                } else {
                    theme::SMALL_MEDIUM
                })
                .text_color(pal.ink)
                .child(SharedString::from(short))
                .into_any_element()
        }
    };
    div()
        .flex_shrink_0()
        .w(theme::r(LEAD_PX))
        .flex()
        .items_center()
        .justify_center()
        .child(inner)
        .into_any_element()
}

/// One or two letters standing for a place with no picture: `Me`, `UI`, `S` for Sound.
pub fn initials(title: &str) -> String {
    let t = title.trim();
    if t.chars().count() <= 2 {
        return t.to_string();
    }
    t.chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default()
}

#[derive(IntoElement)]
pub struct Sidebar {
    palette: Palette,
    here: Address,
    names: bool,
    /// Design px with its names showing.
    width: f32,
    /// The library as keys, an icon over each name.
    library_keys: bool,
    settings_open: bool,
    menu_open: bool,
    groups: Vec<SideGroup>,
    /// What's moving, and where the list is scrolled to.
    moving: SideMoves,
    /// The groups and profiles folded away, by key.
    folded: Vec<String>,
    on_go: Option<GoHandler>,
    on_menu: Option<SideMenuHandler>,
    on_unhide: Option<KeyHandler>,
    on_done: Option<ClickHandler>,
    on_drop: Option<DropHandler>,
    on_settings: Option<ClickHandler>,
    on_names: Option<ClickHandler>,
    on_add_project: Option<ClickHandler>,
    on_add_profile: Option<ClickHandler>,
    on_add_own: Option<OwnHandler>,
    on_new_own: Option<ClickHandler>,
    on_resize: Option<ResizeHandler>,
    on_fold: Option<KeyHandler>,
}

impl Sidebar {
    pub fn new(palette: Palette, here: Address) -> Self {
        Self {
            palette,
            here,
            names: true,
            width: theme::LIST_PX,
            library_keys: false,
            settings_open: false,
            menu_open: false,
            groups: Vec::new(),
            moving: SideMoves::default(),
            folded: Vec::new(),
            on_go: None,
            on_menu: None,
            on_unhide: None,
            on_done: None,
            on_drop: None,
            on_settings: None,
            on_names: None,
            on_add_project: None,
            on_add_profile: None,
            on_add_own: None,
            on_new_own: None,
            on_resize: None,
            on_fold: None,
        }
    }

    pub fn folded(mut self, folded: Vec<String>) -> Self {
        self.folded = folded;
        self
    }

    /// Folds a group or a profile away, or opens it again, by its key: `projects`, `profiles`,
    /// `library`, or a profile's own.
    pub fn on_fold(mut self, f: KeyHandler) -> Self {
        self.on_fold = Some(f);
        self
    }

    pub fn names(mut self, names: bool, width: f32) -> Self {
        self.names = names;
        self.width = width;
        self
    }

    /// A right-click menu is up: a name over a key would cover it.
    pub fn library_keys(mut self, on: bool) -> Self {
        self.library_keys = on;
        self
    }

    fn library(&self) -> Tiles {
        tiles_in(self.width, self.library_keys)
    }

    pub fn menu_open(mut self, open: bool) -> Self {
        self.menu_open = open;
        self
    }

    pub fn settings_open(mut self, open: bool) -> Self {
        self.settings_open = open;
        self
    }

    pub fn groups(mut self, groups: Vec<SideGroup>) -> Self {
        self.groups = groups;
        self
    }

    pub fn on_go(mut self, f: GoHandler) -> Self {
        self.on_go = Some(f);
        self
    }

    pub fn on_menu(mut self, f: SideMenuHandler) -> Self {
        self.on_menu = Some(f);
        self
    }

    /// Showing what's hidden: a click on a faint row brings it back, and Done ends it.
    pub fn finding_hidden(mut self, unhide: KeyHandler, done: ClickHandler) -> Self {
        self.on_unhide = Some(unhide);
        self.on_done = Some(done);
        self
    }

    /// Rows and headings can be dragged: what's moving, and letting go of one.
    pub fn moves(mut self, moving: SideMoves, drop: DropHandler) -> Self {
        self.moving = moving;
        self.on_drop = Some(drop);
        self
    }

    pub fn on_settings(mut self, f: ClickHandler) -> Self {
        self.on_settings = Some(f);
        self
    }

    /// Hides the names, or shows them again.
    pub fn on_names(mut self, f: ClickHandler) -> Self {
        self.on_names = Some(f);
        self
    }

    pub fn on_add_project(mut self, f: ClickHandler) -> Self {
        self.on_add_project = Some(f);
        self
    }

    pub fn on_add_profile(mut self, f: ClickHandler) -> Self {
        self.on_add_profile = Some(f);
        self
    }

    /// The + of a category you made, by its key, and making a new one.
    pub fn on_own(mut self, add: OwnHandler, new: ClickHandler) -> Self {
        self.on_add_own = Some(add);
        self.on_new_own = Some(new);
        self
    }

    /// Its right edge drags, while its names show.
    pub fn on_resize(mut self, f: ResizeHandler) -> Self {
        self.on_resize = Some(f);
        self
    }

    /// Makes a row or a heading draggable. While it's held its place is a gap, pressed in.
    fn movable<E>(&self, el: E, drag: SideDrag) -> E
    where
        E: StatefulInteractiveElement + ParentElement + Styled + FluentBuilder,
    {
        if self.on_drop.is_none() || drag.key.is_empty() {
            return el;
        }
        let moving = self.moving.clone();
        el.on_drag(drag, move |drag, under, window, cx| {
            moving.borrow_mut().pick(drag, under, window);
            let (drag, from) = (drag.clone(), window.mouse_position().x);
            let off = Point::default();
            cx.new(|_| SideGhost { drag, from, off })
        })
    }

    /// The gap the held one lands in.
    fn gap(&self, h: f32, window: &Window) -> AnyElement {
        div()
            .flex_shrink_0()
            .h(theme::r(h))
            .when(self.names, |el| el.w_full())
            .when(!self.names, |el| el.w(theme::r(BARE_KEY_W)))
            .child(sunk(div().size_full(), self.palette, window))
            .opacity(self.moving.borrow().gap())
            .into_any_element()
    }

    /// The arrow that opens and closes what's under it, turning as it does.
    fn arrow(
        &self,
        key: &str,
        shown: f32,
        on_picture: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let f = self.on_fold.clone()?;
        let pal = self.palette;
        let id = ElementId::Name(format!("side-fold-{key}").into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let turn_id = ElementId::Name(format!("side-turn-{key}").into());
        let open = !self.is_folded(key);
        let open = motion::follow(turn_id, open, theme::T_FLOAT_MS, window, cx);
        let key = key.to_string();
        let (lit, ink) = if on_picture {
            pal.over_picture()
        } else {
            (pal.control_hi, theme::mix(pal.muted, pal.text, h))
        };
        Some(
            div()
                .id(id)
                .flex_shrink_0()
                .opacity(shown)
                .size(theme::r(ARROW_PX))
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::r_ctl())
                .cursor_pointer()
                .on_hover(on_hover)
                .bg(theme::mix(lit.opacity(0.0), lit, h))
                // A press on it is no start of moving the row.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    f(&key, window, cx)
                })
                .child(
                    svg()
                        .path(assets::CHEVRON_RIGHT)
                        .size(theme::r(12.0))
                        .text_color(ink)
                        .with_transformation(Transformation::rotate(percentage(open * 0.25))),
                )
                .into_any_element(),
        )
    }

    /// A row with its name, or a key without it, as the names are now.
    fn entry(&self, e: Entry, window: &mut Window, cx: &mut App) -> gpui::Stateful<gpui::Div> {
        if e.tile && self.library_keys {
            self.tile(e, window, cx)
        } else if e.tile {
            self.beside(e, window, cx)
        } else if self.names {
            self.row(e, window, cx)
        } else {
            self.key(e, window, cx)
        }
    }

    /// One of the library's keys: its icon over its name, three beside each other.
    fn tile(&self, e: Entry, window: &mut Window, cx: &mut App) -> gpui::Stateful<gpui::Div> {
        let pal = self.palette;
        let icon = match &e.lead {
            Lead::Icon(path) => *path,
            _ => assets::TOOLS,
        };
        let id = ElementId::Name(e.id.into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let h = if self.holding() { 0.0 } else { h };
        let width = self.library().width;
        let title = if e.title.trim().contains(' ') {
            e.title
        } else {
            let room = width - 2.0 * TILE_PAD_PX - 1.0;
            theme::cut_to(&e.title, theme::KEY_NAME, room, window)
        };
        let ink = if e.on {
            pal.text
        } else {
            theme::mix(pal.ink, pal.text, h)
        };
        let drag = SideDrag {
            key: e.key,
            title: title.clone().into(),
            lead: Some(e.lead),
            kind: None,
            tall: e.tall,
            wide: false,
            tile: true,
            keys: true,
            indent: 0.0,
            bookmarked: e.bookmarked,
            names: true,
            width,
            card: false,
            palette: pal,
        };
        let el = tile_face(div().id(id.clone()), icon, &title, ink, width);
        let el = keyboard_target(el, pal, window)
            .size_full()
            .cursor_pointer()
            .on_hover(on_hover)
            .when(e.bookmarked || e.faint, |el| {
                let mark = if e.faint {
                    assets::HIDE
                } else {
                    assets::BOOKMARK_FULL
                };
                el.child(
                    small_mark(mark, theme::mix(pal.muted, pal.text, h))
                        .size(theme::r(10.0))
                        .absolute()
                        .top(theme::r(4.0))
                        .right(theme::r(4.0)),
                )
            })
            .when(e.faint, |el| el.opacity(FAINT + (1.0 - FAINT) * h));
        let el = if e.faint { el } else { self.movable(el, drag) };
        if e.on {
            return raised(el, pal, window);
        }
        // Raised like the one you're on, only just.
        let rest = theme::mix(pal.surface, pal.surface_hi, 0.75);
        el.bg(theme::mix(rest, pal.control, h * 0.6))
            .border(theme::hairline(window))
            .border_color(pal.line)
            .shadow(pal.shadow_under_key(window))
    }

    /// One of the library's places: its icon in a raised square, like a place's letter, and its
    /// name beside it. Two stand beside each other.
    fn beside(&self, e: Entry, window: &mut Window, cx: &mut App) -> gpui::Stateful<gpui::Div> {
        let pal = self.palette;
        let id = ElementId::Name(e.id.into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let h = if self.holding() { 0.0 } else { h };
        let width = self.library().width;
        let icon = match &e.lead {
            Lead::Icon(path) => *path,
            _ => assets::TOOLS,
        };
        let taken = BESIDE_PAD + BESIDE_END + BESIDE_SQUARE + BESIDE_GAP + 1.0;
        // The name comes first: a bookmark only shows where there's room left for it.
        let fits = theme::text_width(&e.title, theme::SMALL_MEDIUM, window)
            <= width - taken - BESIDE_MARK - 7.0;
        let marked = e.faint || (e.bookmarked && fits);
        let taken = taken + if marked { BESIDE_MARK + 7.0 } else { 0.0 };
        let title = theme::cut_to(&e.title, theme::SMALL_MEDIUM, width - taken, window);
        let ink = if e.on {
            pal.text
        } else {
            theme::mix(pal.ink, pal.text, h)
        };
        let drag = SideDrag {
            key: e.key,
            title: title.clone().into(),
            lead: Some(e.lead),
            kind: None,
            tall: e.tall,
            wide: false,
            tile: true,
            keys: false,
            indent: 0.0,
            bookmarked: e.bookmarked,
            names: true,
            width,
            card: false,
            palette: pal,
        };
        let el = beside_face(div().id(id), icon, &title, ink, pal);
        let el = keyboard_target(el, pal, window)
            .size_full()
            .cursor_pointer()
            .on_hover(on_hover)
            .when(!e.on, |el| {
                el.bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
            })
            .when(marked, |el| {
                let mark = if e.faint {
                    assets::HIDE
                } else {
                    assets::BOOKMARK_FULL
                };
                let mark = small_mark(mark, theme::mix(pal.muted, pal.text, h));
                el.child(div().flex_1())
                    .pr(theme::r(BESIDE_PAD))
                    .child(mark.size(theme::r(BESIDE_MARK)))
            })
            .when(e.faint, |el| el.opacity(FAINT + (1.0 - FAINT) * h));
        let el = if e.faint { el } else { self.movable(el, drag) };
        if e.on { raised(el, pal, window) } else { el }
    }

    /// A block of the library's keys. While the group folds or opens, the ones that go fade
    /// and the ones that stay slide to where they'll be.
    #[allow(clippy::too_many_arguments)]
    fn tiles(
        &self,
        group: &SideGroup,
        run: &[(&SideRow, bool, f32)],
        held: Option<&str>,
        off: &std::collections::HashMap<String, (f32, f32)>,
        settling: Option<&str>,
        lit: Option<&'static str>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let shape = self.library();
        let width = shape.width;
        let stays = |(_, shown, open): &(&SideRow, bool, f32)| *shown && *open > 0.999;
        let open = run.iter().filter(|r| !stays(r)).map(|r| r.2).next_back();
        let t = open.unwrap_or(1.0);
        let left = run.iter().filter(|r| stays(r)).count();
        let spot = |n: usize| shape.spot(n);
        let between = |a: f32, b: f32| a + (b - a) * t;
        let mut block = div()
            .relative()
            .flex_shrink_0()
            .w_full()
            .h(theme::r(between(shape.block(left), shape.block(run.len()))))
            .when(t < 1.0, |el| el.overflow_hidden());
        let mut kept = 0;
        for (n, entry) in run.iter().enumerate() {
            let row = entry.0;
            let (mut x, mut y) = spot(n);
            if stays(entry) {
                let to = spot(kept);
                (x, y) = (between(to.0, x), between(to.1, y));
                kept += 1;
            }
            if let Some((dy, dx)) = off.get(&row.key) {
                (x, y) = (x + dx, y + dy);
            }
            let face = if held == Some(row.key.as_str()) {
                self.gap(shape.tall, window)
            } else {
                self.place_row(group, row, false, 0.0, window, cx)
            };
            let el = div()
                .absolute()
                .left(theme::r(x))
                .top(theme::r(y))
                .w(theme::r(width))
                .h(theme::r(shape.tall))
                .when(!stays(entry), |el| el.opacity(t))
                .child(face);
            // The one that was let go passes over the others on its way.
            block = if settling == Some(row.key.as_str()) {
                block.child(deferred(el))
            } else {
                block.child(el)
            };
        }
        marked(lit, block.into_any_element())
    }

    /// One row with its name: a place's picture or a kind's icon, then the name.
    fn row(&self, e: Entry, window: &mut Window, cx: &mut App) -> gpui::Stateful<gpui::Div> {
        let pal = self.palette;
        let Entry {
            id,
            key,
            lead,
            kind,
            title,
            depth,
            tall,
            wide,
            on,
            bookmarked,
            faint,
            inside,
            ..
        } = e;
        let id = ElementId::Name(id.into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        // Nothing lights up under what's held.
        let h = if self.holding() { 0.0 } else { h };
        let indent = 14.0 * depth as f32;
        let mut mark_room = 0.0;
        if (bookmarked && !wide) || faint {
            mark_room += MARK_PX + ROW_GAP;
        }
        if kind.is_some() && !wide {
            mark_room += MARK_PX + ROW_GAP;
        }
        if inside {
            mark_room += ARROW_PX - ARROW_OUT + ROW_GAP;
        }
        // A no-wrap line keeps its first measure, so it's cut to the room it has here.
        let room = self.width
            - SIDE_PAD_L
            - SIDE_PAD_R
            - ROW_PAD_L
            - indent
            - LEAD_PX
            - ROW_GAP
            - ROW_PAD_R
            - mark_room
            - 2.0;
        let style = if wide {
            theme::SMALL_STRONG
        } else {
            theme::SMALL_MEDIUM
        };
        let title = theme::cut_to(&title, style, room, window);
        // Under the name of a place with a cover: how many pictures, or which one this is.
        let under = match &lead {
            Lead::Cover(c) => {
                let of = c.pictures.len();
                Some(match cover::turning_at(&self.moving, &key, of) {
                    Some(at) => cover::marks(at, of, pal.text),
                    None => div()
                        .text_token(theme::SMALL_NOTE)
                        .text_color(pal.muted)
                        .whitespace_nowrap()
                        .child(theme::cut_to(&c.says(), theme::SMALL_NOTE, room, window))
                        .into_any_element(),
                })
            }
            _ => None,
        };
        let on_hover = self.pointed(&key, &lead, wide, on_hover);
        let mark = (bookmarked || faint).then(|| {
            small_mark(
                match faint {
                    // Under the mouse it's what a click does.
                    true if h > 0.5 => assets::EYE,
                    true => assets::HIDE,
                    false => assets::BOOKMARK_FULL,
                },
                theme::mix(pal.muted, pal.text, if on { 1.0 } else { h }),
            )
        });
        let kind_mark = kind.map(|icon| small_mark(icon, pal.muted));
        // Closed, the arrow stays: there's more in here. Open, it shows under the mouse.
        let arrow = inside.then(|| {
            let shown = if self.is_folded(&key) { 1.0 } else { h };
            let arrow = self.arrow(&key, shown, wide, window, cx);
            div().mr(theme::r(-ARROW_OUT)).children(arrow)
        });
        let drag = SideDrag {
            key,
            title: title.clone().into(),
            lead: Some(lead.clone()),
            kind,
            tall,
            wide,
            tile: false,
            keys: false,
            indent,
            bookmarked,
            names: true,
            width: self.width - SIDE_PAD_L - SIDE_PAD_R,
            card: false,
            palette: pal,
        };
        if wide && let Lead::Cover(c) = &lead {
            let after = arrow.map(IntoElement::into_any_element);
            let name = title.clone().into();
            let key = &drag.key;
            let face = cover::wide(
                &self.moving,
                key,
                c,
                (name, kind),
                on,
                after,
                pal,
                window,
                cx,
            );
            // Nothing lights up: its pictures turn.
            let el = keyboard_target(div().id(id), pal, window)
                .w_full()
                .flex_shrink_0()
                .h(theme::r(tall))
                .pl(theme::r(indent))
                .rounded(theme::r_row())
                .cursor_pointer()
                .on_hover(on_hover)
                .child(face);
            return self.movable(el, drag);
        }
        let at = (&self.moving, drag.key.as_str());
        let lead = lead_of(&lead, at, &title, true, on, pal, window, cx);
        let el = keyboard_target(div().id(id), pal, window)
            .w_full()
            .flex_shrink_0()
            .h(theme::r(tall))
            .pl(theme::r(ROW_PAD_L + indent))
            .pr(theme::r(ROW_PAD_R))
            .flex()
            .items_center()
            .gap(theme::r(ROW_GAP))
            .rounded(theme::r_ctl())
            .when(!on, |el| {
                el.bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
            })
            .cursor_pointer()
            .on_hover(on_hover)
            .text_token(theme::SMALL_MEDIUM)
            .text_color(if on {
                pal.text
            } else {
                theme::mix(pal.ink, pal.text, h)
            })
            .child(lead)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .whitespace_nowrap()
                            .when(under.is_some(), |el| el.line_height(theme::r(18.0)))
                            .child(SharedString::from(title)),
                    )
                    // One height for both, so the name stands still while the cover turns.
                    .when_some(under, |el, under| {
                        el.child(div().h(theme::r(16.0)).flex().items_center().child(under))
                    }),
            )
            .children(kind_mark)
            .children(mark)
            .children(arrow)
            .when(faint, |el| el.opacity(FAINT + (1.0 - FAINT) * h));
        let el = if faint { el } else { self.movable(el, drag) };
        if on { raised(el, pal, window) } else { el }
    }

    /// What the mouse coming and going does to a row: it lights up, and its cover turns.
    fn pointed(
        &self,
        key: &str,
        lead: &Lead,
        wide: bool,
        lights: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let (moving, key) = (self.moving.clone(), key.to_string());
        let turns = match lead {
            Lead::Cover(c) => Some(c.clone()),
            _ => None,
        };
        move |on, window, cx| {
            lights(on, window, cx);
            if let Some(c) = &turns {
                let on = *on && moving.borrow().held().is_none();
                cover::point_at(&moving, &key, (c, wide), on, window, cx);
            }
        }
    }

    fn holding(&self) -> bool {
        self.moving.borrow().held().is_some()
    }

    fn is_folded(&self, key: &str) -> bool {
        self.folded.iter().any(|f| f == key)
    }

    /// A heading over a group of rows: its name, the arrow that folds it (shown while the mouse
    /// is over the heading), and its add button.
    /// A name with a page of its own (`to`) lights under the mouse and opens that page; one
    /// without, such as Library, folds the group like its arrow.
    fn caption(
        &self,
        head: &Head,
        hidden: bool,
        add: Option<(ClickHandler, &'static str)>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let pal = self.palette;
        let label = SharedString::from(head.label().to_string());
        let key = SharedString::from(head.fold_key().to_string());
        let whole = SharedString::from(head.key().to_string());
        let to = head.page();
        // The add button keeps its room, however long the name is.
        let room = self.width - SIDE_PAD_L - SIDE_PAD_R - 2.0 * ROW_PAD_L - ARROW_PX - 36.0;
        let label = SharedString::from(theme::cut_to(&label, theme::SMALL_MEDIUM, room, window));
        let on = to.as_ref().is_some_and(|a| *a == self.here);
        let name_id = ElementId::Name(format!("side-cap-{key}").into());
        let (h, on_hover) = motion::hover(name_id.clone(), window, cx);
        let name = div()
            .id(name_id)
            .flex_shrink_0()
            .h(theme::r(24.0))
            .px(theme::r(ROW_PAD_L))
            .flex()
            .items_center()
            .rounded(theme::r_ctl())
            .cursor_pointer()
            .on_hover(on_hover)
            .bg(if on {
                pal.surface_hi
            } else {
                theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h)
            })
            .text_color(if on {
                pal.text
            } else {
                theme::mix(pal.muted, pal.text, h)
            })
            .child(label.clone());
        // The arrow shows only while the mouse is over the heading.
        let row_id = ElementId::Name(format!("side-caprow-{key}").into());
        let (row_h, on_row_hover) = motion::hover(row_id.clone(), window, cx);
        let fold = self.on_fold.clone();
        // No tooltips here: the word and its highlight say enough.
        let name = match to {
            _ if hidden => name.when_some(self.on_unhide.clone(), |el, f| {
                let whole = whole.clone();
                el.on_click(move |_, window, cx| f(&whole, window, cx))
            }),
            Some(to) => goes_to(name, to, self.on_go.clone(), None),
            None => name.when_some(fold, |el, f| {
                let key = key.clone();
                el.on_click(move |_, window, cx| f(&key, window, cx))
            }),
        };
        let row_h = if self.holding() { 0.0 } else { row_h };
        let arrow = self.arrow(&key, row_h, false, window, cx);
        let menu = self.on_menu.clone().filter(|_| !hidden);
        let row = div()
            .id(row_id)
            .on_hover(on_row_hover)
            .when(hidden, |el| el.opacity(FAINT + (1.0 - FAINT) * row_h))
            .when_some(menu, |el, f| {
                let whole = whole.clone();
                el.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                    cx.stop_propagation();
                    f(Some(&whole), ev, window, cx)
                })
            })
            .flex_shrink_0()
            .h(theme::r(moves::HEAD_PX))
            .mt(theme::r(moves::HEAD_OVER_PX))
            .flex()
            .items_center()
            .gap(theme::r(2.0))
            .text_token(theme::SMALL_MEDIUM)
            .child(name)
            .children(arrow)
            .child(div().flex_1())
            .when_some(add, |el, (f, tip)| {
                el.child(
                    icon_button(
                        SharedString::from(format!("side-add-{key}")),
                        assets::PLUS,
                        pal,
                        window,
                        cx,
                    )
                    .when(!tip.is_empty(), |el| {
                        el.tooltip(move |_, cx| tooltip_view(tip, None, pal, cx))
                    })
                    .on_click(move |ev, window, cx| f(ev, window, cx)),
                )
            });
        if hidden {
            row.into_any_element()
        } else {
            let drag = SideDrag {
                key: whole.to_string(),
                title: label,
                lead: None,
                kind: None,
                tall: moves::HEAD_PX,
                wide: false,
                tile: false,
                keys: false,
                indent: 0.0,
                bookmarked: false,
                names: true,
                width: self.width - SIDE_PAD_L - SIDE_PAD_R,
                card: false,
                palette: pal,
            };
            self.movable(row, drag).into_any_element()
        }
    }

    /// One place or kind with its name hidden: its picture or icon in a key, its name as a
    /// tooltip.
    fn key(&self, e: Entry, window: &mut Window, cx: &mut App) -> gpui::Stateful<gpui::Div> {
        let pal = self.palette;
        let Entry {
            id,
            key,
            lead,
            title,
            tall,
            on,
            bookmarked,
            faint,
            ..
        } = e;
        let picture = matches!(lead, Lead::Cover(_));
        let drag = SideDrag {
            key,
            title: title.clone().into(),
            lead: Some(lead.clone()),
            kind: None,
            tall,
            wide: false,
            tile: false,
            keys: false,
            indent: 0.0,
            bookmarked,
            names: false,
            width: BARE_KEY_W,
            card: false,
            palette: pal,
        };
        let turns = lead.clone();
        let at = (&self.moving, drag.key.as_str());
        let lead = lead_of(&lead, at, &title, false, on, pal, window, cx);
        let quiet = self.menu_open || self.holding();
        let id = ElementId::Name(id.into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let on_hover = self.pointed(&drag.key, &turns, false, on_hover);
        let el = keyboard_target(div().id(id), pal, window)
            .flex_shrink_0()
            .w(theme::r(BARE_KEY_W))
            .h(theme::r(tall))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::r_row())
            .cursor_pointer()
            .on_hover(on_hover)
            .when(!quiet, |el| {
                el.tooltip(move |_, cx| tooltip_view(title.clone(), None, pal, cx))
            })
            .when(!on, |el| {
                el.bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
            })
            .child(lead)
            .when(faint, |el| el.opacity(FAINT + (1.0 - FAINT) * h));
        let el = if faint { el } else { self.movable(el, drag) };
        match (on, picture) {
            // A picture you're in gets a ring; an icon you're in, a raised key.
            (true, true) => el.border(theme::r(1.5)).border_color(pal.text),
            (true, false) => raised(el, pal, window),
            _ => el,
        }
    }

    /// A row or a key with what a click and a right-click on it do.
    fn place_row(
        &self,
        group: &SideGroup,
        row: &SideRow,
        inside: bool,
        wide: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let faint = row.hidden || group.hidden;
        let tile = moves::is_tile(group, row, self.names);
        let el = self.entry(
            Entry {
                id: format!("side-{}", row.key),
                key: row.key.clone(),
                lead: row.lead.clone(),
                kind: row
                    .kind
                    .filter(|_| row.away || moves::is_wide(row, self.names)),
                title: row.title.clone(),
                depth: row.depth,
                tall: if tile {
                    self.library().tall
                } else {
                    moves::tall(row, self.names, wide)
                },
                wide: moves::is_wide(row, self.names),
                tile,
                on: row.on,
                bookmarked: row.bookmarked,
                inside,
                faint,
            },
            window,
            cx,
        );
        if faint {
            let back = match group.head.as_ref().filter(|_| group.hidden) {
                Some(h) => h.key().to_string(),
                None => row.key.clone(),
            };
            return el
                .when_some(self.on_unhide.clone(), |el, f| {
                    el.on_click(move |_, window, cx| f(&back, window, cx))
                })
                .into_any_element();
        }
        let key = row.key.clone();
        goes_to(el, row.address.clone(), self.on_go.clone(), None)
            .when_some(self.on_menu.clone(), |el, f| {
                el.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                    cx.stop_propagation();
                    f(Some(&key), ev, window, cx)
                })
            })
            .into_any_element()
    }

    fn divider(&self) -> AnyElement {
        div()
            .flex_shrink_0()
            .mt(theme::s4())
            .mb(theme::s8())
            .w(theme::r(26.0))
            .h(theme::r(1.0))
            .bg(self.palette.line)
            .into_any_element()
    }
}

/// One thing in the sidebar, before it's drawn as a row or a key.
struct Entry {
    id: String,
    /// Its key, which it's moved and hidden by.
    key: String,
    lead: Lead,
    /// The icon that says what it is, where nothing else does.
    kind: Option<&'static str>,
    title: String,
    depth: usize,
    /// Design px.
    tall: f32,
    /// A wide cover with its name on it.
    wide: bool,
    /// One of the library's keys.
    tile: bool,
    on: bool,
    bookmarked: bool,
    /// Others are inside it, so it folds.
    inside: bool,
    /// Hidden, and shown only while you look for what's hidden.
    faint: bool,
}

impl RenderOnce for Sidebar {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let names = self.names;
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut add_project = self.on_add_project.take();
        let mut add_profile = self.on_add_profile.take();

        let groups = std::mem::take(&mut self.groups);
        // Everything one frame further on its way to where it stands now.
        let held = self.moving.borrow().held().map(str::to_string);
        let held = held.as_deref();
        let now = moves::spots(&groups, &self.folded, names, held, &self.library());
        let off = self.moving.borrow_mut().step(&now, window, cx);
        let settling = self.moving.borrow().settling().map(str::to_string);
        let wide = moves::wide_px(&groups);
        let tall_of = |key: &str| {
            let row = groups.iter().flat_map(|g| &g.rows).find(|r| r.key == key);
            row.map_or(moves::ROW_PX, |r| moves::tall(r, names, wide))
        };
        let place = |row: AnyElement, key: &str| {
            let Some((y, _)) = off.get(key) else {
                return row;
            };
            let el = div().relative().top(theme::r(*y)).w_full();
            if settling.as_deref() != Some(key) {
                return el.child(row).into_any_element();
            }
            // The one that was let go passes over the others on its way, and comes down.
            let lifted = (y.abs() / moves::ROW_PX).min(1.0);
            let face = div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(theme::r(tall_of(key)))
                .rounded(theme::r_ctl())
                .bg(pal.control.opacity(lifted));
            let el = el.when(names && !crate::side::is_heading(key), |el| el.child(face));
            deferred(el.child(div().relative().child(row))).into_any_element()
        };

        for (n, group) in groups.iter().enumerate() {
            let head = group.head.as_ref();
            // The tour lights up Profiles and Library.
            let lit = head.and_then(|h| match h {
                Head::Projects | Head::Own(..) => None,
                Head::Profiles => Some("profiles"),
                Head::Library => Some("library"),
            });
            if let Some(h) = head {
                if names {
                    let add = match h {
                        Head::Projects => add_project.take().map(|f| (f, "Add a project")),
                        Head::Profiles => add_profile.take().map(|f| (f, "New profile")),
                        Head::Library => None,
                        Head::Own(key, _) => self.on_add_own.clone().map(|f| {
                            let key = key.clone();
                            let add: ClickHandler =
                                Box::new(move |ev, window, cx| f(&key, ev, window, cx));
                            (add, "")
                        }),
                    };
                    let cap = if held == Some(h.key()) {
                        div()
                            .pt(theme::r(moves::HEAD_OVER_PX))
                            .child(self.gap(moves::HEAD_PX, window))
                            .into_any_element()
                    } else {
                        self.caption(h, group.hidden, add, window, cx)
                    };
                    let cap = div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .w_full()
                        .pb(theme::r(moves::GAP_PX))
                        .child(marked(lit, cap))
                        .into_any_element();
                    rows.push(place(cap, h.key()));
                } else if n > 0 {
                    rows.push(self.divider());
                }
            }
            let shows = moves::showing(group, &self.folded, names, held);
            // Keys beside each other wait here until something else, or the end, comes.
            let mut run: Vec<(&SideRow, bool, f32)> = Vec::new();
            for (i, (row, shown)) in group.rows.iter().zip(shows).enumerate() {
                // Folding closes its room, and what's under it follows.
                let open_id = ElementId::Name(format!("side-open-{}", row.key).into());
                let open = motion::follow(open_id, shown, theme::T_OPEN_MS, window, cx);
                if !shown && (open < 0.01 || held.is_some()) {
                    continue;
                }
                if moves::is_tile(group, row, names) {
                    run.push((row, shown, if held.is_some() { 1.0 } else { open }));
                    continue;
                }
                if !run.is_empty() {
                    let run = std::mem::take(&mut run);
                    let going = settling.as_deref();
                    rows.push(self.tiles(group, &run, held, &off, going, lit, window, cx));
                }
                let tall = moves::tall(row, names, wide);
                let gap = if names {
                    moves::GAP_PX
                } else {
                    moves::BARE_GAP_PX
                };
                let el = if held == Some(row.key.as_str()) {
                    self.gap(tall, window)
                } else {
                    let inside = group.rows.get(i + 1).is_some_and(|r| r.depth > row.depth);
                    self.place_row(group, row, inside, wide, window, cx)
                };
                let along = held.is_some_and(|h| moves::goes_along(&groups, h, &row.key));
                let folding = open < 0.999 && held.is_none();
                let el = div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .w_full()
                    .when(!names, |el| el.items_center())
                    .when(folding, |el| {
                        el.h(theme::r((tall + gap) * open))
                            .overflow_hidden()
                            .opacity(open)
                    })
                    .when(along, |el| el.opacity(ALONG))
                    .pb(theme::r(gap))
                    .child(marked(lit, el))
                    .into_any_element();
                rows.push(place(el, &row.key));
            }
            if !run.is_empty() {
                let going = settling.as_deref();
                rows.push(self.tiles(group, &run, held, &off, going, lit, window, cx));
            }
        }

        // The foot: Settings, and hiding the names.
        let settings_on = self.settings_open;
        let gear = {
            let el = self.entry(
                Entry {
                    id: "side-settings".into(),
                    key: String::new(),
                    lead: Lead::Icon(assets::SETTINGS),
                    kind: None,
                    title: "Settings".into(),
                    depth: 0,
                    tall: if names { moves::ROW_PX } else { moves::BARE_PX },
                    wide: false,
                    tile: false,
                    on: settings_on,
                    bookmarked: false,
                    inside: false,
                    faint: false,
                },
                window,
                cx,
            );
            el.when_some(self.on_settings.take(), |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
        };
        let names_tip = if names { "Hide names" } else { "Show names" };
        let toggle = self.on_names.take().map(|f| {
            // One id for each way round, so the tooltip from before the click doesn't stay.
            let id = if names {
                "side-names-hide"
            } else {
                "side-names-show"
            };
            icon_button(id, assets::SIDE_LIST, pal, window, cx)
                .tooltip(move |_, cx| tooltip_view(names_tip, Some("Ctrl+\\"), pal, cx))
                .on_click(move |ev, window, cx| f(ev, window, cx))
        });
        let new_own = self.on_new_own.take().filter(|_| names).map(|f| {
            icon_button("side-new-own", assets::PLUS, pal, window, cx)
                .tooltip(move |_, cx| tooltip_view("New category", None, pal, cx))
                .on_click(move |ev, window, cx| f(ev, window, cx))
        });
        // Over the list, which it doesn't scroll with: the way out is always there.
        let finding = self.on_done.take().map(|f| {
            let done = Button::new("side-hidden-done", "Done", pal)
                .kind(ButtonKind::Main)
                .on_click(f);
            let bar = div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(theme::s8())
                .mb(theme::s8());
            if !names {
                return bar.child(done);
            }
            bar.w_full()
                .py(theme::s8())
                .pl(theme::s12())
                .pr(theme::s8())
                .rounded(theme::r_row())
                .bg(pal.control)
                .border(theme::hairline(window))
                .border_color(pal.line)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_token(theme::SMALL_STRONG)
                                .text_color(pal.text)
                                .child("Showing hidden"),
                        )
                        .child(
                            div()
                                .text_token(theme::SMALL_NOTE)
                                .text_color(pal.muted)
                                .child("Click one to bring it back"),
                        ),
                )
                .child(done)
        });
        let foot = if names {
            div()
                .flex_shrink_0()
                .pt(theme::s8())
                .flex()
                .items_center()
                .gap(theme::s4())
                .child(div().flex_1().min_w_0().child(gear))
                .children(new_own)
                .children(toggle)
        } else {
            div()
                .flex_shrink_0()
                .pt(theme::s8())
                .flex()
                .flex_col()
                .items_center()
                .gap(theme::s4())
                .child(gear)
                .children(toggle)
        };

        let edge = self.on_resize.take().filter(|_| names).map(|f| {
            div()
                .id("side-edge")
                .absolute()
                .top_0()
                .bottom_0()
                .right(-theme::s4())
                .w(theme::s8())
                .occlude()
                .cursor(gpui::CursorStyle::ResizeLeftRight)
                .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    cx.stop_propagation();
                    f(ev, window, cx)
                })
        });
        let (blank, drop, moving) = (
            self.on_menu.clone(),
            self.on_drop.take(),
            self.moving.clone(),
        );
        let scroll = moving.borrow().scroll.clone();
        div()
            .id("side")
            .relative()
            .flex_shrink_0()
            .w(theme::r(width_px(names, self.width)))
            .h_full()
            .pt(theme::s4())
            .pb(theme::s8())
            .when(names, |el| {
                el.pl(theme::r(SIDE_PAD_L)).pr(theme::r(SIDE_PAD_R))
            })
            .flex()
            .flex_col()
            .when(!names, |el| el.items_center())
            .when_some(drop, |el, f| {
                el.on_drop::<SideDrag>(move |d, window, cx| {
                    let landing = moving.borrow_mut().let_go(window);
                    if let Some(at) = landing {
                        f(&d.key, &at, window, cx)
                    }
                })
            })
            .when_some(blank, |el, f| {
                el.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                    f(None, ev, window, cx)
                })
            })
            .children(finding)
            .child(
                div()
                    .id("side-places")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .when(!names, |el| el.items_center())
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .children(rows),
            )
            .child(foot)
            .children(edge)
    }
}

/// A row the tour can light up: wrapped with its mark only while the tour runs, so the
/// sidebar is laid out as always otherwise.
fn marked(key: Option<&'static str>, row: AnyElement) -> AnyElement {
    match key {
        Some(key) if crate::components::tour::running() => div()
            .relative()
            .w_full()
            .child(row)
            .child(crate::components::tour::mark(key))
            .into_any_element(),
        _ => row,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_with_no_picture_is_its_initials() {
        assert_eq!(initials("Me"), "Me");
        assert_eq!(initials("UI"), "UI");
        assert_eq!(initials("sound"), "S");
        assert_eq!(initials("3D and rendering"), "3");
        assert_eq!(initials(""), "");
    }

    #[test]
    fn hiding_the_names_narrows_the_sidebar() {
        assert!(width_px(false, 300.0) < width_px(true, 180.0));
        assert_eq!(width_px(true, 250.0), 250.0);
    }
}
