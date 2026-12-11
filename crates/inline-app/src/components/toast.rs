//! Toast stack component:
//! bottom-right, 24 px from edges, `raised`, 44 px tall, one sentence + at most one action,
//! auto-dismissed after 4 s, up to 3 stacked.

use std::rc::Rc;

use gpui::{
    Animation, AnimationExt, App, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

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
    reduce_motion: bool,
    on_action: Option<ActionHandler>,
}

impl ToastStack {
    pub fn new(palette: Palette, items: Vec<ToastItem>, reduce_motion: bool) -> Self {
        Self {
            palette,
            items,
            reduce_motion,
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
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let dur = theme::motion_duration(theme::T_BASE_MS, self.reduce_motion);
        let ctl = theme::CTL_MD;

        let mut stack = div()
            .absolute()
            .right(theme::s5())
            .bottom(theme::s5())
            .flex()
            .flex_col()
            .items_end()
            .gap(theme::s2());

        for item in self.items.into_iter().take(3) {
            let toast_id = item.id;
            let on_action = self.on_action.clone();
            let undo_op = item.undo_op.clone();
            let action_label = item.action_label.clone();

            let card = div()
                .id(("toast-card", toast_id))
                .h(theme::toast_height())
                .pl(theme::s4())
                .pr(if action_label.is_some() {
                    theme::s2()
                } else {
                    theme::s4()
                })
                .bg(pal.raised)
                .border(line)
                .border_color(pal.border_strong)
                .rounded(theme::r_float())
                .shadow(pal.shadow_float(window))
                .flex()
                .items_center()
                .gap(theme::s4())
                .whitespace_nowrap()
                .child(
                    div()
                        .text_token(theme::UI)
                        .text_color(pal.text)
                        .child(SharedString::from(item.message)),
                )
                .when_some(action_label, |el, label| {
                    el.child(
                        div()
                            .id(("toast-action", toast_id))
                            .h(ctl.height())
                            .px(ctl.pad_x())
                            .rounded(ctl.radius())
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_token(theme::UI_MEDIUM)
                            .text_color(pal.accent)
                            .hover(move |s| s.bg(pal.hover))
                            .when_some(on_action.zip(undo_op), |btn, (cb, op)| {
                                btn.on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    cb(&(toast_id, op.clone()), window, cx);
                                })
                            })
                            .child(SharedString::from(label)),
                    )
                })
                .with_animation(
                    ("toast-anim", toast_id),
                    Animation::new(dur).with_easing(theme::ease_standard),
                    |el, delta| el.opacity(delta).mt(theme::float_anim_offset_y(delta)),
                );

            stack = stack.child(card);
        }

        stack
    }
}
