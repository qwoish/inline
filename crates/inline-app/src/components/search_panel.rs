//! Search panel (`Ctrl+K`, the design):
//! `raised` 560 px floating panel at 20% from the top of the window, `lg` input (36 px, `read`),
//! rows 32 px (`ui` text on left, `Profile · Section` in `text-faint` on right).

use std::rc::Rc;

use gpui::{
    Animation, AnimationExt, App, ClickEvent, Entity, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};
use gpui_component::input::{Input, InputState};

use crate::components::{ClickHandler, focus_ring_overlay};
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
    query_empty: bool,
    rows: Vec<SearchRow>,
    selected: usize,
    keyboard_focus: bool,
    reduce_motion: bool,
    on_pick: Option<PickHandler>,
    on_dismiss: Option<ClickHandler>,
}

impl SearchPanel {
    pub fn new(
        palette: Palette,
        input: Entity<InputState>,
        query_empty: bool,
        rows: Vec<SearchRow>,
        selected: usize,
        keyboard_focus: bool,
        reduce_motion: bool,
    ) -> Self {
        Self {
            palette,
            input,
            query_empty,
            rows,
            selected,
            keyboard_focus,
            reduce_motion,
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
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let dur = theme::motion_duration(theme::T_BASE_MS, self.reduce_motion);
        let ctl_lg = theme::CTL_LG;

        let input_row = div()
            .w_full()
            .h(ctl_lg.height())
            .px(ctl_lg.pad_x())
            .flex()
            .items_center()
            .text_token(ctl_lg.text)
            .text_color(pal.text)
            .child(
                div().w_full().child(
                    Input::new(&self.input)
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .p_0(),
                ),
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
                "Type to search, or filter with in:ui, is:dislike, by:claude-code."
            } else {
                "No matches."
            };
            list = list.child(
                div()
                    .h(theme::search_row_height())
                    .flex_shrink_0()
                    .px(theme::s3())
                    .flex()
                    .items_center()
                    .text_token(theme::UI)
                    .text_color(pal.text_faint)
                    .child(msg),
            );
        } else {
            for (idx, row) in self.rows.into_iter().enumerate() {
                let is_sel = idx == self.selected;
                let on_pick = self.on_pick.clone();
                let where_label = if row.section == "Profile" {
                    "Profile".to_string()
                } else {
                    format!("{} · {}", row.profile_title, row.section)
                };

                list = list.child(
                    div()
                        .id(("search-row", idx))
                        .relative()
                        .w_full()
                        .h(theme::search_row_height())
                        .flex_shrink_0()
                        .px(theme::s3())
                        .rounded(theme::r_ctl())
                        .flex()
                        .items_center()
                        .gap(theme::s3())
                        .cursor_pointer()
                        .when(is_sel, |el| el.bg(pal.hover))
                        .hover(move |s| s.bg(pal.hover))
                        .when(is_sel && self.keyboard_focus, |el| {
                            el.child(focus_ring_overlay(pal))
                        })
                        .when_some(on_pick, |el, cb| {
                            el.on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                cb(&idx, window, cx);
                            })
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_token(theme::UI)
                                .text_color(pal.text)
                                .child(SharedString::from(row.text)),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_token(theme::UI)
                                .text_color(pal.text_faint)
                                .child(SharedString::from(where_label)),
                        ),
                );
            }
        }

        let panel = div()
            .id("search-panel")
            .w_full()
            .max_w(theme::search_width())
            .bg(pal.raised)
            .border(line)
            .border_color(pal.border_strong)
            .rounded(theme::r_float())
            .overflow_hidden()
            .shadow(pal.shadow_float(window))
            .flex()
            .flex_col()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(input_row)
            .child(div().w_full().h(line).bg(pal.border))
            .child(list)
            .with_animation(
                "search-panel-anim",
                Animation::new(dur).with_easing(theme::ease_standard),
                |el, delta| el.opacity(delta).mt(theme::float_anim_offset_y(delta)),
            );

        // Full-window backdrop positioning the panel at ~20% from the top of the window.
        let top_gap = window.viewport_size().height * 0.20;
        div()
            .id("search-backdrop")
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .px(theme::s4())
            .pt(top_gap)
            .when_some(self.on_dismiss, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .child(panel)
    }
}
