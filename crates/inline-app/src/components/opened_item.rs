//! Opened item inline details:
//! animates open/close over 160 ms (respecting Reduce motion), shows details line (`meta`),
//! optional `You said`, optional `why` / body, optional screenshot (up to 360 × 168),
//! inline `Move to…` profile picker, inline `Click again to remove` confirmation, and actions.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    Animation, AnimationExt, App, ClickEvent, HighlightStyle, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, StyledText, Window, div, img, prelude::FluentBuilder,
};

use crate::components::{ActionTone, ClickHandler, text_action, tooltip_view};
use crate::theme::{self, Palette, TextStyled};

/// Which action bar to show in an opened item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewActions {
    /// Standard opened item: Edit, Move to…, Remove.
    Standard,
    /// Reviewing a live agent-added item: Keep (`accent`), Undo (`text-muted`).
    ReviewNew,
    /// Reviewing a proposed item: Keep (`accent`), Discard (`text-muted`).
    ReviewProposed,
}

type MovePickHandler = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct OpenedItem {
    id_prefix: SharedString,
    palette: Palette,
    details_line: SharedString,
    exact_time: Option<SharedString>,
    user_said: Option<String>,
    why: Option<String>,
    screenshot: Option<PathBuf>,
    actions: ReviewActions,
    can_move: bool,
    confirming_remove: bool,
    move_targets: Option<Vec<(String, String)>>,
    closing: bool,
    reduce_motion: bool,
    on_edit: Option<ClickHandler>,
    on_toggle_move: Option<ClickHandler>,
    on_move_to: Option<MovePickHandler>,
    on_remove: Option<ClickHandler>,
    on_keep: Option<ClickHandler>,
    on_undo: Option<ClickHandler>,
    on_discard: Option<ClickHandler>,
    on_open_screenshot: Option<ClickHandler>,
}

impl OpenedItem {
    pub fn new(
        id_prefix: impl Into<SharedString>,
        palette: Palette,
        details_line: impl Into<SharedString>,
    ) -> Self {
        Self {
            id_prefix: id_prefix.into(),
            palette,
            details_line: details_line.into(),
            exact_time: None,
            user_said: None,
            why: None,
            screenshot: None,
            actions: ReviewActions::Standard,
            can_move: true,
            confirming_remove: false,
            move_targets: None,
            closing: false,
            reduce_motion: false,
            on_edit: None,
            on_toggle_move: None,
            on_move_to: None,
            on_remove: None,
            on_keep: None,
            on_undo: None,
            on_discard: None,
            on_open_screenshot: None,
        }
    }

    pub fn exact_time(mut self, time: Option<String>) -> Self {
        self.exact_time = time
            .filter(|s| !s.trim().is_empty())
            .map(SharedString::from);
        self
    }

    pub fn user_said(mut self, said: Option<String>) -> Self {
        self.user_said = said.filter(|s| !s.trim().is_empty());
        self
    }

    pub fn why(mut self, why: Option<String>) -> Self {
        self.why = why.filter(|s| !s.trim().is_empty());
        self
    }

    pub fn screenshot(mut self, path: Option<PathBuf>) -> Self {
        self.screenshot = path;
        self
    }

    pub fn actions(mut self, actions: ReviewActions) -> Self {
        self.actions = actions;
        self
    }

    pub fn can_move(mut self, can: bool) -> Self {
        self.can_move = can;
        self
    }

    pub fn confirming_remove(mut self, confirming: bool) -> Self {
        self.confirming_remove = confirming;
        self
    }

    pub fn move_targets(mut self, targets: Option<Vec<(String, String)>>) -> Self {
        self.move_targets = targets;
        self
    }

    pub fn closing(mut self, closing: bool) -> Self {
        self.closing = closing;
        self
    }

    pub fn reduce_motion(mut self, reduce: bool) -> Self {
        self.reduce_motion = reduce;
        self
    }

    pub fn on_edit(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_edit = Some(Box::new(f));
        self
    }

    pub fn on_toggle_move(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle_move = Some(Box::new(f));
        self
    }

    pub fn on_move_to(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_move_to = Some(Rc::new(f));
        self
    }

    pub fn on_remove(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_remove = Some(Box::new(f));
        self
    }

    pub fn on_keep(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_keep = Some(Box::new(f));
        self
    }

    pub fn on_undo(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_undo = Some(Box::new(f));
        self
    }

    pub fn on_discard(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_discard = Some(Box::new(f));
        self
    }

    pub fn on_open_screenshot(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_screenshot = Some(Box::new(f));
        self
    }
}

impl RenderOnce for OpenedItem {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let id_prefix = self.id_prefix;
        let remove_label = if self.confirming_remove {
            "Click again to remove"
        } else {
            "Remove"
        };

