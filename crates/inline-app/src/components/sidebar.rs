//! The sidebar: one column for getting anywhere. Home at the top, then your
//! projects and profiles, each by its own picture and name, then the library of things
//! that belong to no one place (notes, saved things, boards, tools), and Settings at the foot.
//!
//! Each group folds away under its arrow, keeping only the place you're in. The name over
//! Projects and Profiles opens the page of every one of them.
//!
//! Its names can be hidden: it then narrows to the pictures and icons alone, each with its
//! name as a tooltip. A board or a note is reached from its place or from the library, so
//! there is no second list beside the page.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ObjectFit, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Window, div, img, prelude::FluentBuilder, svg,
};

use crate::assets;
use crate::components::title_bar::kind_icon;
use crate::components::{ClickHandler, icon_button, keyboard_target, motion, raised, tooltip_view};
use crate::tabs::{Address, Kind};
use crate::theme::{self, Palette, TextStyled};

/// A click on somewhere to go.
pub type GoHandler = Rc<dyn Fn(&Address, How, &mut Window, &mut App) + 'static>;
/// A right-click on somewhere to go.
pub type GoMenuHandler = Rc<dyn Fn(&Address, &MouseDownEvent, &mut Window, &mut App) + 'static>;
/// A press on the sidebar's edge, which starts dragging it wider or narrower.
pub type ResizeHandler = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>;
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

/// The library: what belongs to no one place.
const LIBRARY: [Kind; 5] = [
    Kind::Messages,
    Kind::Notes,
    Kind::Saved,
    Kind::Boards,
    Kind::Tools,
];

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
/// The sidebar's own padding each side.
const SIDE_PAD_L: f32 = 8.0;
const SIDE_PAD_R: f32 = 10.0;

/// How wide the sidebar is, in design px: its own width with names, or the narrow one.
pub fn width_px(names: bool, width: f32) -> f32 {
    if names { width } else { BARE_PX }
}

/// A project or profile in the sidebar.
#[derive(Debug, Clone)]
pub struct PlaceRow {
    pub address: Address,
    pub title: String,
    /// A profile inside another steps in.
    pub depth: usize,
    /// A small copy of its newest picture, when it has one.
    pub picture: Option<PathBuf>,
    /// Bookmarked: it carries a small mark and stays when its group is folded.
    pub bookmarked: bool,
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
    projects: Vec<PlaceRow>,
    profiles: Vec<PlaceRow>,
    /// The groups folded away, by key.
    folded: Vec<String>,
    on_go: Option<GoHandler>,
    on_menu: Option<GoMenuHandler>,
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
            projects: Vec::new(),
            profiles: Vec::new(),
            folded: Vec::new(),
            on_go: None,
            on_menu: None,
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

    pub fn settings_open(mut self, open: bool) -> Self {
        self.settings_open = open;
        self
    }

    pub fn places(mut self, projects: Vec<PlaceRow>, profiles: Vec<PlaceRow>) -> Self {
        self.projects = projects;
        self.profiles = profiles;
        self
    }

    pub fn on_go(mut self, f: GoHandler) -> Self {
        self.on_go = Some(f);
        self
    }

