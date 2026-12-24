//! What an opened rule shows: your words large, who added it in a sentence,
//! the why, the screenshot, and its actions. Review swaps the actions for Keep and Undo.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    App, ClickEvent, InteractiveElement, IntoElement, ObjectFit, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, Window, div,
    prelude::FluentBuilder,
};

use crate::components::{
    Button, ButtonKind, ClickHandler, Link, LinkTone, StrHandler, motion, tooltip_view,
};
use crate::theme::{self, Palette, TextStyled};

/// Which actions an opened rule offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewActions {
    /// Edit, Move to…, Remove.
    Standard,
    /// An agent added it: Keep (main), Undo.
    ReviewNew,
    /// An agent suggested it: Accept (main), Decline.
    ReviewProposed,
}

#[derive(IntoElement)]
pub struct OpenedRule {
    id: SharedString,
    palette: Palette,
    who: SharedString,
    exact_time: Option<SharedString>,
    said: Option<String>,
    why: Option<String>,
    screenshot: Option<PathBuf>,
    actions: ReviewActions,
    can_edit: bool,
    can_move: bool,
    confirming_remove: bool,
    move_targets: Option<Vec<(String, String)>>,
    on_edit: Option<ClickHandler>,
    on_toggle_move: Option<ClickHandler>,
    on_move_to: Option<StrHandler>,
    on_remove: Option<ClickHandler>,
    on_keep: Option<ClickHandler>,
    on_undo: Option<ClickHandler>,
    on_discard: Option<ClickHandler>,
    on_open_screenshot: Option<ClickHandler>,
    /// Notes about the rule: id and title.
    notes: Vec<(String, String)>,
    on_open_note: Option<StrHandler>,
}

macro_rules! handler {
    ($name:ident) => {
        pub fn $name(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
            self.$name = Some(Box::new(f));
            self
        }
    };
}

