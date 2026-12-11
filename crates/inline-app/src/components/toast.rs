//! Toasts: bottom-right, `float`, 44 tall, one sentence and at most one
//! quiet action in `text` 500. Up to three stack; each fades in.

use std::rc::Rc;

use gpui::{
    AnimationExt, App, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, prelude::FluentBuilder,
};

use crate::components::{Link, LinkTone, motion, profile_menu::float_panel};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone)]
pub struct ToastItem {
    pub id: u64,
    pub message: String,
    pub action_label: Option<String>,
    pub undo_op: Option<String>,
}

type ActionHandler = Rc<dyn Fn(&(u64, String), &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct ToastStack {
    palette: Palette,
    items: Vec<ToastItem>,
    on_action: Option<ActionHandler>,
}

impl ToastStack {
    pub fn new(palette: Palette, items: Vec<ToastItem>) -> Self {
        Self {
            palette,
            items,
            on_action: None,
        }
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
            let card = float_panel(pal, window)
                .h(theme::toast_height())
                .px(theme::s20())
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