    pub fn on_menu(mut self, f: GoMenuHandler) -> Self {
        self.on_menu = Some(f);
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

    /// The library place an address belongs to, so a note lights Notes.
    fn library_on(&self, kind: Kind) -> bool {
        match kind {
            Kind::Home => self.here == Address::Home,
            _ => {
                !matches!(self.here, Address::Profile(..) | Address::Project(..))
                    && self.here.kind() == kind
            }
        }
    }

    /// A place's picture, or its initials on a plain key.
    fn thumb(&self, row: &PlaceRow, size: f32) -> AnyElement {
        let pal = self.palette;
        let base = div()
            .flex_shrink_0()
            .size(theme::r(size))
            .rounded(theme::r(size * 0.27))
            .overflow_hidden()
            .border(theme::r(1.0))
            .border_color(pal.line);
        match &row.picture {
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
                    initials(&row.title)
                } else {
                    initials(&row.title).chars().take(1).collect()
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
            lead,
            title,
            depth,
            on,
            bookmarked,
            ..
        } = e;
        let id = ElementId::Name(id.into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let indent = 14.0 * depth as f32;
        let mark_room = if bookmarked { MARK_PX + ROW_GAP } else { 0.0 };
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
        let mark = bookmarked.then(|| {
            svg()
                .flex_shrink_0()
                .path(assets::BOOKMARK_FULL)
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
            .children(mark);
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
        label: &'static str,
        key: &'static str,
        to: Option<Address>,
        add: Option<(ClickHandler, &'static str)>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let pal = self.palette;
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
        div()
            .id(row_id)
            .on_hover(on_row_hover)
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
            })
            .into_any_element()
    }

    /// One place or kind with its name hidden: its picture or icon in a key, its name as a
    /// tooltip.
    fn key(&self, e: Entry, window: &mut Window, cx: &mut App) -> gpui::Stateful<gpui::Div> {
        let pal = self.palette;
        let Entry {
            id,
            lead,
            title,
            on,
            picture,
            ..
        } = e;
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
            .tooltip(move |_, cx| tooltip_view(title.clone(), None, pal, cx))
            .when(!on, |el| {
                el.bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
            })
            .child(lead);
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
    lead: AnyElement,
    title: String,
    depth: usize,
    on: bool,
    /// Its lead is a picture, so being in it shows as a ring.
    picture: bool,
    bookmarked: bool,
}

impl Entry {
    /// A kind of place, with its icon.
    fn kind(id: impl Into<String>, lead: AnyElement, title: &str, on: bool) -> Self {
        Self {
            id: id.into(),
            lead,
            title: title.into(),
            depth: 0,
            on,
            picture: false,
            bookmarked: false,
        }
    }
}

impl RenderOnce for Sidebar {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let go = self.on_go.clone();
        let menu = self.on_menu.clone();
        let names = self.names;
        let mut rows: Vec<AnyElement> = Vec::new();

        // Home.
        let home_on = self.library_on(Kind::Home);
        let home = self.entry(
            Entry::kind(
                "side-home",
                self.icon(assets::HOME, home_on),
                "Home",
                home_on,
            ),
            window,
            cx,
        );
        rows.push(goes_to(home, Address::Home, go.clone(), None).into_any_element());

        // Projects, then profiles.
        let add_project = self.on_add_project.take();
        let add_profile = self.on_add_profile.take();
        for (label, key, to, places, add, tip) in [
            (
                "Projects",
                "projects",
                Address::Projects,
                std::mem::take(&mut self.projects),
                add_project,
                "Add a project",
            ),
            (
                "Profiles",
                "profiles",
                Address::Profiles,
                std::mem::take(&mut self.profiles),
                add_profile,
                "New profile",
            ),
        ] {
            // Folded, a group keeps the place you're in and its bookmarks. Without names
            // there's no arrow to open it again, so everything shows.
            let folded = names && self.is_folded(key);
            let lit = (key == "profiles").then_some("profiles");
            if names {
                let cap = self.caption(label, key, Some(to), add.map(|f| (f, tip)), window, cx);
                rows.push(marked(lit, cap));
            } else {
                rows.push(self.divider());
            }
            for (i, p) in places.iter().enumerate() {
                let on = p.address.same_place(&self.here);
                if folded && !on && !p.bookmarked {
                    continue;
                }
                let id = format!("side-{label}-{i}-{}", p.address);
                let lead = self.thumb(p, if names { THUMB_PX } else { BARE_THUMB_PX });
                let el = self.entry(
                    Entry {
                        id,
                        lead,
                        title: p.title.clone(),
                        depth: p.depth,
                        on,
                        picture: true,
                        bookmarked: p.bookmarked,
                    },
                    window,
                    cx,
                );
                rows.push(marked(
                    lit,
                    goes_to(el, p.address.clone(), go.clone(), menu.clone()).into_any_element(),
                ));
            }
        }

        // The library.
        let folded = names && self.is_folded("library");
        if names {
            let cap = self.caption("Library", "library", None, None, window, cx);
            rows.push(marked(Some("library"), cap));
        } else {
            rows.push(self.divider());
        }
        for kind in LIBRARY {
            let on = self.library_on(kind);
            if folded && !on {
                continue;
            }
            let lead = self.icon(kind_icon(kind), on);
            let id = format!("side-{}", kind.label());
            let el = self.entry(Entry::kind(id, lead, kind.label(), on), window, cx);
            let to = match kind {
                Kind::Messages => Address::Messages,
                Kind::Notes => Address::Notes,
                Kind::Saved => Address::Saved,
                Kind::Boards => Address::Boards,
                _ => Address::Tools,
            };
            rows.push(marked(
                Some("library"),
                goes_to(el, to, go.clone(), None).into_any_element(),
            ));
        }

        // The foot: Settings, and hiding the names.
        let settings_on = self.settings_open;
        let gear = {
            let lead = self.icon(assets::SETTINGS, settings_on);
            let el = self.entry(
                Entry::kind("side-settings", lead, "Settings", settings_on),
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
        div()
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