        let actions_row = match self.actions {
            ReviewActions::Standard => div()
                .mt(theme::s3())
                .flex()
                .items_center()
                .flex_wrap()
                .gap(theme::s4())
                .child(text_action(
                    SharedString::from(format!("{id_prefix}-edit")),
                    "Edit",
                    ActionTone::Muted,
                    pal,
                    false,
                    self.on_edit,
                ))
                .when(self.can_move, |el| {
                    el.child(text_action(
                        SharedString::from(format!("{id_prefix}-move")),
                        "Move to…",
                        ActionTone::Muted,
                        pal,
                        false,
                        self.on_toggle_move,
                    ))
                })
                .child(text_action(
                    SharedString::from(format!("{id_prefix}-remove")),
                    remove_label,
                    ActionTone::Danger,
                    pal,
                    false,
                    self.on_remove,
                )),

            ReviewActions::ReviewNew => div()
                .mt(theme::s3())
                .flex()
                .items_center()
                .gap(theme::s4())
                .child(text_action(
                    SharedString::from(format!("{id_prefix}-keep")),
                    "Keep",
                    ActionTone::Accent,
                    pal,
                    false,
                    self.on_keep,
                ))
                .child(text_action(
                    SharedString::from(format!("{id_prefix}-undo")),
                    "Undo",
                    ActionTone::Muted,
                    pal,
                    false,
                    self.on_undo,
                )),

            ReviewActions::ReviewProposed => div()
                .mt(theme::s3())
                .flex()
                .items_center()
                .gap(theme::s4())
                .child(text_action(
                    SharedString::from(format!("{id_prefix}-keep")),
                    "Keep",
                    ActionTone::Accent,
                    pal,
                    false,
                    self.on_keep,
                ))
                .child(text_action(
                    SharedString::from(format!("{id_prefix}-discard")),
                    "Discard",
                    ActionTone::Muted,
                    pal,
                    false,
                    self.on_discard,
                )),
        };

        let move_row = self.move_targets.map(|targets| {
            let mut row = div()
                .mt(theme::s2())
                .flex()
                .items_center()
                .flex_wrap()
                .gap(theme::s3())
                .child(
                    div()
                        .text_token(theme::META)
                        .text_color(pal.text_faint)
                        .child("Move to:"),
                );
            for (i, (name, title)) in targets.into_iter().enumerate() {
                let cb = self.on_move_to.clone();
                row = row.child(text_action(
                    SharedString::from(format!("{id_prefix}-move-target-{i}")),
                    title,
                    ActionTone::Muted,
                    pal,
                    false,
                    cb.map(|f| {
                        Box::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                            f(&name, w, cx);
                        }) as ClickHandler
                    }),
                ));
            }
            row
        });

        let exact_time = self.exact_time;
        let details_el = div()
            .id(SharedString::from(format!("{id_prefix}-meta")))
            .text_token(theme::META)
            .text_color(pal.text_faint)
            .when_some(exact_time, |el, ts| {
                el.tooltip(move |_window, cx| tooltip_view(ts.clone(), None, pal, cx))
            })
            .child(self.details_line);

        let body = div()
            .pt(theme::s1())
            .pb(theme::s4())
            .flex()
            .flex_col()
            .child(details_el)
            .when_some(self.user_said, |el, said| {
                let prefix = "You said ";
                let full = format!("{prefix}“{said}”");
                let faint = HighlightStyle {
                    color: Some(pal.text_faint),
                    ..Default::default()
                };
                el.child(
                    div()
                        .mt(theme::s2())
                        .text_token(theme::READ)
                        .text_color(pal.text)
                        .child(
                            StyledText::new(full).with_highlights(vec![(0..prefix.len(), faint)]),
                        ),
                )
            })
            .when_some(self.why, |el, why| {
                el.child(
                    div()
                        .mt(theme::s1())
                        .text_token(theme::READ)
                        .text_color(pal.text_muted)
                        .child(why),
                )
            })
            .when_some(self.screenshot, |el, shot_path| {
                let on_shot = self.on_open_screenshot;
                el.child(
                    div().mt(theme::s3()).flex().child(
                        div()
                            .id(SharedString::from(format!("{id_prefix}-shot")))
                            .max_w(theme::screenshot_max_width())
                            .max_h(theme::screenshot_max_height())
                            .border(line)
                            .border_color(pal.border_strong)
                            .rounded(theme::r_ctl())
                            .overflow_hidden()
                            .cursor_pointer()
                            .when_some(on_shot, |s, f| {
                                s.on_click(move |ev, window, cx| f(ev, window, cx))
                            })
                            .child(
                                img(shot_path)
                                    .max_w(theme::screenshot_max_width())
                                    .max_h(theme::screenshot_max_height())
                                    .object_fit(ObjectFit::Contain),
                            ),
                    ),
                )
            })
            .child(actions_row)
            .when_some(move_row, |el, row| el.child(row));

        let dur = theme::motion_duration(theme::T_BASE_MS, self.reduce_motion);
        let closing = self.closing;
        let anim_id = SharedString::from(format!(
            "{id_prefix}-{}",
            if closing { "close" } else { "open" }
        ));

        body.with_animation(
            anim_id,
            Animation::new(dur).with_easing(theme::ease_standard),
            move |el, delta| {
                let progress = if closing { 1.0 - delta } else { delta };
                if progress >= 0.999 {
                    el.opacity(1.0)
                } else {
                    el.opacity(progress)
                        .overflow_hidden()
                        .max_h(theme::opened_anim_max_height() * progress)
                }
            },
        )
    }
}
