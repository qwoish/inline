//! Slim 44 px top bar with profile switcher, Search, Agent view, and Windows caption buttons
//!.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, WindowControlArea, div, prelude::FluentBuilder,
    svg,
};

use crate::assets;
use crate::components::tooltip_view;
use crate::theme::{self, Palette, TextStyled};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
type TabClickHandler = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

#[derive(Debug, Clone)]
pub struct TopBarTab {
    pub id: String,
    pub label: String,
    pub active: bool,
    pub attention_dot: bool,
}

#[derive(IntoElement)]
pub struct TopBar {
    palette: Palette,
    crumb_parents: SharedString,
    crumb_current: SharedString,
    agent_view_on: bool,
    show_search: bool,
    show_agent_view: bool,
    tabs: Vec<TopBarTab>,
    on_select_tab: Option<TabClickHandler>,
    on_back: Option<ClickHandler>,
    on_toggle_menu: Option<ClickHandler>,
    on_open_search: Option<ClickHandler>,
    on_toggle_agent: Option<ClickHandler>,
}

impl TopBar {
    pub fn new(
        palette: Palette,
        crumb_parents: impl Into<SharedString>,
        crumb_current: impl Into<SharedString>,
        agent_view_on: bool,
    ) -> Self {
        Self {
            palette,
            crumb_parents: crumb_parents.into(),
            crumb_current: crumb_current.into(),
            agent_view_on,
            show_search: true,
            show_agent_view: true,
            tabs: Vec::new(),
            on_select_tab: None,
            on_back: None,
            on_toggle_menu: None,
            on_open_search: None,
            on_toggle_agent: None,
        }
    }

    pub fn tabs(mut self, tabs: Vec<TopBarTab>) -> Self {
        self.tabs = tabs;
        self
    }

    pub fn on_select_tab(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_select_tab = Some(Rc::new(f));
        self
    }

    pub fn show_search(mut self, show: bool) -> Self {
        self.show_search = show;
        self
    }

    pub fn show_agent_view(mut self, show: bool) -> Self {
        self.show_agent_view = show;
        self
    }

    pub fn on_back(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_back = Some(Box::new(f));
        self
    }

    pub fn on_toggle_menu(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle_menu = Some(Box::new(f));
        self
    }

    pub fn on_open_search(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_search = Some(Box::new(f));
        self
    }

    pub fn on_toggle_agent(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle_agent = Some(Box::new(f));
        self
    }
}

impl RenderOnce for TopBar {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let ctl = theme::CTL_MD;
        let is_maximized = window.is_maximized();

