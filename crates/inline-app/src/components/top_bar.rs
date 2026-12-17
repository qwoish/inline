//! The quiet 48 px top bar: "Inline" as a word, tabs (Home, the profile tab with its
//! menu chevron, one per plugin), the search field, a quiet Settings button and the Windows
//! caption buttons. Every empty part drags the window.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, Bounds, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, WindowControlArea,
    canvas, div, prelude::FluentBuilder, svg,
};

use crate::assets;
use crate::components::{
    Button, ButtonKind, ClickHandler, StrHandler, focus_ring, motion, tooltip_view,
};
use crate::theme::{self, Palette, TextStyled};

/// Where the profile tab and the search field sit, so their floats can drop from under them.
#[derive(Default)]
pub struct TopBarAnchors {
    pub profile_tab: Cell<Option<Bounds<Pixels>>>,
    pub search: Cell<Option<Bounds<Pixels>>>,
    pub inbox: Cell<Option<Bounds<Pixels>>>,
    pub tools_tab: Cell<Option<Bounds<Pixels>>>,
}

#[derive(Debug, Clone)]
pub struct TopBarTab {
    pub id: String,
    pub label: String,
    pub active: bool,
    /// The profile tab: ends in a chevron that opens the profile menu.
    pub menu: bool,
    pub focused: bool,
}

#[derive(IntoElement)]
pub struct TopBar {
    palette: Palette,
    tabs: Vec<TopBarTab>,
    settings_open: bool,
    menu_open: bool,
    inbox_open: bool,
    anchors: Rc<TopBarAnchors>,
    on_select_tab: Option<StrHandler>,
    on_profile_menu: Option<ClickHandler>,
    on_tools_menu: Option<ClickHandler>,
    tools_menu_open: bool,
    /// Plugins' live controls, right of the tabs, such as "Recording 0:42 · Stop".
    live: Vec<gpui::AnyElement>,
    on_search: Option<ClickHandler>,
    on_settings: Option<ClickHandler>,
    inbox: Option<(usize, ClickHandler)>,
}

impl TopBar {
    pub fn new(palette: Palette, anchors: Rc<TopBarAnchors>) -> Self {
        Self {
            palette,
            tabs: Vec::new(),
            settings_open: false,
            menu_open: false,
            inbox_open: false,
            anchors,
            on_select_tab: None,
            on_profile_menu: None,
            on_tools_menu: None,
            tools_menu_open: false,
            live: Vec::new(),
            on_search: None,
            on_settings: None,
            inbox: None,
        }
    }

    pub fn tabs(mut self, tabs: Vec<TopBarTab>) -> Self {
        self.tabs = tabs;
        self
    }

    pub fn settings_open(mut self, open: bool) -> Self {
        self.settings_open = open;
        self
    }

    pub fn menu_open(mut self, open: bool) -> Self {
        self.menu_open = open;
        self
    }

    pub fn inbox_open(mut self, open: bool) -> Self {
        self.inbox_open = open;
        self
    }

    pub fn on_select_tab(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_select_tab = Some(Rc::new(f));
        self
    }

    /// The Plugins tab's chevron, which opens the menu of tools.
    pub fn on_tools_menu(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_tools_menu = Some(Box::new(f));
        self
    }

    pub fn live(mut self, live: Vec<gpui::AnyElement>) -> Self {
        self.live = live;
        self
    }

    pub fn tools_menu_open(mut self, open: bool) -> Self {
        self.tools_menu_open = open;
        self
    }

    pub fn on_profile_menu(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_profile_menu = Some(Box::new(f));
        self
    }

    pub fn on_search(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_search = Some(Box::new(f));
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

    pub fn on_settings(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_settings = Some(Box::new(f));
        self
    }
}

fn recorder(cell: impl Fn(Bounds<Pixels>) + 'static) -> impl IntoElement {
    canvas(move |bounds, _, _| cell(bounds), |_, _, _, _| {})
        .absolute()
        .size_full()
}

impl RenderOnce for TopBar {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let is_maximized = window.is_maximized();
        let narrow = theme::layout_width(window) < theme::NARROW_WIDTH;
        let line = theme::hairline(window);

        // The name as a word, no mark. A narrow window gives its room to the tabs.
        let brand = (!narrow).then(|| {
            div()
                .flex_shrink_0()
                .mr(theme::brand_margin_right())
                .text_token(theme::BODY_STRONG)
                .text_color(pal.text)
                .child("Inline")
        });

