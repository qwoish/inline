//! Slim 44 px top bar with profile switcher, Search, Agent view, and Windows caption buttons
//!.

use gpui::{
    App, ClickEvent, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, WindowControlArea, div, prelude::FluentBuilder,
    svg,
};

use crate::assets;
use crate::components::tooltip_view;
use crate::theme::{self, Palette, TextStyled};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct TopBar {
    palette: Palette,
    crumb_parents: SharedString,
    crumb_current: SharedString,
    agent_view_on: bool,
    show_search: bool,
    show_agent_view: bool,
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
            on_back: None,
            on_toggle_menu: None,
            on_open_search: None,
            on_toggle_agent: None,
        }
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
