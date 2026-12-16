//! The profile menu: a `float` menu under the profile tab with every
//! profile in tree order, children indented, the current one in `text` 500 with a check.

use std::rc::Rc;

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, svg,
};

use crate::assets;
use crate::components::{StrHandler, motion};
use crate::theme::{self, Palette, TextStyled};
pub use inline_ui::components::float::{FloatAlign, dismiss_layer, float_at, float_panel};

#[derive(Debug, Clone)]
pub struct SwitcherEntry {
    pub name: String,
    pub title: String,
    pub depth: usize,
    pub is_current: bool,
}

#[derive(IntoElement)]
pub struct ProfileMenu {
    palette: Palette,
    entries: Vec<SwitcherEntry>,
    highlighted: Option<usize>,
    on_select: Option<StrHandler>,
}

impl ProfileMenu {
    pub fn new(palette: Palette, entries: Vec<SwitcherEntry>, highlighted: Option<usize>) -> Self {
        Self {
            palette,
            entries,
            highlighted,
            on_select: None,
        }
    }

    pub fn on_select(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for ProfileMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let mut list = float_panel(pal, window)
            .id("profile-menu")
            .w(theme::menu_width())
            .p(theme::menu_pad())
            .flex()
            .flex_col();
        for (i, e) in self.entries.into_iter().enumerate() {
            let row_id = ElementId::NamedInteger("profile-menu-row".into(), i as u64);
            let (h, on_hover) = motion::hover(row_id.clone(), window, cx);
            let h = if self.highlighted == Some(i) { 1.0 } else { h };
            let cb = self.on_select.clone();
            let name = e.name.clone();
            list = list.child(
                div()
                    .id(row_id)
                    .h(theme::menu_row_height())
                    .flex_shrink_0()
                    .px(theme::s12())
                    .pl(theme::s12() + theme::menu_child_indent() * e.depth as f32)
                    .rounded(theme::r_ctl())
                    .flex()
                    .items_center()
                    .gap(theme::s8())
                    .cursor_pointer()
                    .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
                    .text_token(if e.is_current {
                        theme::SMALL_MEDIUM
                    } else {
                        theme::SMALL
                    })
                    .text_color(if e.is_current {
                        pal.text
                    } else {
                        theme::mix(pal.muted, pal.text, h)
                    })
                    .on_hover(on_hover)
                    .when_some(cb, |el, cb| {
                        el.on_click(move |_, window, cx| cb(&name, window, cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(SharedString::from(e.title)),
                    )
                    .when(e.is_current, |el| {
                        el.child(
                            svg()
                                .path(assets::CHECK)
                                .size(theme::ctl_icon())
                                .flex_shrink_0()
                                .text_color(pal.text),
                        )
                    }),
            );
        }
        list
    }
}
