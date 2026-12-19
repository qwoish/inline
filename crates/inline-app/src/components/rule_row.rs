//! A rule row on the sheet: `body` text whose hover animates to
//! `surface-hi`, opening in place with its details pushed in underneath.

use gpui::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, HighlightStyle, InteractiveElement,
    IntoElement, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled,
    StyledText, Window, div, prelude::FluentBuilder,
};

use crate::components::{ClickHandler, focus_ring, motion};
use crate::theme::{self, Palette, TextStyled};

/// What leads the row's text.
#[derive(Debug, Clone)]
pub enum RuleLead {
    None,
    /// A skill name or reference title in 500, inline before the rest of the sentence.
    Strong(String),
    /// A related profile: its name in 500 on its own line, its "when" sentence under it.
    Profile(String),
}

#[derive(IntoElement)]
pub struct RuleRow {
    id: SharedString,
    palette: Palette,
    lead: RuleLead,
    text: String,
    open: bool,
    focused: bool,
    on_shell: bool,
    on_click: Option<ClickHandler>,
    opened: Option<AnyElement>,
}

impl RuleRow {
    pub fn new(
        id: impl Into<SharedString>,
        palette: Palette,
        lead: RuleLead,
        text: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            palette,
            lead,
            text: text.into(),
            open: false,
            focused: false,
            on_shell: false,
            on_click: None,
            opened: None,
        }
    }

    /// Highlights to `surface` instead of `surface-hi` when sitting directly on `shell`.
    pub fn on_shell(mut self, on_shell: bool) -> Self {
        self.on_shell = on_shell;
        self
    }

    /// Whether the rule is open (the content passed to `opened` animates in or out).
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }

    /// The opened details, present while the rule is open or closing.
    pub fn opened(mut self, body: Option<AnyElement>) -> Self {
        self.opened = body;
        self
    }
}

impl RenderOnce for RuleRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let row_id = ElementId::Name(self.id.clone());
        let (h, on_hover) = motion::hover(row_id.clone(), window, cx);
        let open_dur = motion::duration(theme::T_OPEN_MS, cx);
        let open_now = self.open;
        let (open_state, open_t) = motion::use_tween(
            ElementId::NamedChild(Box::new(row_id.clone()), "open-bg".into()),
            || motion::Tween::starting(false, open_now),
            open_dur,
            window,
            cx,
        );
        if open_state.read(cx).target() != open_now {
            open_state.update(cx, |t, _| t.set(open_now, open_dur));
            window.request_animation_frame();
        }

        // A plain list reads as one: each line after a small dot, on the line's first row.
        let bullet = |t: AnyElement| {
            // The dot sits in the padding, out of the text's way: in a flex row beside it, a
            // line that wraps was measured as one line and the rows below crept up.
            let line = theme::BODY.line_px * theme::BODY.size_design() / theme::BODY.size_px;
            div()
                .relative()
                .w_full()
                .min_w_0()
                .pl(theme::r(17.0))
                .child(
                    div()
                        .absolute()
                        .left(theme::r(1.0))
                        .top(theme::r((line - 5.0) / 2.0))
                        .size(theme::r(5.0))
                        .rounded_full()
                        .bg(pal.muted),
                )
                .child(t)
                .into_any_element()
        };
        let text: AnyElement = match self.lead {
            RuleLead::None => bullet(
                div()
                    .w_full()
                    .min_w_0()
                    .text_token(theme::BODY)
                    .text_color(pal.text)
                    .child(SharedString::from(self.text))
                    .into_any_element(),
            ),
            RuleLead::Strong(lead) => {
                let full = if self.text.is_empty() {
                    lead.clone()
                } else {
                    format!("{lead} {}", self.text)
                };
                let strong = HighlightStyle {
                    font_weight: Some(FontWeight::MEDIUM),
                    ..Default::default()
                };
                let t = div()
                    .w_full()
                    .min_w_0()
                    .text_token(theme::BODY)
                    .text_color(pal.text)
                    .child(StyledText::new(full).with_highlights(vec![(0..lead.len(), strong)]))
                    .into_any_element();
                bullet(t)
            }
            RuleLead::Profile(name) => div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_token(theme::BODY_MEDIUM)
                        .text_color(pal.text)
                        .child(SharedString::from(name)),
                )
                .when(!self.text.is_empty(), |el| {
                    el.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_token(theme::BODY)
                            .text_color(pal.muted)
                            .child(SharedString::from(self.text)),
                    )
                })
                .into_any_element(),
        };

        let head = div()
            .id(ElementId::NamedChild(
                Box::new(row_id.clone()),
                "head".into(),
            ))
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .cursor_pointer()
            .when_some(self.on_click, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .child(text);

        let opened = self.opened.map(|body| {
            motion::reveal(
                ElementId::NamedChild(Box::new(row_id.clone()), "reveal".into()),
                self.open,
                body,
                window,
                cx,
            )
        });

        let hover_bg = if self.on_shell {
            pal.surface
        } else {
            pal.surface_hi
        };
        let t = h.max(open_t);
        div()
            .id(row_id)
            .relative()
            .min_w_0()
            .mx(-theme::row_pad_x())
            .px(theme::row_pad_x())
            .py(theme::row_pad_y())
            .rounded(theme::r_row())
            .bg(theme::mix(hover_bg.opacity(0.0), hover_bg, t))
            // Always there, so the words don't shift when it shows.
            .when(self.on_shell, |el| {
                el.border(theme::hairline(window))
                    .border_color(pal.edge.opacity(t))
            })
            .flex()
            .flex_col()
            .on_hover(on_hover)
            .child(head)
            .when_some(opened, |el, o| el.child(o))
            .when(self.focused, |el| el.child(focus_ring(pal, theme::r_row())))
    }
}
