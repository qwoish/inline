//! The sidebar (what kind of thing) and the list beside it (which one), the design

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder, svg,
};

use crate::assets;
use crate::components::title_bar::kind_icon;
use crate::components::{ClickHandler, icon_button, keyboard_target, motion, raised, tooltip_view};
use crate::tabs::{Address, Kind};
use crate::theme::{self, Palette, TextStyled};

type KindHandler = Rc<dyn Fn(&Kind, &mut Window, &mut App) + 'static>;
/// A click on somewhere to go.
pub type GoHandler = Rc<dyn Fn(&Address, How, &mut Window, &mut App) + 'static>;
/// A right-click on somewhere to go.
pub type GoMenuHandler = Rc<dyn Fn(&Address, &MouseDownEvent, &mut Window, &mut App) + 'static>;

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

/// The places that can be dragged into another order. Settings stays at the foot.
pub const RAIL: [Kind; 7] = [
    Kind::Home,
    Kind::Notes,
    Kind::Saved,
    Kind::Boards,
    Kind::Profiles,
    Kind::Projects,
    Kind::Tools,
];

/// The words under the icons: as small as text goes, and not bold.
const LABEL: theme::TextStyleToken = theme::TextStyleToken {
    weight: gpui::FontWeight::NORMAL,
    ..theme::TINY
};
/// Design px: the sidebar's own padding each side, and a place's inside its key.
const RAIL_PAD: f32 = 7.0;
const KEY_PAD: f32 = 5.0;
/// The icons: a notch under the 21 before, never under 16 window px.
fn icon() -> f32 {
    theme::at_least(19.5, 16.0)
}
/// The key round an icon: only the icon is raised when it's the place you're in, so the
/// sidebar reads as a column of icons with their names, not a stack of slabs.
fn well_w() -> f32 {
    icon() + 19.0
}
fn well_h() -> f32 {
    icon() + 9.0
}
const KEY_TOP: f32 = 4.0;
const KEY_UNDER_ICON: f32 = 4.0;
const KEY_BOTTOM: f32 = 5.0;
/// Between two places.
const KEY_GAP: f32 = 8.0;
/// How long a press is held before the place lifts to be dragged.
pub const HOLD: std::time::Duration = std::time::Duration::from_millis(320);

