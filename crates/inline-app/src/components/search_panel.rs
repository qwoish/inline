//! Search: a `float` panel dropping from under the search field,
//! right-aligned with it. A 15 px input, a hint line, then two-line rows: the text, and where
//! it lives.

use std::rc::Rc;

use gpui::{
    App, Bounds, ClickEvent, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    Pixels, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};
use gpui_component::input::{Input, InputState};

use crate::components::profile_menu::{FloatAlign, float_at, float_panel};
use crate::components::{ClickHandler, motion};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone)]
pub struct SearchRow {
    pub profile: String,
    pub profile_title: String,
    pub section: String,
    pub item_id: Option<String>,
    pub text: String,
}

type PickHandler = Rc<dyn Fn(&usize, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct SearchPanel {
    palette: Palette,
    input: Entity<InputState>,
    anchor: Option<Bounds<Pixels>>,
    query_empty: bool,
    rows: Vec<SearchRow>,
    selected: usize,
    on_pick: Option<PickHandler>,
    on_dismiss: Option<ClickHandler>,
}

impl SearchPanel {
    pub fn new(
        palette: Palette,
        input: Entity<InputState>,
        anchor: Option<Bounds<Pixels>>,
        query_empty: bool,
        rows: Vec<SearchRow>,
        selected: usize,
    ) -> Self {
        Self {
            palette,
            input,
            anchor,
            query_empty,
            rows,
            selected,
            on_pick: None,
            on_dismiss: None,
        }
    }

    pub fn on_pick(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }

    pub fn on_dismiss(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Box::new(f));
        self
    }
}

impl RenderOnce for SearchPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let max_w = window.viewport_size().width - theme::to_pixels(window, 32.0);

        let input_block = div()
            .w_full()
            .px(theme::s16())
            .pt(theme::s12())
            .pb(theme::s8())
            .flex()
            .flex_col()
            .gap(theme::s4())
            .child(
                div()
                    .w_full()
                    .text_token(theme::BODY)
                    .text_color(pal.text)
                    .child(
                        Input::new(&self.input)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false)
                            .p_0(),
                    ),
            )
            .child(
                div()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child("in:ui   is:dislike   by:codex"),
            );

        let mut list = div()
            .id("search-results-list")
            .w_full()
            .max_h(theme::search_max_list_height())
            .overflow_y_scroll()
            .p(theme::menu_pad())
            .flex()
            .flex_col();

        if self.rows.is_empty() {
            let msg = if self.query_empty {
                "Type to search every profile."
            } else {
                "Nothing matches. Try fewer words, or drop a filter."
            };
            list = list.child(
                div()
                    .px(theme::s12())
                    .py(theme::search_row_pad_y())
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(msg),
            );
        } else {
            for (idx, row) in self.rows.into_iter().enumerate() {
                let row_id = ElementId::NamedInteger("search-row".into(), idx as u64);
                let (h, on_hover) = motion::hover(row_id.clone(), window, cx);
                let h = if idx == self.selected { 1.0 } else { h };
                let on_pick = self.on_pick.clone();
                let where_label = if row.section == "Profile" {
                    row.profile_title.clone()
                } else {
                    format!("{} · {}", row.profile_title, row.section)
                };
                list = list.child(
                    div()
                        .id(row_id)
                        .w_full()
                        .flex_shrink_0()
                        .px(theme::s12())
                        .py(theme::search_row_pad_y())
                        .rounded(theme::r_ctl())
                        .flex()
                        .flex_col()
                        .cursor_pointer()
                        .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
                        .on_hover(on_hover)
                        .when_some(on_pick, |el, cb| {
                            el.on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                cb(&idx, window, cx);
                            })
                        })
                        .child(
                            div()
                                .w_full()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_token(theme::BODY)
                                .text_color(pal.text)
                                .child(SharedString::from(row.text)),
                        )
                        .child(
                            div()
                                .text_token(theme::SMALL)
                                .text_color(pal.muted)
                                .child(SharedString::from(where_label)),
                        ),
                );
            }
        }

        let panel = float_panel(pal, window)
            .id("search-panel")
            .w(theme::search_width())
            .max_w(max_w)
            .flex()
            .flex_col()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(input_block)
            .child(div().w_full().h(line).bg(pal.line))
            .child(list);

        let placed = float_at(
            "search-panel-float",
            self.anchor,
            FloatAlign::Right,
            panel.into_any_element(),
            window,
            cx,
        );

        div()
            .id("search-backdrop")
            .absolute()
            .inset_0()
            .when_some(self.on_dismiss, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .child(placed)
    }
}
