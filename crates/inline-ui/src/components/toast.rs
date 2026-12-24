//! Toasts: bottom-right, `float`, 44 tall, one sentence and at most one
//! quiet action in `text` 500. Up to three stack; each fades in.

use std::rc::Rc;

use gpui::{
    AnimationExt, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::components::{Link, LinkTone, float::float_panel, icon_button, motion};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone)]
pub struct ToastItem {
    pub id: u64,
    pub message: String,
    pub action_label: Option<String>,
    pub undo_op: Option<String>,
}

type CloseHandler = Rc<dyn Fn(&u64, &mut Window, &mut App) + 'static>;
type PointHandler = Rc<dyn Fn(&bool, &mut Window, &mut App) + 'static>;
type ActionHandler = Rc<dyn Fn(&(u64, String), &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct ToastStack {
    palette: Palette,
    items: Vec<ToastItem>,
    on_action: Option<ActionHandler>,
    on_close: Option<CloseHandler>,
    on_point: Option<PointHandler>,
}

impl ToastStack {
    pub fn new(palette: Palette, items: Vec<ToastItem>) -> Self {
        Self {
            palette,
            items,
            on_action: None,
            on_close: None,
            on_point: None,
        }
    }

    pub fn on_close(mut self, f: impl Fn(&u64, &mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }

    /// The mouse is on one of them, or left.
    pub fn on_point(mut self, f: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_point = Some(Rc::new(f));
        self
    }

    pub fn on_action(
        mut self,
        f: impl Fn(&(u64, String), &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_action = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for ToastStack {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let mut stack = div()
            .absolute()
            .right(theme::s24())
            .bottom(theme::s24())
            .flex()
            .flex_col()
            .items_end()
            .gap(theme::s8());

        let n = self.items.len();
        for item in self.items.into_iter().skip(n.saturating_sub(3)) {
            let toast_id = item.id;
            let on_action = self.on_action.clone();
            let action = item.action_label.clone().zip(item.undo_op.clone());
            let close = self.on_close.clone().map(|cb| {
                icon_button(
                    ElementId::NamedInteger("toast-close".into(), toast_id),
                    crate::assets::CLOSE,
                    pal,
                    window,
                    cx,
                )
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(&toast_id, window, cx);
                })
            });
            let on_point = self.on_point.clone();
            let has_close = close.is_some();
            let card = float_panel(pal, window)
                .id(ElementId::NamedInteger("toast".into(), toast_id))
                .block_mouse_except_scroll()
                .when_some(on_point, |el, cb| {
                    el.on_hover(move |on, window, cx| cb(on, window, cx))
                })
                .h(theme::toast_height())
                .pl(theme::s20())
                .pr(if has_close { theme::s8() } else { theme::s20() })
                .flex()
                .items_center()
                .gap(theme::s20())
                .whitespace_nowrap()
                .text_token(theme::SMALL)
                .text_color(pal.text)
                .child(SharedString::from(item.message))
                .when_some(action, |el, (label, op)| {
                    el.child(
                        Link::new(
                            ElementId::NamedInteger("toast-action".into(), toast_id),
                            label,
                            LinkTone::Strong,
                            pal,
                        )
                        .when_some(on_action, |link, cb| {
                            link.on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                cb(&(toast_id, op.clone()), window, cx);
                            })
                        }),
                    )
                })
                .when_some(close, |el, x| el.child(x))
                .with_animation(
                    ElementId::NamedInteger("toast-anim".into(), toast_id),
                    motion::animation(theme::T_FLOAT_MS, cx),
                    |el, t| el.opacity(t).mt(theme::page_rise(t)),
                );
            stack = stack.child(card);
        }
        stack
    }
}