        let mut tabs = div().flex().items_center().h_full().min_w_0();
        for (idx, tab) in self.tabs.into_iter().enumerate() {
            let tab_el_id = ElementId::NamedInteger("top-bar-tab".into(), idx as u64);
            let (h, on_hover) = motion::hover(tab_el_id.clone(), window, cx);
            let u = motion::follow(
                ElementId::NamedInteger("top-bar-underline".into(), idx as u64),
                tab.active,
                theme::T_HOVER_MS,
                window,
                cx,
            );
            let on_tab = self.on_select_tab.clone();
            let id = tab.id.clone();
            let color = if tab.active {
                pal.text
            } else {
                theme::mix(pal.muted, pal.text, h)
            };
            let label = div()
                .min_w_0()
                .max_w(theme::tab_max_width())
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(SharedString::from(tab.label));
            let mut el = div()
                .id(tab_el_id)
                .occlude()
                .relative()
                .h_full()
                .min_w_0()
                .flex()
                .items_center()
                .flex_shrink_0()
                .px(if narrow {
                    theme::s8()
                } else {
                    theme::tab_pad_x()
                })
                .cursor_pointer()
                .text_token(theme::SMALL_MEDIUM)
                .text_color(color)
                .when(id == "saved", |el| super::keyboard_target(el, pal, window))
                .on_hover(on_hover)
                .when_some(on_tab, |el, cb| {
                    el.on_click(move |_, window, cx| cb(&id, window, cx))
                })
                .child(label);
            if tab.menu {
                let profile = tab.id == "profile";
                let anchors = self.anchors.clone();
                el = el.child(recorder(move |b| {
                    if profile {
                        anchors.profile_tab.set(Some(b))
                    } else {
                        anchors.tools_tab.set(Some(b))
                    }
                }));
                let on_menu = if profile {
                    self.on_profile_menu.take()
                } else {
                    self.on_tools_menu.take()
                };
                let chevron_id = if profile {
                    "top-bar-profile-chevron"
                } else {
                    "top-bar-tools-chevron"
                };
                let (tip, keys) = if profile {
                    ("Switch profile", Some("Ctrl+P"))
                } else {
                    ("Open a tool", None)
                };
                let (ch, on_ch_hover) = motion::hover(chevron_id, window, cx);
                let open = if profile {
                    self.menu_open
                } else {
                    self.tools_menu_open
                };
                el = el.pr(theme::s4()).child(
                    div()
                        .id(chevron_id)
                        .ml(theme::s4())
                        .size(theme::tab_chevron_box())
                        .flex_shrink_0()
                        .rounded(theme::r_seg())
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(theme::mix(
                            pal.surface_hi.opacity(0.0),
                            pal.surface_hi,
                            if open { 1.0 } else { ch },
                        ))
                        .on_hover(on_ch_hover)
                        .tooltip(move |_, cx| tooltip_view(tip, keys, pal, cx))
                        .when_some(on_menu, |el, f| {
                            el.on_click(move |ev, window, cx| {
                                cx.stop_propagation();
                                f(ev, window, cx)
                            })
                        })
                        .child(
                            svg()
                                .path(assets::CHEVRON_DOWN)
                                .size(theme::ctl_icon())
                                .text_color(theme::mix(
                                    pal.muted,
                                    pal.text,
                                    ch.max(if open { 1.0 } else { 0.0 }),
                                )),
                        ),
                );
            }
            el = el
                .child(
                    div()
                        .absolute()
                        .left(theme::tab_pad_x())
                        .right(theme::tab_pad_x())
                        .bottom_0()
                        .h(theme::tab_underline())
                        .bg(pal.accent)
                        .opacity(u),
                )
                .when(tab.focused, |el| el.child(focus_ring(pal, theme::r_ctl())));
            tabs = tabs.child(el);
        }

