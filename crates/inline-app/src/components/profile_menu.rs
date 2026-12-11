//! The profile menu: a `float` menu under the profile tab with every
//! profile in tree order, children indented, the current one in `text` 500 with a check.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, svg,
};

use crate::assets;
use crate::components::{StrHandler, motion};
use crate::theme::{self, Palette, TextStyled};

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

/// The look every floating thing shares: `float`, `r-panel`, `line-strong` hairline,
/// `shadow-float`.
pub fn float_panel(pal: Palette, window: &Window) -> gpui::Div {
    div()
        .bg(pal.float)
        .rounded(theme::r_panel())
        .border(theme::hairline(window))
        .border_color(pal.line_strong)
        .shadow(pal.shadow_float(window))
        .overflow_hidden()
}

/// Where a float hangs from its anchor.
#[derive(Debug, Clone, Copy)]
pub enum FloatAlign {
    /// Left edges line up (the profile menu under its tab).
    Left,
    /// Right edges line up (Search under the search field).
    Right,
}

/// Places `content` just under `anchor` (window coordinates), clamped into the window, and
/// fades it in while it drops 4 px (`t-float`). Without an anchor it hangs from the top
/// right, under the top bar.
pub fn float_at(
    id: impl Into<ElementId>,
    anchor: Option<Bounds<Pixels>>,
    align: FloatAlign,
    content: AnyElement,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    use gpui::AnimationExt;
    let viewport = window.viewport_size();
    let gap = theme::to_pixels(window, theme::FLOAT_GAP_PX);
    let edge = theme::to_pixels(window, 16.0);
    let top = anchor
        .map(|b| b.bottom() + gap)
        .unwrap_or_else(|| theme::to_pixels(window, 48.0) + gap);
    let el = div().absolute().top(top);
    let el = match (align, anchor) {
        (FloatAlign::Left, Some(b)) => el.left(b.left().max(edge)),
        (FloatAlign::Right, Some(b)) => el.right((viewport.width - b.right()).max(edge)),
        (_, None) => el.right(edge),
    };
    el.child(content)
        .with_animation(id, motion::animation(theme::T_FLOAT_MS, cx), |el, t| {
            el.opacity(t).mt(theme::float_drop(t))
        })
        .into_any_element()
}

/// A clear layer over the window that closes a float when you click outside it.
pub fn dismiss_layer(
    id: impl Into<ElementId>,
    content: AnyElement,
    on_dismiss: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .absolute()
        .inset_0()
        .on_click(on_dismiss)
        .child(content)
        .into_any_element()
}
