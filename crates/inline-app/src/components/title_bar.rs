//! The title bar: Inline, Back, the open tabs, +, Go to anything, the inbox
//! and the Windows caption buttons. Every empty part drags the window.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, Bounds, ClickEvent, Context, ElementId, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Render, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, WindowControlArea, canvas, div,
    prelude::FluentBuilder, svg,
};

use crate::assets;
use crate::components::sidebar::SideDrag;
use crate::components::{
    ClickHandler, IndexHandler, icon_button, live_tooltip_view, motion, raised, sunk, tooltip_view,
};
use crate::tabs::Kind;
use crate::theme::{self, Palette, TextStyled};

/// Where the inbox button sits, so its panel can drop from under it.
#[derive(Default)]
pub struct TitleBarAnchors {
    pub inbox: Cell<Option<Bounds<Pixels>>>,
    /// The inbox's count as last drawn, which its tooltip reads while it shows.
    pub inbox_count: Cell<usize>,
    /// The tab being dragged, where it is now.
    pub held_tab: Cell<usize>,
    /// Where each tab is, as last drawn.
    tabs: RefCell<Vec<Bounds<Pixels>>>,
    /// Something from the sidebar is held over the bar: where its tab would go.
    place_at: Cell<Option<usize>>,
}

/// Where a tab dropped at `x` goes: after every one whose middle is left of it.
fn place_among(middles: impl Iterator<Item = Pixels>, x: Pixels) -> usize {
    middles.take_while(|m| *m < x).count()
}

/// A tab being dragged. The row itself shows where it goes, so nothing follows the pointer.
struct TabDrag;

impl Render for TabDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

/// Something from the sidebar let go over the tabs: its key, and where its tab goes.
pub type PlaceHandler = Rc<dyn Fn(&str, usize, &mut Window, &mut App) + 'static>;
pub type TabMoveHandler = Rc<dyn Fn(usize, usize, &mut Window, &mut App) + 'static>;

#[derive(Debug, Clone)]
pub struct TitleBarTab {
    pub title: String,
    pub kind: Kind,
    /// Something new arrived (an agent added to a board): a small dot on its icon.
    pub news: bool,
}

pub type TabMenuHandler = Rc<dyn Fn(usize, &MouseDownEvent, &mut Window, &mut App) + 'static>;

/// The picture that stands for each kind of place.
pub fn kind_icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Home => assets::HOME,
        Kind::Messages => assets::KNOCK,
        Kind::Notes => assets::NOTES,
        Kind::Saved => assets::SAVED,
        Kind::Boards => assets::BOARDS,
        Kind::Profiles => assets::PROFILES,
        Kind::Projects => assets::PROJECTS,
        Kind::Tools => assets::TOOLS,
        Kind::History => assets::HISTORY,
        Kind::Spellbook => assets::SPELLBOOK,
        Kind::Settings => assets::SETTINGS,
    }
}

#[derive(IntoElement)]
pub struct TitleBar {
    palette: Palette,
    tabs: Vec<TitleBarTab>,
    current: usize,
    inbox_open: bool,
    anchors: Rc<TitleBarAnchors>,
    /// Plugins' live controls, beside the tabs, such as "Recording 0:42 · Stop".
    live: Vec<AnyElement>,
    on_home: Option<ClickHandler>,
    on_back: Option<ClickHandler>,
    /// Shows the hidden list. Its place is kept when there's nothing to show, so the tabs
    /// never move.
    on_tab: Option<IndexHandler>,
    on_close: Option<IndexHandler>,
    on_tab_menu: Option<TabMenuHandler>,
    on_tab_move: Option<TabMoveHandler>,
    on_place: Option<PlaceHandler>,
    on_new_tab: Option<ClickHandler>,
    on_go: Option<ClickHandler>,
    inbox: Option<(usize, ClickHandler)>,
}

/// What a tab needs beside its title.
const TAB_EXTRA_PX: f32 = 68.0;
/// The room that opens for something held over the tabs.
const PLACE_GAP_PX: f32 = 116.0;

