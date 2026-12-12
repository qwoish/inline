//! A request for review: flags, the plan with its lines marked,
//! notes, and the answer.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ElementId, Entity, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, Styled, Window, canvas, div, prelude::FluentBuilder,
};
use gpui_component::input::{Input, InputState};
use inline_core::ReviewStatus;

use crate::components::{
    Button, ButtonKind, ClickHandler, IndexHandler, Link, LinkTone, PageHeader, Sheet, SheetGroup,
    StrHandler, empty_state,
};
use crate::needs::RequestModel;
use crate::theme::{self, Palette, TextStyled};

/// Where each marked line was last drawn, so `Show in plan` can scroll to it.
pub type LineAnchors = Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>;

#[derive(IntoElement)]
pub struct RequestPage {
    palette: Palette,
    model: RequestModel,
    notes: Entity<InputState>,
    hot_line: Option<usize>,
    anchors: LineAnchors,
    on_back: Option<ClickHandler>,
    on_show: Option<IndexHandler>,
    on_send_back: Option<ClickHandler>,
    on_approve: Option<ClickHandler>,
    on_open_file: Option<StrHandler>,
}

impl RequestPage {
    pub fn new(
        palette: Palette,
        model: RequestModel,
        notes: Entity<InputState>,
        anchors: LineAnchors,
    ) -> Self {
        Self {
            palette,
            model,
            notes,
            hot_line: None,
            anchors,
            on_back: None,
            on_show: None,
            on_send_back: None,
            on_approve: None,
            on_open_file: None,
        }
    }

    /// The line `Show in plan` just scrolled to, flashed `control-hi`.
    pub fn hot_line(mut self, line: Option<usize>) -> Self {
        self.hot_line = line;
        self
    }

    pub fn on_back(mut self, f: ClickHandler) -> Self {
        self.on_back = Some(f);
        self
    }

    /// `Show in plan`, with the line's index.
    pub fn on_show(mut self, f: IndexHandler) -> Self {
        self.on_show = Some(f);
        self
    }

    pub fn on_send_back(mut self, f: ClickHandler) -> Self {
        self.on_send_back = Some(f);
        self
    }

    pub fn on_approve(mut self, f: ClickHandler) -> Self {
        self.on_approve = Some(f);
        self
    }

    /// An attached file, by its full path.
    pub fn on_open_file(mut self, f: StrHandler) -> Self {
        self.on_open_file = Some(f);
        self
    }
}

pub const NOTES_PLACEHOLDER: &str = "Notes for the agent (optional). Sent with either answer.";

impl RenderOnce for RequestPage {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let m = self.model;
        let mut out: Vec<AnyElement> = Vec::new();

        let back = div().flex().mb(-theme::s16()).child(
            Link::new("request-back", "\u{2190} Home", LinkTone::Muted, pal)
                .style(theme::SMALL)
                .on_click_opt(self.on_back),
        );
        out.push(back.into_any_element());
        out.push(
            PageHeader::new(pal, m.title.clone())
                .when(m.sentence.clone())
                .into_any_element(),
        );