        let back_btn = self.on_back.map(|on_back| {
            div()
                .id("top-bar-back")
                .occlude()
                .w(ctl.height())
                .h(ctl.height())
                .rounded(ctl.radius())
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(pal.hover))
                .tooltip(move |_window, cx| tooltip_view("Back", Some("Esc"), pal, cx))
                .on_click(move |ev, window, cx| on_back(ev, window, cx))
                .child(
                    svg()
                        .path(assets::ARROW_LEFT)
                        .size(ctl.icon())
                        .text_color(pal.text_muted),
                )
        });

        let switcher = div()
            .id("top-bar-switcher")
            .occlude()
            .relative()
            .flex()
            .items_center()
            .gap(ctl.gap())
            .h(ctl.height())
            .px(ctl.pad_x())
            .rounded(ctl.radius())
            .cursor_pointer()
            .whitespace_nowrap()
            .hover(move |s| s.bg(pal.hover))
            .tooltip(move |_window, cx| tooltip_view("Switch profile", Some("Ctrl+P"), pal, cx))
            .when_some(self.on_toggle_menu, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .when(!self.crumb_parents.is_empty(), |el| {
                        el.child(
                            div()
                                .text_token(ctl.text)
                                .text_color(pal.text_muted)
                                .child(self.crumb_parents),
                        )
                    })
                    .child(
                        div()
                            .text_token(theme::UI_MEDIUM)
                            .text_color(pal.text)
                            .child(self.crumb_current),
                    ),
            )
            .child(
                svg()
                    .path(assets::CHEVRON_DOWN)
                    .size(ctl.icon())
                    .text_color(pal.text_faint)
                    .flex_shrink_0(),
            );

        let search_btn = div()
            .id("top-bar-search")
            .occlude()
            .flex()
            .items_center()
            .gap(theme::s1())
            .h(ctl.height())
            .px(ctl.pad_x())
            .rounded(ctl.radius())
            .cursor_pointer()
            .whitespace_nowrap()
            .hover(move |s| s.bg(pal.hover))
            .tooltip(move |_window, cx| tooltip_view("Search vault", Some("Ctrl+K"), pal, cx))
            .when_some(self.on_open_search, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .child(
                div()
                    .text_token(ctl.text)
                    .text_color(pal.text_muted)
                    .child("Search"),
            )
            .child(
                div()
                    .text_token(ctl.text)
                    .text_color(pal.text_faint)
                    .child("Ctrl K"),
            );

        let agent_btn = div()
            .id("top-bar-agent-view")
            .occlude()
            .relative()
            .flex()
            .items_center()
            .h(ctl.height())
            .px(ctl.pad_x())
            .when(!self.agent_view_on, |el| el.rounded(ctl.radius()))
            .cursor_pointer()
            .whitespace_nowrap()
            .text_token(ctl.text)
            .text_color(if self.agent_view_on {
                pal.text
            } else {
                pal.text_muted
            })
            .hover(move |s| s.bg(pal.hover))
            .tooltip(move |_window, cx| {
                tooltip_view("What agents receive", Some("Ctrl+B"), pal, cx)
            })
            .when_some(self.on_toggle_agent, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .child("Agent view")
            .when(self.agent_view_on, |el| {
                el.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(theme::agent_underline_height())
                        .bg(pal.accent),
                )
            });

        let caption_buttons = div()
            .flex()
            .items_center()
            .h_full()
            .ml(theme::s2())
            .flex_shrink_0()
            .child(caption_btn(
                "caption-min",
                assets::CAPTION_MIN,
                WindowControlArea::Min,
                pal,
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
            ))
            .child(caption_btn(
                "caption-close",
                assets::CAPTION_CLOSE,
                WindowControlArea::Close,
                pal,
            ));

        // Drag surface covers every empty pixel of the top bar, leaving the top 4 px
        // free when windowed so Windows' native HTTOP resize border keeps working.
        let drag_backdrop = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .when(is_maximized, |el| el.top_0())
            .when(!is_maximized, |el| el.top(theme::s1()))
            .window_control_area(WindowControlArea::Drag);

        let line = theme::hairline(window);
        let tab_strip = if self.tabs.is_empty() {
            None
        } else {
            let mut strip = div().flex().items_center().gap(theme::s1()).child(
                div()
                    .w(line)
                    .h(theme::home_tab_divider_height())
                    .mx(theme::s1())
                    .bg(pal.border),
            );
            for (idx, tab) in self.tabs.into_iter().enumerate() {
                let on_tab = self.on_select_tab.clone();
                let tab_id = tab.id;
                let active = tab.active;
                let tab_btn = div()
                    .id(("top-bar-tab", idx))
                    .occlude()
                    .relative()
                    .flex()
                    .items_center()
                    .gap(theme::s2())
                    .h(ctl.height())
                    .px(ctl.pad_x())
                    .when(!active, |el| el.rounded(ctl.radius()))
                    .cursor_pointer()
                    .whitespace_nowrap()
                    .text_token(if active { theme::UI_MEDIUM } else { ctl.text })
                    .text_color(if active { pal.text } else { pal.text_muted })
                    .hover(move |s| s.bg(pal.hover))
                    .when_some(on_tab, |el, cb| {
                        el.on_click(move |_, window, cx| cb(&tab_id, window, cx))
                    })
                    .child(SharedString::from(tab.label))
                    .when(tab.attention_dot, |el| {
                        el.child(
                            div()
                                .w(theme::dot_size())
                                .h(theme::dot_size())
                                .rounded(theme::r_dot())
                                .bg(pal.accent)
                                .flex_shrink_0(),
                        )
                    })
                    .when(active, |el| {
                        el.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .right_0()
                                .h(theme::agent_underline_height())
                                .bg(pal.accent),
                        )
                    });
                strip = strip.child(tab_btn);
            }
            Some(strip)
        };

        div()
            .relative()
            .w_full()
            .h(theme::top_bar_height())
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(theme::s1())
            .pl(theme::s3())
            .bg(pal.bg)
            .child(drag_backdrop)
            .when_some(back_btn, |el, btn| el.child(btn))
            .child(switcher)
            .when_some(tab_strip, |el, strip| el.child(strip))
            // Spacer pushing right-hand controls to the edge.
            .child(div().flex_1().h_full())
            .when(self.show_search, |el| el.child(search_btn))
            .when(self.show_agent_view, |el| el.child(agent_btn))
            .child(caption_buttons)
    }
}

fn caption_btn(
    id: &'static str,
    icon_path: &'static str,
    area: WindowControlArea,
    pal: Palette,
) -> impl IntoElement {
    div()
        .id(id)
        .occlude()
        .w(theme::caption_btn_width())
        .h(theme::caption_btn_height())
        .flex()
        .items_center()
        .justify_center()
        .window_control_area(area)
        .cursor_pointer()
        .hover(move |s| s.bg(pal.hover))
        .child(
            svg()
                .path(icon_path)
                .size(theme::caption_icon_size())
                .text_color(pal.text_muted),
        )
}