/// The sidebar's order from settings: names it knows, each once, then any it didn't list.
pub fn rail_order(saved: &[String]) -> Vec<Kind> {
    let mut out: Vec<Kind> = Vec::new();
    for name in saved {
        if let Some(k) = RAIL.iter().find(|k| k.label().eq_ignore_ascii_case(name))
            && !out.contains(k)
        {
            out.push(*k);
        }
    }
    for k in RAIL {
        if !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// How wide the sidebar is, in design px: wide enough that the longest word under an icon
/// fits on one line at any size.
pub fn rail_px(window: &Window) -> f32 {
    let widest = RAIL
        .iter()
        .map(|k| theme::text_width(k.label(), LABEL, window))
        .fold(0.0, f32::max);
    theme::SIDEBAR_PX
        .max((widest + 2.0 * (RAIL_PAD + KEY_PAD) + 2.0).ceil())
        .max((well_w() + 2.0 * (RAIL_PAD + 2.0)).ceil())
}

/// From the top of one place to the top of the next, in design px.
pub fn rail_pitch() -> f32 {
    key_height(true) + KEY_GAP
}

fn key_height(word: bool) -> f32 {
    let line = LABEL.line_px * LABEL.size_design() / LABEL.size_px;
    if word {
        KEY_TOP + well_h() + KEY_UNDER_ICON + line + KEY_BOTTOM
    } else {
        KEY_TOP + well_h() + KEY_TOP
    }
}

/// A press on a place, and where it was (window px).
type PressHandler = Rc<dyn Fn(&(Kind, f32), &mut Window, &mut App) + 'static>;
type ReleaseHandler = Rc<dyn Fn(&(), &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct Sidebar {
    palette: Palette,
    current: Kind,
    order: Vec<Kind>,
    /// Each place's offset from its slot, in design px, in `order`'s order.
    offsets: Vec<f32>,
    lifted: Option<Kind>,
    settings_open: bool,
    on_kind: Option<KindHandler>,
    on_press: Option<PressHandler>,
    on_release: Option<ReleaseHandler>,
}

impl Sidebar {
    pub fn new(palette: Palette, current: Kind) -> Self {
        Self {
            palette,
            current,
            order: RAIL.to_vec(),
            offsets: Vec::new(),
            lifted: None,
            settings_open: false,
            on_kind: None,
            on_press: None,
            on_release: None,
        }
    }

    pub fn order(mut self, order: Vec<Kind>, offsets: Vec<f32>, lifted: Option<Kind>) -> Self {
        self.order = order;
        self.offsets = offsets;
        self.lifted = lifted;
        self
    }

    pub fn on_kind(mut self, f: impl Fn(&Kind, &mut Window, &mut App) + 'static) -> Self {
        self.on_kind = Some(Rc::new(f));
        self
    }

    /// Settings is open over the page: the gear shows pressed.
    pub fn settings_open(mut self, open: bool) -> Self {
        self.settings_open = open;
        self
    }

    /// A left press on a place that can be dragged.
    pub fn on_press(mut self, f: impl Fn(&(Kind, f32), &mut Window, &mut App) + 'static) -> Self {
        self.on_press = Some(Rc::new(f));
        self
    }

    /// The button let go anywhere, so a press that never lifted is forgotten.
    pub fn on_release(mut self, f: impl Fn(&(), &mut Window, &mut App) + 'static) -> Self {
        self.on_release = Some(Rc::new(f));
        self
    }

    fn item(&self, kind: Kind, offset: f32, window: &mut Window, cx: &mut App) -> AnyElement {
        let pal = self.palette;
        let on = if kind == Kind::Settings {
            self.settings_open
        } else {
            kind == self.current
        };
        let lifted = self.lifted == Some(kind);
        let id = ElementId::Name(format!("side-{}", kind.label()).into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let h = if self.lifted.is_some() && !lifted {
            0.0
        } else {
            h
        };
        let color = if on || lifted {
            pal.text
        } else {
            theme::mix(pal.muted, pal.text, h)
        };
        let cb = self.on_kind.clone();
        let press = self.on_press.clone().filter(|_| kind != Kind::Settings);
        let release = self.on_release.clone().filter(|_| kind != Kind::Settings);
        // A gear means settings everywhere, so it has no word under it.
        let word = kind != Kind::Settings;
        let well = div()
            .flex_shrink_0()
            .w(theme::r(well_w()))
            .h(theme::r(well_h()))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::r_row())
            .when(!on && !lifted, |el| {
                el.bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
            })
            .child(
                svg()
                    .flex_shrink_0()
                    .path(kind_icon(kind))
                    .size(theme::r(icon()))
                    .text_color(color),
            );
        let well = if on && !lifted {
            raised(well, pal, window)
        } else {
            well
        };
        let el = keyboard_target(div().id(id), pal, window)
            .relative()
            .top(theme::r(offset))
            .w_full()
            .h(theme::r(key_height(word)))
            .flex_shrink_0()
            .pt(theme::r(KEY_TOP))
            .flex()
            .flex_col()
            .items_center()
            .gap(theme::r(KEY_UNDER_ICON))
            .rounded(theme::r_row())
            .whitespace_nowrap()
            .cursor_pointer()
            .text_token(LABEL)
            .text_color(color)
            .on_hover(on_hover)
            .when_some(press, |el, f| {
                el.on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    f(&(kind, f32::from(ev.position.y)), window, cx)
                })
            })
            .when_some(release, |el, f| {
                let out = f.clone();
                el.on_mouse_up(MouseButton::Left, move |_, window, cx| f(&(), window, cx))
                    .on_mouse_up_out(MouseButton::Left, move |_, window, cx| out(&(), window, cx))
            })
            .when_some(cb, |el, f| {
                el.on_click(move |_, window, cx| f(&kind, window, cx))
            })
            .child(well)
            .when(word, |el| el.child(kind.label()));
        if lifted {
            gpui::deferred(
                el.bg(pal.control)
                    .shadow(pal.shadow_lifted(window))
                    .cursor(gpui::CursorStyle::ClosedHand),
            )
            .with_priority(1)
            .into_any_element()
        } else {
            el.into_any_element()
        }
    }
}

impl RenderOnce for Sidebar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut rows: Vec<AnyElement> = Vec::new();
        for (i, kind) in self.order.iter().enumerate() {
            let off = self.offsets.get(i).copied().unwrap_or(0.0);
            rows.push(self.item(*kind, off, window, cx));
        }
        let gear = self.item(Kind::Settings, 0.0, window, cx);
        // The places scroll in a short window; the gear always stays at the foot.
        div()
            .flex_shrink_0()
            .w(theme::r(rail_px(window)))
            .h_full()
            .px(theme::r(RAIL_PAD))
            .pt(theme::s4())
            .pb(theme::r(RAIL_PAD))
            .flex()
            .flex_col()
            .gap(theme::r(KEY_GAP))
            .child(
                div()
                    .id("sidebar")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(theme::r(KEY_GAP))
                    .overflow_y_scroll()
                    .children(rows),
            )
            .child(gear)
    }
}