impl OpenedRule {
    pub fn new(
        id: impl Into<SharedString>,
        palette: Palette,
        who: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            palette,
            who: who.into(),
            exact_time: None,
            said: None,
            why: None,
            screenshot: None,
            actions: ReviewActions::Standard,
            can_edit: true,
            can_move: true,
            confirming_remove: false,
            move_targets: None,
            notes: Vec::new(),
            on_open_note: None,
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

    /// Notes about the rule, as id and title.
    pub fn notes(mut self, notes: Vec<(String, String)>) -> Self {
        self.notes = notes;
        self
    }

    pub fn on_open_note(mut self, f: StrHandler) -> Self {
        self.on_open_note = Some(f);
        self
    }

    pub fn exact_time(mut self, t: Option<String>) -> Self {
        self.exact_time = t.filter(|s| !s.trim().is_empty()).map(SharedString::from);
        self
    }

    pub fn said(mut self, said: Option<String>) -> Self {
        self.said = said.filter(|s| !s.trim().is_empty());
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

    pub fn on_move_to(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_move_to = Some(Rc::new(f));
        self
    }

    handler!(on_edit);
    handler!(on_toggle_move);
    handler!(on_remove);
    handler!(on_keep);
    handler!(on_undo);
    handler!(on_discard);
    handler!(on_open_screenshot);
}

impl RenderOnce for OpenedRule {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let id = self.id;
        let bid = |name: &str| SharedString::from(format!("{id}-{name}"));

        let mut actions = div().flex().flex_wrap().items_center().gap(theme::s8());
        match self.actions {
            ReviewActions::Standard => {
                if self.can_edit {
                    actions = actions.child(
                        Button::new(bid("edit"), "Edit", pal)
                            .tooltip("Edit", Some("E"))
                            .on_click_opt(self.on_edit),
                    );
                }
                if self.can_move {
                    actions = actions.child(
                        Button::new(bid("move"), "Move to…", pal)
                            .kind(ButtonKind::Quiet)
                            .selected(self.move_targets.is_some())
                            .on_click_opt(self.on_toggle_move),
                    );
                }
                if self.can_edit {
                    actions = actions.child(if self.confirming_remove {
                        Button::new(bid("remove"), "Click again to remove", pal)
                            .kind(ButtonKind::Danger)
                            .on_click_opt(self.on_remove)
                    } else {
                        Button::new(bid("remove"), "Remove", pal)
                            .kind(ButtonKind::Quiet)
                            .tooltip("Remove", Some("Delete"))
                            .on_click_opt(self.on_remove)
                    });
                }
            }
            ReviewActions::ReviewNew | ReviewActions::ReviewProposed => {
                let (second, second_cb) = if self.actions == ReviewActions::ReviewNew {
                    ("Undo", self.on_undo)
                } else {
                    ("Decline", self.on_discard)
                };
                actions = actions
                    .child(
                        Button::new(bid("keep"), "Accept", pal)
                            .kind(ButtonKind::Main)
                            .tooltip("Accept", Some("Ctrl+Enter"))
                            .on_click_opt(self.on_keep),
                    )
                    .child(
                        Button::new(bid("second"), second, pal)
                            .kind(ButtonKind::Quiet)
                            .on_click_opt(second_cb),
                    );
            }
        }

        let move_row = self.move_targets.map(|targets| {
            let mut row = div().flex().flex_wrap().items_center().gap(theme::s8());
            for (i, (name, title)) in targets.into_iter().enumerate() {
                let cb = self.on_move_to.clone();
                row = row.child(
                    Button::new(bid(&format!("move-to-{i}")), title, pal)
                        .kind(ButtonKind::Quiet)
                        .flush(i == 0)
                        .when_some(cb, |b, cb| b.on_click(move |_, w, cx| cb(&name, w, cx))),
                );
            }
            row
        });

        let notes = (!self.notes.is_empty()).then(|| {
            let mut col = div().flex().flex_col().gap(theme::s4()).child(
                div()
                    .text_token(theme::SMALL_STRONG)
                    .text_color(pal.muted)
                    .child("Notes"),
            );
            for (i, (id, title)) in self.notes.into_iter().enumerate() {
                let cb = self.on_open_note.clone();
                col = col.child(
                    div().flex().child(
                        Link::new(bid(&format!("note-{i}")), title, LinkTone::Muted, pal)
                            .style(theme::BODY)
                            .when_some(cb, |l, cb| l.on_click(move |_, w, cx| cb(&id, w, cx))),
                    ),
                );
            }
            col
        });

        let exact = self.exact_time;
        let who = div()
            .id(bid("who"))
            .text_token(theme::SMALL)
            .text_color(pal.muted)
            .when_some(exact, |el, ts| {
                el.tooltip(move |_, cx| tooltip_view(ts.clone(), None, pal, cx))
            })
            .child(self.who);

        let shot = self.screenshot.map(|path| {
            let (h, on_hover) = motion::hover(bid("shot"), window, cx);
            div().flex().child(
                div()
                    .id(bid("shot"))
                    .max_w(theme::screenshot_max_width())
                    .max_h(theme::screenshot_max_height())
                    .rounded(theme::r_ctl())
                    .border(theme::hairline(window))
                    .border_color(theme::mix(pal.line_strong, pal.muted, h * 0.6))
                    .overflow_hidden()
                    .cursor_pointer()
                    .on_hover(on_hover)
                    .tooltip(move |_, cx| tooltip_view("Open the full image", None, pal, cx))
                    .when_some(self.on_open_screenshot, |el, f| {
                        el.on_click(move |ev, w, cx| f(ev, w, cx))
                    })
                    .child(
                        crate::pictures::show(path)
                            .max_w(theme::screenshot_max_width())
                            .max_h(theme::screenshot_max_height())
                            .object_fit(ObjectFit::Contain),
                    ),
            )
        });

        div()
            .w_full()
            .pt(theme::opened_pad_top())
            .pb(theme::s4())
            .flex()
            .flex_col()
            .gap(theme::opened_gap())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::s4())
                    .when_some(self.said, |el, said| {
                        el.child(
                            div()
                                .text_token(theme::SAID)
                                .text_color(pal.text)
                                .child(SharedString::from(format!("“{said}”"))),
                        )
                    })
                    .child(who),
            )
            .when_some(self.why, |el, why| {
                el.child(
                    div()
                        .text_token(theme::BODY)
                        .text_color(pal.muted)
                        .child(SharedString::from(why)),
                )
            })
            .when_some(shot, |el, s| el.child(s))
            .when_some(notes, |el, n| el.child(n))
            .child(actions)
            .when_some(move_row, |el, r| el.child(r))
    }
}
