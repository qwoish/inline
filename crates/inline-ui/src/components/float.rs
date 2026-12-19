//! Floating panels: menus, popovers and toasts hang from an anchor.

use gpui::{
    AnyElement, App, Bounds, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, Window, div,
};

use crate::components::motion;
use crate::theme::{self, Palette};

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

/// Places a menu of `rows` rows where the mouse is, kept inside the window.
pub fn menu_at(
    id: impl Into<ElementId>,
    at: gpui::Point<Pixels>,
    rows: usize,
    content: AnyElement,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    use gpui::AnimationExt;
    let viewport = window.viewport_size();
    let rem = window.rem_size();
    let width = theme::menu_width().to_pixels(rem);
    let height = theme::menu_row_height().to_pixels(rem) * rows as f32
        + theme::menu_pad().to_pixels(rem) * 2.0;
    let edge = theme::to_pixels(window, 8.0);
    div()
        .absolute()
        .left(at.x.min(viewport.width - width - edge).max(edge))
        .top(at.y.min(viewport.height - height - edge).max(edge))
        .child(content)
        .with_animation(id, motion::animation(theme::T_FLOAT_MS, cx), |el, t| {
            el.opacity(t)
        })
        .into_any_element()
}

/// A clear layer over the window that closes a float when you click outside it. It takes the
/// click, so pressing what opened the float closes it rather than opening it again.
pub fn dismiss_layer(
    id: impl Into<ElementId>,
    content: AnyElement,
    on_dismiss: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .absolute()
        .inset_0()
        .occlude()
        .on_click(on_dismiss)
        .child(content)
        .into_any_element()
}