/// One thing in the list.
#[derive(Debug, Clone)]
pub struct ListRow {
    pub address: Address,
    pub title: String,
    pub depth: usize,
    /// Something new arrived (an agent added to a board): a small dot before the colour.
    pub news: bool,
}

#[derive(Debug, Clone)]
pub struct ListGroup {
    /// Empty for none.
    pub heading: String,
    pub rows: Vec<ListRow>,
}

#[derive(IntoElement)]
pub struct SideList {
    palette: Palette,
    title: SharedString,
    groups: Vec<ListGroup>,
    here: Address,
    floating: bool,
    empty: SharedString,
    add_label: SharedString,
    on_add: Option<ClickHandler>,
    on_hide: Option<ClickHandler>,
    on_go: Option<GoHandler>,
    on_menu: Option<GoMenuHandler>,
    /// Width in px at 100%.
    width: f32,
    on_resize: Option<ResizeHandler>,
}

/// A press on the list's edge, which starts dragging it wider or narrower.
pub type ResizeHandler = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>;

impl SideList {
    pub fn new(
        palette: Palette,
        title: impl Into<SharedString>,
        groups: Vec<ListGroup>,
        here: Address,
    ) -> Self {
        Self {
            palette,
            title: title.into(),
            groups,
            here,
            floating: false,
            empty: SharedString::default(),
            add_label: SharedString::default(),
            on_add: None,
            on_hide: None,
            on_go: None,
            on_menu: None,
            width: theme::LIST_PX,
            on_resize: None,
        }
    }

    pub fn width(mut self, px: f32) -> Self {
        self.width = px;
        self
    }

    /// Its right edge drags, when it's beside the page.
    pub fn on_resize(mut self, f: ResizeHandler) -> Self {
        self.on_resize = Some(f);
        self
    }

    /// Over the page rather than beside it, in a narrow window.
    pub fn floating(mut self, floating: bool) -> Self {
        self.floating = floating;
        self
    }

    /// Said when there's nothing to list.
    pub fn empty(mut self, sentence: impl Into<SharedString>) -> Self {
        self.empty = sentence.into();
        self
    }

    pub fn on_add(
        mut self,
        label: impl Into<SharedString>,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.add_label = label.into();
        self.on_add = Some(Box::new(f));
        self
    }

