//! Go to anything: one box in the middle of the window that opens any note,
//! saved thing, profile, project, rule or tool. `!n desk` looks in notes only.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, ElementId, Entity, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, svg,
};
use gpui_component::input::InputState;

use crate::components::float_panel;
use crate::components::title_bar::kind_icon;
use crate::components::{ClickHandler, motion};
use crate::tabs::Kind;
use crate::theme::{self, Palette, TextStyled};

/// `!p` and the rest, and what each one looks in.
pub const SHORTCUTS: [(&str, &str); 5] = [
    ("!b", "Boards"),
    ("!p", "Profiles and projects"),
    ("!n", "Notes"),
    ("!s", "Saved"),
    ("!t", "Plugins"),
];

#[derive(Debug, Clone)]
pub struct GoPanelRow {
    pub kind: Kind,
    pub title: String,
    /// Where it lives, such as "Rule in UI". Empty for none.
    pub place: String,
}

type PickHandler = Rc<dyn Fn(&usize, &ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct GoPanel {
    palette: Palette,
    input: Entity<InputState>,
    rows: Vec<GoPanelRow>,
    selected: usize,
    scroll: ScrollHandle,
    empty: SharedString,
    on_pick: Option<PickHandler>,
    on_dismiss: Option<ClickHandler>,
}

impl GoPanel {
    pub fn new(
        palette: Palette,
        input: Entity<InputState>,
        rows: Vec<GoPanelRow>,
        selected: usize,
        scroll: ScrollHandle,
    ) -> Self {
        Self {
            palette,
            input,
            rows,
            selected,
            scroll,
            empty: SharedString::default(),
            on_pick: None,
            on_dismiss: None,
        }
    }

    /// Said when nothing matches.
    pub fn empty(mut self, sentence: impl Into<SharedString>) -> Self {
        self.empty = sentence.into();
        self
    }

    pub fn on_pick(
        mut self,
        f: impl Fn(&usize, &ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }

    pub fn on_dismiss(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Box::new(f));
        self
    }
}

impl RenderOnce for GoPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);

        let mut list = div()
            .id("go-results")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p(theme::s8())
            .flex()
            .flex_col();
        if self.rows.is_empty() {
            list = list.child(
                div()
                    .px(theme::s12())
                    .py(theme::s8())
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(self.empty),
            );
        }
        for (i, row) in self.rows.into_iter().enumerate() {
            let id = ElementId::NamedInteger("go-row".into(), i as u64);
            let (h, on_hover) = motion::hover(id.clone(), window, cx);
            let on = i == self.selected;
            let pick = self.on_pick.clone();
            list = list.child(
                div()
                    .id(id)
                    .w_full()
                    .flex_shrink_0()
                    .h(theme::go_row_height())
                    .px(theme::s12())
                    .flex()
                    .items_center()
                    .gap(theme::s12())
                    .rounded(theme::r_ctl())
                    .bg(if on {
                        pal.control
                    } else {
                        theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h)
                    })
                    .cursor_pointer()
                    .on_hover(on_hover)
                    .when_some(pick, |el, f| {
                        el.on_click(move |ev, window, cx| {
                            cx.stop_propagation();
                            f(&i, ev, window, cx)
                        })
                    })
                    .child(
                        svg()
                            .path(kind_icon(row.kind))
                            .size(theme::icon_size())
                            .flex_shrink_0()
                            .text_color(pal.muted),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_token(theme::BODY)
                            .text_color(pal.text)
                            .child(SharedString::from(row.title)),
                    )
                    .when(!row.place.is_empty(), |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .text_token(theme::SMALL)
                                .text_color(pal.muted)
                                .child(SharedString::from(row.place)),
                        )
                    }),
            );
        }

        let footer = div()
            .flex_shrink_0()
            .w_full()
            .px(theme::s20())
            .py(theme::row_pad_y())
            .flex()
            .flex_wrap()
            .gap_x(theme::s16())
            .border_t(line)
            .border_color(pal.line)
            .text_token(theme::SMALL)
            .text_color(pal.muted)
            .children(SHORTCUTS.iter().map(|(keys, what)| {
                div()
                    .flex()
                    .gap(theme::s8())
                    .child(
                        div()
                            .text_token(theme::SMALL_MEDIUM)
                            .text_color(pal.text)
                            .child(*keys),
                    )
                    .child(*what)
            }));

        let size = window.viewport_size();
        let panel = float_panel(pal, window)
            .id("go-panel")
            .w(theme::search_width())
            .max_w(size.width - theme::to_pixels(window, 32.0))
            .max_h(size.height * 0.74)
            .flex()
            .flex_col()
            .occlude()
            .child(
                div()
                    .flex_shrink_0()
                    .w_full()
                    .h(theme::go_input_height())
                    .px(theme::s20())
                    .flex()
                    .items_center()
                    .border_b(line)
                    .border_color(pal.line)
                    .text_token(theme::LEAD)
                    .text_color(pal.text)
                    .child(
                        div()
                            .flex_1()
                            .child(crate::components::plain_input(&self.input, theme::LEAD)),
                    ),
            )
            .child(list)
            .child(footer);

        div()
            .id("go-shade")
            .absolute()
            .inset_0()
            .occlude()
            .bg(pal.shade())
            .flex()
            .flex_col()
            .items_center()
            .pt(size.height * 0.13)
            .when_some(self.on_dismiss, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .child(panel.on_click(|_, _, cx| cx.stop_propagation()))
    }
}

/// One name to type, in Go to anything's place: renaming a board, as in the mock's Name box.
/// Enter keeps it and Esc leaves it, both handled by the window.
pub fn name_panel(
    palette: Palette,
    input: &Entity<InputState>,
    on_dismiss: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    window: &mut Window,
) -> gpui::AnyElement {
    let pal = palette;
    let size = window.viewport_size();
    let panel = float_panel(pal, window)
        .id("name-panel")
        .w(theme::search_width())
        .max_w(size.width - theme::to_pixels(window, 32.0))
        .occlude()
        .child(
            div()
                .w_full()
                .h(theme::go_input_height())
                .px(theme::s20())
                .flex()
                .items_center()
                .text_token(theme::LEAD)
                .text_color(pal.text)
                .child(
                    div()
                        .flex_1()
                        .child(crate::components::plain_input(input, theme::LEAD)),
                ),
        );
    div()
        .id("name-shade")
        .absolute()
        .inset_0()
        .occlude()
        .bg(pal.shade())
        .flex()
        .flex_col()
        .items_center()
        .pt(size.height * 0.13)
        .on_click(move |ev, window, cx| on_dismiss(ev, window, cx))
        .child(panel.on_click(|_, _, cx| cx.stop_propagation()))
        .into_any_element()
}
