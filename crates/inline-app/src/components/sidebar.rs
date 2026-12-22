//! The sidebar: one column for getting anywhere. Home at the top, then your
//! projects and profiles, each by its own picture and name, then the library of things
//! that belong to no one place (Knock, notes, saved things, boards, plugins), and Settings at
//! the foot.
//!
//! That's how it starts. Hold a row or a heading and drag it to put it anywhere; a
//! right-click bookmarks it, which takes it to the top of its group, or hides it (side.rs has
//! the order). Each group folds away under its arrow, keeping the place you're in and its
//! bookmarks. The name over Projects and Profiles opens the page of every one of them.
//!
//! Its names can be hidden: it then narrows to the pictures and icons alone, each with its
//! name as a tooltip. A board or a note is reached from its place or from the library, so
//! there is no second list beside the page.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, Context, ElementId, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ObjectFit, ParentElement, Render, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, Window, div, img, prelude::FluentBuilder, svg,
};

use crate::assets;
use crate::components::{
    Button, ClickHandler, float_panel, icon_button, keyboard_target, motion, raised, tooltip_view,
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
/// Where the row being dragged would land: beside this key, after it or before. None
/// outside the sidebar.
pub type OverHandler = Rc<dyn Fn(Option<(&str, bool)>, &mut Window, &mut App) + 'static>;
/// Something done to a row or a heading, by its key.
pub type KeyHandler = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;
/// A group folded away or opened again, by its key: `projects`, `profiles`, `library`.
pub type FoldHandler = Rc<dyn Fn(&'static str, &mut Window, &mut App) + 'static>;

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
/// A place's picture, or its initials, in a row and when the names are hidden.
const THUMB_PX: f32 = 22.0;
const BARE_THUMB_PX: f32 = 30.0;
/// The key a place sits in when the names are hidden.
const BARE_KEY_W: f32 = 42.0;
const BARE_KEY_H: f32 = 38.0;
/// A row: its left padding, the gap after its picture, its right padding.
const ROW_PAD_L: f32 = 8.0;
const ROW_GAP: f32 = 10.0;
/// The bookmark beside a bookmarked place's name.
const MARK_PX: f32 = 12.0;
const ROW_PAD_R: f32 = 10.0;
/// How faint a hidden row is while you look for what's hidden.
const FAINT: f32 = 0.45;
/// The sidebar's own padding each side.
const SIDE_PAD_L: f32 = 8.0;
const SIDE_PAD_R: f32 = 10.0;

/// How wide the sidebar is, in design px: its own width with names, or the narrow one.
pub fn width_px(names: bool, width: f32) -> f32 {
    if names { width } else { BARE_PX }
}

/// What stands before a name.
#[derive(Debug, Clone)]
pub enum Lead {
    /// A small copy of its newest picture, or its initials when it has none.
    Picture(Option<PathBuf>),
    Icon(&'static str),
}

/// A place in the sidebar.
#[derive(Debug, Clone)]
pub struct SideRow {
    pub key: String,
    pub address: Address,
    pub title: String,
    pub lead: Lead,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Head {
    Projects,
    Profiles,
    Library,
}

impl Head {
    pub fn parse(key: &str) -> Option<Head> {
        [Head::Projects, Head::Profiles, Head::Library]
            .into_iter()
            .find(|h| h.key() == key)
    }

    pub fn key(self) -> &'static str {
        match self {
            Head::Projects => crate::side::PROJECTS,
            Head::Profiles => crate::side::PROFILES,
            Head::Library => crate::side::LIBRARY,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Head::Projects => "Projects",
            Head::Profiles => "Profiles",
            Head::Library => "Library",
        }
    }

    /// What settings call it when it's folded.
    fn fold_key(self) -> &'static str {
        match self {
            Head::Projects => "projects",
            Head::Profiles => "profiles",
            Head::Library => "library",
        }
    }

    /// The page its name opens.
    fn page(self) -> Option<Address> {
        match self {
            Head::Projects => Some(Address::Projects),
            Head::Profiles => Some(Address::Profiles),
            Head::Library => None,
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
    title: SharedString,
    palette: Palette,
}

/// What follows the mouse while something is dragged: its name on a small key.
struct SideGhost(SideDrag);

impl Render for SideGhost {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let pal = self.0.palette;
        // A little to the right, so the name under it can still be read.
        float_panel(pal, window)
            .ml(theme::s24())
            .h(theme::r(32.0))
            .px(theme::s12())
            .flex()
            .items_center()
            .text_token(theme::SMALL_MEDIUM)
            .text_color(pal.text)
            .child(self.0.title.clone())
    }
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
    settings_open: bool,
    menu_open: bool,
    groups: Vec<SideGroup>,
    /// Where the dragged row would land.
    landing: Option<(String, bool)>,
    /// The groups folded away, by key.
    folded: Vec<String>,
    on_go: Option<GoHandler>,
    on_menu: Option<SideMenuHandler>,
    on_unhide: Option<KeyHandler>,
    on_done: Option<ClickHandler>,
    on_over: Option<OverHandler>,
    on_drop: Option<KeyHandler>,
    on_settings: Option<ClickHandler>,
    on_names: Option<ClickHandler>,
    on_add_project: Option<ClickHandler>,
    on_add_profile: Option<ClickHandler>,
    on_resize: Option<ResizeHandler>,
    on_fold: Option<FoldHandler>,
}

impl Sidebar {
    pub fn new(palette: Palette, here: Address) -> Self {
        Self {
            palette,
            here,
            names: true,
            width: theme::LIST_PX,
            settings_open: false,
            menu_open: false,
            groups: Vec::new(),
            landing: None,
            folded: Vec::new(),
            on_go: None,
            on_menu: None,
            on_unhide: None,
            on_done: None,
            on_over: None,
            on_drop: None,
            on_settings: None,
            on_names: None,
            on_add_project: None,
            on_add_profile: None,
            on_resize: None,
            on_fold: None,
        }
    }

    pub fn folded(mut self, folded: Vec<String>) -> Self {
        self.folded = folded;
        self
    }

    pub fn on_fold(mut self, f: FoldHandler) -> Self {
        self.on_fold = Some(f);
        self
    }

    pub fn names(mut self, names: bool, width: f32) -> Self {
        self.names = names;
        self.width = width;
        self
    }

    /// A right-click menu is up: a name over a key would cover it.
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

    /// Rows and headings can be dragged: where one would land, then letting go of it.
    pub fn moves(
        mut self,
        landing: Option<(String, bool)>,
        over: OverHandler,
        drop: KeyHandler,
    ) -> Self {
        self.landing = landing;
        self.on_over = Some(over);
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

    /// Its right edge drags, while its names show.
    pub fn on_resize(mut self, f: ResizeHandler) -> Self {
        self.on_resize = Some(f);
        self
    }

    /// Makes a row or a heading draggable, and draws the line where the dragged one lands.
    fn movable<E>(&self, el: E, key: &str, title: &str, window: &Window, cx: &App) -> E
    where
        E: StatefulInteractiveElement + ParentElement + Styled + FluentBuilder,
    {
        let pal = self.palette;
        let Some(over) = self.on_over.clone().filter(|_| !key.is_empty()) else {
            return el;
        };
        let landing = self
            .landing
            .as_ref()
            .filter(|(k, _)| k == key && cx.has_active_drag())
            .map(|(_, after)| *after);
        let at = key.to_string();
        el.relative()
            .on_drag(
                SideDrag {
                    key: key.to_string(),
                    title: title.to_string().into(),
                    palette: pal,
                },
                |drag, _, _, cx| {
                    let drag = drag.clone();
                    cx.new(|_| SideGhost(drag))
                },
            )
            .on_drag_move::<SideDrag>(move |ev, window, cx| {
                if ev.bounds.contains(&ev.event.position) {
                    let after = ev.event.position.y > ev.bounds.center().y;
                    over(Some((&at, after)), window, cx)
                }
            })
            .when_some(landing, |el, after| {
                let line = div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(theme::hairline(window) * 2.0)
                    .rounded(theme::r(1.0))
                    .bg(pal.text);
                el.child(if after {
                    line.bottom(-theme::r(2.0))
                } else {
                    line.top(-theme::r(2.0))
                })
            })
    }

    /// A place's picture, or its initials on a plain key.
    fn thumb(&self, picture: &Option<PathBuf>, title: &str, size: f32) -> AnyElement {
        let pal = self.palette;
        let base = div()
            .flex_shrink_0()
            .size(theme::r(size))
            .rounded(theme::r(size * 0.27))
            .overflow_hidden()
            .border(theme::r(1.0))
            .border_color(pal.line);
        match picture {
            Some(p) => base
                .relative()
                .child(
                    img(p.clone())
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
                .into_any_element(),
            None => base
                .bg(pal.surface_hi)
                .flex()
                .items_center()
                .justify_center()
                .text_token(if size > 26.0 {
                    theme::SMALL_MEDIUM
                } else {
                    theme::TINY
                })
                .text_color(pal.ink)
                // Beside its name one letter is enough; a key alone gets two.
                .child(SharedString::from(if size > 26.0 {
                    initials(title)
                } else {
                    initials(title).chars().take(1).collect()
                }))
                .into_any_element(),
        }
    }

    /// A row with its name, or a key without it, as the names are now.
    fn entry(&self, e: Entry, window: &mut Window, cx: &mut App) -> gpui::Stateful<gpui::Div> {
        if self.names {
            self.row(e, window, cx)
        } else {
            self.key(e, window, cx)
        }
    }

    /// One row with its name: a place's picture or a kind's icon, then the name.
    fn row(&self, e: Entry, window: &mut Window, cx: &mut App) -> gpui::Stateful<gpui::Div> {
        let pal = self.palette;
        let Entry {
            id,
            key,
            lead,
            title,
            depth,
            on,
            bookmarked,
            faint,
            ..
        } = e;
        let name = title.clone();
        let id = ElementId::Name(id.into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let indent = 14.0 * depth as f32;
        let mark_room = if bookmarked || faint {
            MARK_PX + ROW_GAP
        } else {
            0.0
        };
        // A no-wrap line keeps its first measure, so it's cut to the room it has here.
        let room = self.width
            - SIDE_PAD_L
            - SIDE_PAD_R
            - ROW_PAD_L
            - indent
            - THUMB_PX
            - ROW_GAP
            - ROW_PAD_R
            - mark_room
            - 2.0;
        let title = theme::cut_to(&title, theme::SMALL_MEDIUM, room, window);
        let mark = (bookmarked || faint).then(|| {
            svg()
                .flex_shrink_0()
                .path(if faint {
                    assets::HIDE
                } else {
                    assets::BOOKMARK_FULL
                })
                .size(theme::r(MARK_PX))
                .text_color(theme::mix(pal.muted, pal.text, if on { 1.0 } else { h }))
        });
        let el = keyboard_target(div().id(id), pal, window)
            .w_full()
            .flex_shrink_0()
            .h(theme::r(32.0))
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
                    .whitespace_nowrap()
                    .child(SharedString::from(title)),
            )
            .children(mark)
            .when(faint, |el| el.opacity(FAINT + (1.0 - FAINT) * h));
        let el = if faint {
            el
        } else {
            self.movable(el, &key, &name, window, cx)
        };
        if on { raised(el, pal, window) } else { el }
    }

    fn icon(&self, path: &'static str, on: bool) -> AnyElement {
        let pal = self.palette;
        div()
            .flex_shrink_0()
            .size(theme::r(THUMB_PX))
            .flex()
            .items_center()
            .justify_center()
            .child(
                svg()
                    .path(path)
                    .size(theme::icon_small())
                    .text_color(if on { pal.text } else { pal.muted }),
            )
            .into_any_element()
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
        head: Head,
        hidden: bool,
        add: Option<(ClickHandler, &'static str)>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let pal = self.palette;
        let (label, key, to) = (head.label(), head.fold_key(), head.page());
        let folded = self.is_folded(key);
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
            .child(label);
        // The arrow shows only while the mouse is over the heading.
        let row_id = ElementId::Name(format!("side-caprow-{key}").into());
        let (row_h, on_row_hover) = motion::hover(row_id.clone(), window, cx);
        let fold = self.on_fold.clone();
        // No tooltips here: the word and its highlight say enough.
        let name = match to {
            _ if hidden => name.when_some(self.on_unhide.clone(), |el, f| {
                el.on_click(move |_, window, cx| f(head.key(), window, cx))
            }),
            Some(to) => goes_to(name, to, self.on_go.clone(), None),
            None => name.when_some(fold.clone(), |el, f| {
                el.on_click(move |_, window, cx| f(key, window, cx))
            }),
        };
        let arrow = fold.map(|f| {
            let id = ElementId::Name(format!("side-fold-{key}").into());
            let (ah, on_arrow_hover) = motion::hover(id.clone(), window, cx);
            div()
                .id(id)
                .flex_shrink_0()
                .opacity(row_h)
                .size(theme::r(22.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::r_ctl())
                .cursor_pointer()
                .on_hover(on_arrow_hover)
                .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, ah))
                .on_click(move |_, window, cx| f(key, window, cx))
                .child(
                    svg()
                        .path(if folded {
                            assets::CHEVRON_RIGHT
                        } else {
                            assets::CHEVRON_DOWN
                        })
                        .size(theme::r(12.0))
                        .text_color(theme::mix(pal.muted, pal.text, ah)),
                )
        });
        let menu = self.on_menu.clone().filter(|_| !hidden);
        let row = div()
            .id(row_id)
            .on_hover(on_row_hover)
            .when(hidden, |el| el.opacity(FAINT + (1.0 - FAINT) * row_h))
            .when_some(menu, |el, f| {
                el.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                    cx.stop_propagation();
                    f(Some(head.key()), ev, window, cx)
                })
            })
            .flex_shrink_0()
            .h(theme::r(30.0))
            .mt(theme::s12())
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
                        SharedString::from(format!("side-add-{label}")),
                        assets::PLUS,
                        pal,
                        window,
                        cx,
                    )
                    .tooltip(move |_, cx| tooltip_view(tip, None, pal, cx))
                    .on_click(move |ev, window, cx| f(ev, window, cx)),
                )
            });
        if hidden {
            row.into_any_element()
        } else {
            self.movable(row, head.key(), label, window, cx)
                .into_any_element()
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
            on,
            picture,
            faint,
            ..
        } = e;
        let name = title.clone();
        let id = ElementId::Name(id.into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let el = keyboard_target(div().id(id), pal, window)
            .flex_shrink_0()
            .w(theme::r(BARE_KEY_W))
            .h(theme::r(BARE_KEY_H))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::r_row())
            .cursor_pointer()
            .on_hover(on_hover)
            .when(!self.menu_open, |el| {
                el.tooltip(move |_, cx| tooltip_view(title.clone(), None, pal, cx))
            })
            .when(!on, |el| {
                el.bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
            })
            .child(lead)
            .when(faint, |el| el.opacity(FAINT + (1.0 - FAINT) * h));
        let el = if faint {
            el
        } else {
            self.movable(el, &key, &name, window, cx)
        };
        match (on, picture) {
            // A picture you're in gets a ring; an icon you're in, a raised key.
            (true, true) => el.border(theme::r(1.5)).border_color(pal.text),
            (true, false) => raised(el, pal, window),
            _ => el,
        }
    }

    fn divider(&self) -> AnyElement {
        div()
            .flex_shrink_0()
            .my(theme::s4())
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
    lead: AnyElement,
    title: String,
    depth: usize,
    on: bool,
    /// Its lead is a picture, so being in it shows as a ring.
    picture: bool,
    bookmarked: bool,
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

        for group in std::mem::take(&mut self.groups) {
            let head = group.head;
            // The tour lights up Profiles and Library.
            let lit = head.and_then(|h| match h {
                Head::Projects => None,
                Head::Profiles => Some("profiles"),
                Head::Library => Some("library"),
            });
            // Folded, a group keeps the place you're in and its bookmarks. Without names
            // there's no arrow to open it again, so everything shows.
            let folded = names && head.is_some_and(|h| self.is_folded(h.fold_key()));
            if let Some(h) = head {
                if names {
                    let add = match h {
                        Head::Projects => add_project.take().map(|f| (f, "Add a project")),
                        Head::Profiles => add_profile.take().map(|f| (f, "New profile")),
                        Head::Library => None,
                    };
                    let cap = self.caption(h, group.hidden, add, window, cx);
                    rows.push(marked(lit, cap));
                } else if !rows.is_empty() {
                    rows.push(self.divider());
                }
            }
            for row in group.rows {
                if folded && !row.on && !row.bookmarked && !row.hidden {
                    continue;
                }
                let picture = matches!(row.lead, Lead::Picture(_));
                let lead = match &row.lead {
                    Lead::Picture(p) => {
                        self.thumb(p, &row.title, if names { THUMB_PX } else { BARE_THUMB_PX })
                    }
                    Lead::Icon(path) => self.icon(path, row.on),
                };
                let faint = row.hidden || group.hidden;
                let el = self.entry(
                    Entry {
                        id: format!("side-{}", row.key),
                        key: row.key.clone(),
                        lead,
                        title: row.title,
                        depth: row.depth,
                        on: row.on,
                        picture,
                        bookmarked: row.bookmarked,
                        faint,
                    },
                    window,
                    cx,
                );
                let back = if group.hidden {
                    head.map_or_else(|| row.key.clone(), |h| h.key().to_string())
                } else {
                    row.key.clone()
                };
                let el = if faint {
                    el.when_some(self.on_unhide.clone(), |el, f| {
                        el.on_click(move |_, window, cx| f(&back, window, cx))
                    })
                } else {
                    let key = row.key;
                    goes_to(el, row.address, self.on_go.clone(), None).when_some(
                        self.on_menu.clone(),
                        |el, f| {
                            el.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                                cx.stop_propagation();
                                f(Some(&key), ev, window, cx)
                            })
                        },
                    )
                };
                rows.push(marked(lit, el.into_any_element()));
            }
        }

        // The foot: Settings, and hiding the names.
        let settings_on = self.settings_open;
        let gear = {
            let lead = self.icon(assets::SETTINGS, settings_on);
            let el = self.entry(
                Entry {
                    id: "side-settings".into(),
                    key: String::new(),
                    lead,
                    title: "Settings".into(),
                    depth: 0,
                    on: settings_on,
                    picture: false,
                    bookmarked: false,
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
        let done = self.on_done.take().map(|f| {
            let button = Button::new("side-hidden-done", "Done", pal).on_click(f);
            div()
                .flex_shrink_0()
                .pt(theme::s8())
                .pl(theme::r(if names { ROW_PAD_L } else { 0.0 }))
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s8())
                .text_token(theme::SMALL)
                .text_color(pal.muted)
                .when(names, |el| {
                    el.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child("Click one to bring it back."),
                    )
                })
                .child(button)
        });
        let foot = if names {
            div()
                .flex_shrink_0()
                .pt(theme::s8())
                .flex()
                .items_center()
                .gap(theme::s4())
                .child(div().flex_1().min_w_0().child(gear))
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
        let (left, blank, drop) = (
            self.on_over.clone(),
            self.on_menu.clone(),
            self.on_drop.take(),
        );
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
            // Outside the sidebar nothing's marked, so letting go there moves nothing.
            .when_some(left, |el, f| {
                el.on_drag_move::<SideDrag>(move |ev, window, cx| {
                    if !ev.bounds.contains(&ev.event.position) {
                        f(None, window, cx)
                    }
                })
            })
            .when_some(drop, |el, f| {
                el.on_drop::<SideDrag>(move |d, window, cx| f(&d.key, window, cx))
            })
            .when_some(blank, |el, f| {
                el.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                    f(None, ev, window, cx)
                })
            })
            .child(
                div()
                    .id("side-places")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .when(!names, |el| el.items_center().gap(theme::s4()))
                    .when(names, |el| el.gap(theme::r(2.0)))
                    .overflow_y_scroll()
                    .children(rows),
            )
            .children(done)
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