        // Flags (plans only).
        if m.kind == inline_core::ReviewKind::Plan {
            if m.flags.is_empty() {
                out.push(empty_state(
                    "Inline's plan check found nothing that breaks Main.",
                    pal,
                ));
            } else {
                let mut groups = Vec::new();
                for (i, f) in m.flags.iter().enumerate() {
                    let line = m.flag_lines.get(i).copied().flatten();
                    let show = line.and_then(|l| {
                        let cb = self.on_show.clone()?;
                        Some(
                            Link::new(
                                ElementId::NamedInteger("flag-show".into(), i as u64),
                                "Show in plan",
                                LinkTone::Muted,
                                pal,
                            )
                            .on_click(move |_, window, cx| cb(&l, window, cx)),
                        )
                    });
                    let row = div()
                        .flex()
                        .flex_col()
                        .gap(theme::s4())
                        .when(!f.quote.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_token(theme::BODY_MEDIUM)
                                    .text_color(pal.text)
                                    .child(format!("\u{201c}{}\u{201d}", f.quote)),
                            )
                        })
                        .child(
                            div()
                                .text_token(theme::BODY)
                                .text_color(pal.muted)
                                .child(SharedString::from(f.rule.clone())),
                        )
                        .when_some(show, |el, s| {
                            el.child(div().flex().mt(theme::s4()).child(s))
                        });
                    groups.push(SheetGroup::new(
                        f.label.clone(),
                        vec![row.into_any_element()],
                    ));
                }
                out.push(Sheet::new(pal).groups(groups).into_any_element());
            }
        }

        // The text, its flagged lines marked.
        let mut lines: Vec<AnyElement> = Vec::new();
        for (i, l) in m.lines.iter().enumerate() {
            if l.text.trim().is_empty() {
                lines.push(div().h(theme::s8()).into_any_element());
                continue;
            }
            let hot = self.hot_line == Some(i);
            let anchors = self.anchors.clone();
            let el = div()
                .relative()
                .mx(-theme::plan_line_pad_x())
                .px(theme::plan_line_pad_x())
                .py(theme::plan_line_pad_y())
                .text_token(if l.heading {
                    theme::BODY_STRONG
                } else {
                    theme::BODY
                })
                .text_color(pal.text)
                .when(l.flagged, |el| {
                    el.rounded_r(theme::r_row())
                        .bg(if hot { pal.control_hi } else { pal.surface_hi })
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left_0()
                                .w(theme::mark_bar())
                                .bg(pal.accent),
                        )
                        .child(
                            canvas(
                                move |bounds, _, _| {
                                    anchors.borrow_mut().insert(i, bounds);
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_full(),
                        )
                })
                .child(SharedString::from(l.text.clone()));
            lines.push(el.into_any_element());
        }
        if !lines.is_empty() {
            out.push(
                Sheet::new(pal)
                    .group(SheetGroup {
                        heading: None,
                        rows: lines,
                    })
                    .into_any_element(),
            );
        }

        if !m.attachments.is_empty() {
            let mut files = div().flex().flex_col().gap(theme::s4());
            for (i, (name, path)) in m.attachments.iter().enumerate() {
                let p = path.to_string_lossy().into_owned();
                let cb = self.on_open_file.clone();
                files = files.child(
                    div().flex().child(
                        Link::new(
                            ElementId::NamedInteger("request-file".into(), i as u64),
                            name.clone(),
                            LinkTone::Muted,
                            pal,
                        )
                        .style(theme::BODY_MEDIUM)
                        .when_some(cb, |l, cb| {
                            l.on_click(move |_, window, cx| cb(&p, window, cx))
                        }),
                    ),
                );
            }
            out.push(
                Sheet::new(pal)
                    .group(SheetGroup::new("Attached", vec![files.into_any_element()]))
                    .into_any_element(),
            );
        }

        if m.status == ReviewStatus::Pending {
            let notes = div()
                .w_full()
                .px(theme::notes_pad_x())
                .py(theme::notes_pad_y())
                .rounded(theme::r_panel())
                .bg(pal.surface)
                .border(theme::hairline(window))
                .border_color(pal.line)
                .child(
                    Input::new(&self.notes)
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .p_0()
                        .text_token(theme::BODY),
                );
            let acts = div()
                .flex()
                .justify_end()
                .gap(theme::s8())
                .child(
                    Button::new("request-send-back", "Send back", pal)
                        .on_click_opt(self.on_send_back),
                )
                .child(
                    Button::new("request-approve", "Approve", pal)
                        .kind(ButtonKind::Main)
                        .on_click_opt(self.on_approve),
                );
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::s12())
                    .child(notes)
                    .child(acts)
                    .into_any_element(),
            );
        } else if let Some(n) = &m.notes {
            out.push(empty_state(format!("Your notes: {n}"), pal));
        }

        div()
            .flex()
            .flex_col()
            .gap(theme::block_gap())
            .children(out)
    }
}