        let search: gpui::AnyElement =
            if theme::layout_width(window) < theme::TOP_BAR_SEARCH_BREAKPOINT {
                let anchors = self.anchors.clone();
                div()
                    .relative()
                    .child(
                        Button::new("top-bar-search", "Search", pal)
                            .kind(ButtonKind::Quiet)
                            .occlude()
                            .tooltip("Search", Some("Ctrl+K"))
                            .on_click_opt(self.on_search),
                    )
                    .child(recorder(move |b| anchors.search.set(Some(b))))
                    .into_any_element()
            } else {
                let (h, on_hover) = motion::hover("top-bar-search-field", window, cx);
                let anchors = self.anchors.clone();
                div()
                    .id("top-bar-search-field")
                    .occlude()
                    .relative()
                    .w(theme::search_field_width())
                    .h(theme::ctl_height())
                    .px(theme::ctl_pad_x())
                    .flex()
                    .items_center()
                    .gap(theme::s8())
                    .rounded(theme::r_ctl())
                    .bg(pal.surface)
                    .border(line)
                    .border_color(theme::mix(pal.edge, pal.line_strong, h))
                    .cursor_text()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .on_hover(on_hover)
                    .when_some(self.on_search, |el, f| {
                        el.on_click(move |ev, window, cx| f(ev, window, cx))
                    })
                    .child(recorder(move |b| anchors.search.set(Some(b))))
                    .child(
                        svg()
                            .path(assets::SEARCH)
                            .size(theme::ctl_icon())
                            .text_color(pal.muted),
                    )
                    .child(div().flex_1().child("Search"))
                    .child("Ctrl K")
                    .into_any_element()
            };

        let inbox_open = self.inbox_open;
        let inbox = self.inbox.map(|(count, click)| {
            let anchors = self.anchors.clone();
            let (h, on_hover) = motion::hover("top-bar-inbox", window, cx);
            let tooltip_text = if count == 0 {
                "Inbox".to_string()
            } else {
                format!("Inbox, {count} waiting")
            };
            let active_t = if inbox_open { 1.0 } else { h };
            div()
                .id("top-bar-inbox")
                .tab_index(0)
                .border(theme::hairline(window))
                .border_color(pal.muted.opacity(0.0))
                .focus(|style| style.border_color(pal.muted))
                .relative()
                .occlude()
                .size(theme::ctl_height())
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .rounded(theme::r_ctl())
                .bg(theme::mix(
                    pal.surface_hi.opacity(0.0),
                    pal.surface_hi,
                    active_t,
                ))
                .tooltip(move |_, cx| {
                    tooltip_view(SharedString::from(tooltip_text.clone()), None, pal, cx)
                })
                .on_hover(on_hover)
                .on_click(move |event, window, cx| click(event, window, cx))
                .child(recorder(move |b| anchors.inbox.set(Some(b))))
                .child(
                    svg()
                        .path(assets::INBOX)
                        .size(theme::ctl_icon())
                        .text_color(theme::mix(pal.muted, pal.text, active_t)),
                )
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
                            .border(theme::badge_ring())
                            .border_color(pal.shell)
                            .bg(pal.danger)
                            .text_color(pal.on_accent)
                            .text_token(theme::SMALL_MEDIUM)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(SharedString::from(count.to_string())),
                    )
                })
                .into_any_element()
        });
        let settings = Button::new("top-bar-settings", "Settings", pal)
            .kind(ButtonKind::Quiet)
            .selected(self.settings_open)
            .occlude()
            .tooltip("Settings", Some("Ctrl+,"))
            .on_click_opt(self.on_settings);

        let caption_buttons = div()
            .flex()
            .items_center()
            .h_full()
            .ml(theme::s12())
            .flex_shrink_0()
            .child(caption_btn(
                "caption-min",
                assets::CAPTION_MIN,
                WindowControlArea::Min,
                pal,
                window,
                cx,
            ))
            .child(caption_btn(
                "caption-max",
                if is_maximized {
                    assets::CAPTION_RESTORE
                } else {
                    assets::CAPTION_MAX
                },
                WindowControlArea::Max,
                pal,
                window,
                cx,
            ))
            .child(caption_btn(
                "caption-close",
                assets::CAPTION_CLOSE,
                WindowControlArea::Close,
                pal,
                window,
                cx,
            ));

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

        div()
            .relative()
            .w_full()
            .h(theme::top_bar_height())
            .flex_shrink_0()
            .flex()
            .items_center()
            .pl(theme::brand_pad_left())
            .bg(pal.shell)
            .child(drag_backdrop)
            .children(brand)
            .child(tabs)
            .children(
                std::mem::take(&mut self.live)
                    .into_iter()
                    .map(|el| div().ml(theme::s12()).occlude().child(el)),
            )
            .child(div().flex_1().h_full())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s8())
                    .child(search)
                    .when_some(inbox, |el, inbox| el.child(inbox))
                    .child(settings),
            )
            .child(caption_buttons)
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