impl TitleBar {
    pub fn new(
        palette: Palette,
        anchors: Rc<TitleBarAnchors>,
        tabs: Vec<TitleBarTab>,
        current: usize,
    ) -> Self {
        Self {
            palette,
            tabs,
            current,
            inbox_open: false,
            anchors,
            live: Vec::new(),
            on_home: None,
            on_back: None,
            on_tab: None,
            on_close: None,
            on_tab_menu: None,
            on_tab_move: None,
            on_place: None,
            on_new_tab: None,
            on_go: None,
            inbox: None,
        }
    }

    pub fn inbox_open(mut self, open: bool) -> Self {
        self.inbox_open = open;
        self
    }

    pub fn live(mut self, live: Vec<AnyElement>) -> Self {
        self.live = live;
        self
    }

    pub fn on_home(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_home = Some(Box::new(f));
        self
    }

    /// Back in this tab; `None` while there's nowhere to go back to.
    pub fn on_back(mut self, f: Option<ClickHandler>) -> Self {
        self.on_back = f;
        self
    }

    pub fn on_tab(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_tab = Some(Rc::new(f));
        self
    }

    pub fn on_close(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }

    pub fn on_tab_menu(
        mut self,
        f: impl Fn(usize, &MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_tab_menu = Some(Rc::new(f));
        self
    }

    /// A tab dragged from one place to another.
    pub fn on_tab_move(
        mut self,
        f: impl Fn(usize, usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_tab_move = Some(Rc::new(f));
        self
    }

    /// Something from the sidebar dropped on the bar opens in a tab, where it was let go.
    pub fn on_place(mut self, f: impl Fn(&str, usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_place = Some(Rc::new(f));
        self
    }

    pub fn on_new_tab(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_new_tab = Some(Box::new(f));
        self
    }

    pub fn on_go(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_go = Some(Box::new(f));
        self
    }

    pub fn inbox(
        mut self,
        count: usize,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.inbox = Some((count, Box::new(f)));
        self
    }

    fn tab(
        &self,
        i: usize,
        tab: &TitleBarTab,
        width_px: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let pal = self.palette;
        let on = i == self.current;
        // The title's own width, its icon, the close button and the gaps between them.
        let wanted = theme::text_width(&tab.title, theme::SMALL_MEDIUM, window) + 1.0;
        let title_px = wanted.min(width_px - TAB_EXTRA_PX).max(0.0);
        let id = ElementId::NamedInteger("title-tab".into(), i as u64);
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let color = if on {
            pal.text
        } else {
            theme::mix(pal.muted, pal.text, h)
        };
        let select = self.on_tab.clone();
        let menu = self.on_tab_menu.clone();
        let middle = self.on_close.clone();
        let close = self.on_close.clone();
        let close_id = ElementId::NamedInteger("title-tab-close".into(), i as u64);
        let (ch, on_close_hover) = motion::hover(close_id.clone(), window, cx);
        let cross = div()
            .id(close_id)
            .size(theme::tab_close_box())
            .flex_shrink_0()
            .rounded(theme::r_seg())
            .flex()
            .items_center()
            .justify_center()
            .opacity(if on { 1.0 } else { h.max(ch) })
            .bg(theme::mix(
                pal.line_strong.opacity(0.0),
                pal.line_strong,
                ch,
            ))
            .on_hover(on_close_hover)
            .when_some(close, |el, f| {
                el.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    f(&i, window, cx)
                })
            })
            .child(
                svg()
                    .path(assets::CLOSE)
                    .size(theme::caption_icon_size())
                    .text_color(theme::mix(pal.muted, pal.text, ch)),
            );
        div()
            .id(id)
            .occlude()
            .relative()
            .h(theme::ctl_height())
            .w(theme::r(title_px + TAB_EXTRA_PX))
            .flex_shrink_0()
            .pl(theme::row_pad_y())
            .pr(theme::menu_pad())
            .flex()
            .items_center()
            .gap(theme::s8())
            .rounded(theme::r_ctl())
            .border(theme::hairline(window))
            // The edge's room, so opening one moves nothing.
            .border_color(pal.edge.opacity(0.0))
            .when(on, |el| raised(el, pal, window))
            .cursor_pointer()
            .text_token(theme::SMALL_MEDIUM)
            .text_color(color)
            .on_hover(on_hover)
            .when_some(select, |el, f| {
                el.on_click(move |_, window, cx| f(&i, window, cx))
            })
            .when_some(self.on_tab_move.clone(), |el, f| {
                let (pick, held) = (self.anchors.clone(), self.anchors.clone());
                el.on_drag(TabDrag, move |_, _, _, cx| {
                    pick.held_tab.set(i);
                    cx.new(|_| TabDrag)
                })
                .on_drag_move::<TabDrag>(move |ev, window, cx| {
                    let (x, from) = (ev.event.position.x, held.held_tab.get());
                    // Past the middle, in the way it's going: a wide tab and a narrow one
                    // would swap back and forth otherwise.
                    let past = if i > from {
                        x >= ev.bounds.center().x
                    } else {
                        x <= ev.bounds.center().x
                    };
                    if i != from && past && x >= ev.bounds.left() && x <= ev.bounds.right() {
                        held.held_tab.set(i);
                        f(from, i, window, cx);
                    }
                })
            })
            .when_some(middle, |el, f| {
                el.on_mouse_down(MouseButton::Middle, move |_, window, cx| f(&i, window, cx))
            })
            .when_some(menu, |el, f| {
                el.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                    f(i, ev, window, cx)
                })
            })
            .child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .child(
                        svg()
                            .path(kind_icon(tab.kind))
                            .size(theme::icon_small())
                            .text_color(color.opacity(0.8)),
                    )
                    .when(tab.news, |el| el.child(news_dot(pal, window))),
            )
            .child(
                div()
                    .w(theme::r(title_px))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(SharedString::from(theme::cut_to(
                        &tab.title,
                        theme::SMALL_MEDIUM,
                        title_px,
                        window,
                    ))),
            )
            .child(cross)
            .child(recorder({
                let anchors = self.anchors.clone();
                move |b| {
                    let mut all = anchors.tabs.borrow_mut();
                    if all.len() <= i {
                        all.resize(i + 1, b);
                    }
                    all[i] = b;
                }
            }))
            .into_any_element()
    }

    /// The room that opens between the tabs while something is held over them.
    fn place_gap(&self, window: &Window) -> AnyElement {
        sunk(
            div()
                .flex_shrink_0()
                .h(theme::ctl_height())
                .w(theme::r(PLACE_GAP_PX))
                .rounded(theme::r_ctl()),
            self.palette,
            window,
        )
        .into_any_element()
    }

    /// Takes what's dropped from the sidebar, over everything else on the bar. It's only there
    /// while something is held.
    fn place_catcher(&self, cx: &App) -> Option<AnyElement> {
        let f = self.on_place.clone().filter(|_| cx.has_active_drag())?;
        let (over, drop) = (self.anchors.clone(), self.anchors.clone());
        Some(
            div()
                .id("title-place")
                .absolute()
                .inset_0()
                .on_drag_move::<SideDrag>(move |ev, window, cx| {
                    let at = ev.event.position;
                    let place = (ev.bounds.contains(&at) && ev.drag(cx).opens()).then(|| {
                        let tabs = over.tabs.borrow();
                        place_among(tabs.iter().map(|b| b.center().x), at.x)
                    });
                    if over.place_at.replace(place) != place {
                        window.refresh();
                    }
                })
                .on_drop::<SideDrag>(move |d, window, cx| {
                    if let Some(at) = drop.place_at.take() {
                        f(&d.key, at, window, cx)
                    }
                })
                .into_any_element(),
        )
    }
}