    pub fn on_hide(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_hide = Some(Box::new(f));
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

    fn row(&self, group: usize, row: ListRow, window: &mut Window, cx: &mut App) -> AnyElement {
        let pal = self.palette;
        let on = row.address.same_place(&self.here);
        let id = ElementId::Name(format!("list-{group}-{}", row.address).into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        // The list's width changes, and a no-wrap line keeps its first measure: cut it here.
        // What's left after the list's and the row's padding.
        let room = self.width
            - 12.0
            - (10.0 + 16.0 * row.depth as f32)
            - 10.0
            - if row.news { 15.0 } else { 0.0 }
            - 2.0;
        let title = theme::cut_to(&row.title, theme::SMALL_MEDIUM, room, window);
        let el = div()
            .id(id)
            .w_full()
            .flex_shrink_0()
            .h(theme::list_row_height())
            .pl(theme::list_indent(row.depth))
            .pr(theme::row_pad_y())
            .flex()
            .items_center()
            .gap(theme::row_pad_y())
            .rounded(theme::r_ctl())
            .border(theme::hairline(window))
            .border_color(pal.edge.opacity(0.0))
            .when(!on, |el| {
                el.bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
            })
            .cursor_pointer()
            .text_token(theme::SMALL_MEDIUM)
            .text_color(if on { pal.text } else { pal.ink })
            .on_hover(on_hover)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(SharedString::from(title)),
            )
            .when(row.news, |el| {
                el.child(
                    div()
                        .flex_shrink_0()
                        .size(theme::r(7.0))
                        .rounded_full()
                        .bg(pal.text),
                )
            });
        let el = if on { raised(el, pal, window) } else { el };
        goes_to(el, row.address, self.on_go.clone(), self.on_menu.clone()).into_any_element()
    }
}

impl RenderOnce for SideList {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let add_label = self.add_label.clone();
        let header = div()
            .flex_shrink_0()
            .pl(theme::row_pad_y())
            .pb(theme::s8())
            .flex()
            .items_center()
            .text_token(theme::BODY_STRONG)
            .text_color(pal.text)
            .child(div().flex_1().child(self.title.clone()))
            .when_some(self.on_add.take(), |el, f| {
                el.child(
                    icon_button("list-add", assets::PLUS, pal, window, cx)
                        .tooltip(move |_, cx| tooltip_view(add_label.clone(), None, pal, cx))
                        .on_click(move |ev, window, cx| f(ev, window, cx)),
                )
            })
            .when_some(self.on_hide.take(), |el, f| {
                el.child(
                    icon_button("list-hide", assets::SIDE_LIST, pal, window, cx)
                        .tooltip(move |_, cx| {
                            tooltip_view("Hide this list", Some("Ctrl+\\"), pal, cx)
                        })
                        .on_click(move |ev, window, cx| f(ev, window, cx)),
                )
            });

        let mut rows = div()
            .id("side-list-rows")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_y_scroll();
        let groups = std::mem::take(&mut self.groups);
        if groups.iter().all(|g| g.rows.is_empty()) && !self.empty.is_empty() {
            rows = rows.child(
                div()
                    .px(theme::row_pad_y())
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(self.empty.clone()),
            );
        }
        for (g, group) in groups.into_iter().enumerate() {
            if group.rows.is_empty() {
                continue;
            }
            if !group.heading.is_empty() {
                rows = rows.child(
                    div()
                        .flex_shrink_0()
                        .px(theme::row_pad_y())
                        .pt(if g == 0 { theme::s4() } else { theme::s16() })
                        .pb(theme::s4())
                        .text_token(theme::SMALL_MEDIUM)
                        .text_color(pal.muted)
                        .child(SharedString::from(group.heading)),
                );
            }
            for row in group.rows {
                rows = rows.child(self.row(g, row, window, cx));
            }
        }

        let edge = self.on_resize.take().filter(|_| !self.floating).map(|f| {
            div()
                .id("list-edge")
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
            .w(theme::r(self.width))
            .h_full()
            .pt(theme::menu_pad())
            .pb(theme::s8())
            .pl(theme::s4())
            .pr(theme::s8())
            .flex()
            .flex_col()
            .when(self.floating, |el| {
                el.absolute()
                    .left(theme::r(rail_px(window)))
                    .top_0()
                    .bg(pal.bar)
                    .shadow(pal.shadow_float(window))
                    .occlude()
            })
            .child(header)
            .child(rows)
            .children(edge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_order_keeps_every_place_once() {
        let saved = ["Tools", "notes", "Tools", "Settings", "Nowhere"].map(String::from);
        let order = rail_order(&saved);
        assert_eq!(order.len(), RAIL.len());
        assert_eq!(&order[..3], &[Kind::Tools, Kind::Notes, Kind::Home]);
        assert!(!order.contains(&Kind::Settings));
        assert_eq!(rail_order(&[]), RAIL.to_vec());
    }
}