/// A small dot for something new, in the text colour: no colour of its own.
pub fn news_dot(pal: Palette, window: &Window) -> impl IntoElement {
    div()
        .absolute()
        .top(theme::r(-2.0))
        .right(theme::r(-3.0))
        .size(theme::r(7.0))
        .rounded_full()
        .bg(pal.text)
        .border(theme::hairline(window))
        .border_color(pal.shell)
}

fn recorder(cell: impl Fn(Bounds<Pixels>) + 'static) -> impl IntoElement {
    canvas(move |bounds, _, _| cell(bounds), |_, _, _, _| {})
        .absolute()
        .size_full()
}

impl RenderOnce for TitleBar {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let is_maximized = window.is_maximized();
        let width = theme::window_width(window);
        let narrow = width < theme::TOP_BAR_SEARCH_BREAKPOINT;
        let line = theme::hairline(window);

        let (bh, on_brand_hover) = motion::hover("title-brand", window, cx);
        let brand = div()
            .id("title-brand")
            .occlude()
            .flex_shrink_0()
            .h(theme::ctl_height())
            .px(theme::s8())
            .flex()
            .items_center()
            .rounded(theme::r_ctl())
            .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, bh))
            .cursor_pointer()
            .on_hover(on_brand_hover)
            .text_token(theme::BODY_STRONG)
            .text_color(pal.text)
            .when_some(self.on_home.take(), |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .child("Inline");

        // Tabs share what's left once everything else has its room, and squeeze together.
        let fixed = if narrow { 420.0 } else { 600.0 };
        let each = ((width - fixed) / self.tabs.len().max(1) as f32)
            .clamp(theme::TAB_MIN_PX, theme::TAB_MAX_PX);
        let list = std::mem::take(&mut self.tabs);
        let mut tabs = div()
            .flex()
            .items_center()
            .min_w_0()
            .overflow_hidden()
            .gap(theme::seg_gap());
        if !cx.has_active_drag() {
            self.anchors.place_at.set(None);
        }
        self.anchors.tabs.borrow_mut().truncate(list.len());
        let gap = self.anchors.place_at.get();
        for (i, tab) in list.iter().enumerate() {
            if gap == Some(i) {
                tabs = tabs.child(self.place_gap(window));
            }
            tabs = tabs.child(self.tab(i, tab, each, window, cx));
        }
        if gap.is_some_and(|g| g >= list.len()) {
            tabs = tabs.child(self.place_gap(window));
        }
        let catcher = self.place_catcher(cx);

        let (fh, on_find_hover) = motion::hover("title-go", window, cx);
        let find = div()
            .id("title-go")
            .occlude()
            .flex_shrink_0()
            .when(!narrow, |el| el.w(theme::search_field_width()))
            .h(theme::ctl_height())
            .px(theme::ctl_pad_x())
            .flex()
            .items_center()
            .gap(theme::s8())
            .rounded(theme::r_ctl())
            .bg(pal.well)
            .border(line)
            .border_color(theme::mix(pal.line, pal.line_strong, fh))
            .cursor_pointer()
            .text_token(theme::SMALL)
            .text_color(theme::mix(pal.muted, pal.text, fh))
            .on_hover(on_find_hover)
            .when_some(self.on_go.take(), |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .child(
                svg()
                    .path(assets::SEARCH)
                    .size(theme::icon_small())
                    .text_color(pal.muted),
            )
            .when(!narrow, |el| {
                el.child(div().flex_1().child("Go to anything"))
            })
            .child("Ctrl K");

        let inbox_open = self.inbox_open;
        let inbox = self.inbox.take().map(|(count, click)| {
            let anchors = self.anchors.clone();
            anchors.inbox_count.set(count);
            let live = anchors.clone();
            icon_button("title-inbox", assets::INBOX, pal, window, cx)
                .relative()
                .when(inbox_open, |el| el.bg(pal.control))
                .tab_index(0)
                .border(line)
                .border_color(pal.muted.opacity(0.0))
                .when(crate::components::keyboard_focus(), |el| {
                    el.focus(|style| style.border_color(pal.muted))
                })
                .tooltip(move |_, cx| {
                    let live = live.clone();
                    live_tooltip_view(
                        move || match live.inbox_count.get() {
                            0 => "Inbox".into(),
                            n => format!("Inbox, {n} waiting").into(),
                        },
                        pal,
                        cx,
                    )
                })
                .on_click(move |event, window, cx| click(event, window, cx))
                .child(recorder(move |b| anchors.inbox.set(Some(b))))
                .when(count > 0, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(theme::badge_offset())
                            .right(theme::badge_offset())
                            .min_w(theme::s16())
                            .h(theme::s16())
                            .px(theme::s4())
                            .rounded_full()
                            .bg(pal.badge)
                            .text_color(pal.on_dark())
                            .text_token(theme::TINY)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(SharedString::from(count.to_string())),
                    )
                })
        });

        let max_icon = if is_maximized {
            assets::CAPTION_RESTORE
        } else {
            assets::CAPTION_MAX
        };
        let mut caption = div()
            .flex()
            .items_center()
            .h_full()
            .ml(theme::s8())
            .flex_shrink_0();
        for (id, icon, area) in [
            ("caption-min", assets::CAPTION_MIN, WindowControlArea::Min),
            ("caption-max", max_icon, WindowControlArea::Max),
            (
                "caption-close",
                assets::CAPTION_CLOSE,
                WindowControlArea::Close,
            ),
        ] {
            caption = caption.child(caption_btn(id, icon, area, pal, window, cx));
        }

        // Every empty pixel drags the window, leaving the top 4 px free when windowed so the
        // native resize border keeps working.
        let drag_backdrop = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .when(is_maximized, |el| el.top_0())
            .when(!is_maximized, |el| el.top(theme::s4()))
            .window_control_area(WindowControlArea::Drag);

        let back_off = self.on_back.is_none();
        div()
            .relative()
            .w_full()
            .h(theme::title_bar_height())
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(theme::s4())
            .pl(theme::s12())
            .bg(pal.bar)
            .child(drag_backdrop)
            .child(brand)
            .child(
                icon_button("title-back", assets::BACK, pal, window, cx)
                    .tooltip(move |_, cx| tooltip_view("Back", Some("Alt+←"), pal, cx))
                    .when(back_off, |el| el.opacity(0.35))
                    .when_some(self.on_back, |el, f| {
                        el.on_click(move |ev, window, cx| f(ev, window, cx))
                    }),
            )
            .child(tabs)
            .child(
                icon_button("title-new-tab", assets::PLUS, pal, window, cx)
                    .tooltip(move |_, cx| {
                        tooltip_view("Open in a new tab", Some("Ctrl+T"), pal, cx)
                    })
                    .when_some(self.on_new_tab, |el, f| {
                        el.on_click(move |ev, window, cx| f(ev, window, cx))
                    }),
            )
            .children(
                self.live
                    .into_iter()
                    .map(|el| div().ml(theme::s8()).flex_shrink_0().occlude().child(el)),
            )
            .child(div().flex_1().min_w(theme::s16()).h_full())
            .child(find)
            .when_some(inbox, |el, inbox| el.child(inbox))
            .child(caption)
            .children(catcher)
    }
}

fn caption_btn(
    id: &'static str,
    icon_path: &'static str,
    area: WindowControlArea,
    pal: Palette,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let (h, on_hover) = motion::hover(id, window, cx);
    div()
        .id(id)
        .occlude()
        .w(theme::caption_btn_width())
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .window_control_area(area)
        .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
        .on_hover(on_hover)
        .child(
            svg()
                .path(icon_path)
                .size(theme::caption_icon_size())
                .text_color(theme::mix(pal.muted, pal.text, h)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dropped_place_goes_between_the_tabs_it_is_between() {
        let at = |x: f32| place_among([50.0, 150.0, 250.0].map(Pixels::from).into_iter(), x.into());
        assert_eq!([at(10.0), at(60.0), at(200.0), at(900.0)], [0, 1, 2, 3]);
        assert_eq!(place_among(std::iter::empty(), Pixels::ZERO), 0);
    }
}
