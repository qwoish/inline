//! The Knock tab's page: Requests and Agents as one choice, then plain
//! rows. Answering always happens in Knock's own tray.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
    prelude::FluentBuilder,
};

use crate::components::{Button, ButtonKind, Segmented};
use crate::theme::{self, Palette, TextStyled};

pub enum KnockRow {
    /// Requests wait: the line and Answer in Knock.
    Waiting(String),
    Line(String),
    Agent {
        name: String,
        doing: String,
    },
}

type IndexHandler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;
type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct KnockPage {
    palette: Palette,
    requests: Vec<KnockRow>,
    agents: Vec<KnockRow>,
    view: usize,
    not_running: bool,
    said: Option<String>,
    on_view: Option<IndexHandler>,
    on_open: Option<Click>,
}

impl KnockPage {
    pub fn new(
        palette: Palette,
        requests: Vec<KnockRow>,
        agents: Vec<KnockRow>,
        view: usize,
    ) -> Self {
        Self {
            palette,
            requests,
            agents,
            view,
            not_running: false,
            said: None,
            on_view: None,
            on_open: None,
        }
    }
    pub fn not_running(mut self, yes: bool) -> Self {
        self.not_running = yes;
        self
    }
    pub fn said(mut self, said: Option<String>) -> Self {
        self.said = said;
        self
    }
    pub fn on_view(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_view = Some(Rc::new(f));
        self
    }
    pub fn on_open(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for KnockPage {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let open_button = |label: &'static str| {
            let f = self.on_open.clone();
            Button::new("knock-open", label, pal)
                .kind(ButtonKind::Main)
                .when_some(f, |b, f| b.on_click(move |e, w, cx| f(e, w, cx)))
        };
        let mut col = div().w_full().flex().flex_col().gap(theme::s16());
        if self.not_running {
            col = col
                .child(
                    div()
                        .text_token(theme::SAID)
                        .text_color(pal.text)
                        .child("Knock isn't running."),
                )
                .child(
                    div()
                        .text_token(theme::BODY)
                        .text_color(pal.muted)
                        .child("Inline won't start it for you. Open it when you want it, and its agents and requests show here."),
                )
                .child(div().flex().child(open_button("Open Knock")));
        } else {
            let mut seg = Segmented::new(
                "knock-view",
                vec!["Requests".into(), "Agents".into()],
                self.view,
                pal,
            );
            if let Some(f) = self.on_view.clone() {
                seg = seg.on_select(move |i, w, cx| f(i, w, cx));
            }
            col = col.child(div().flex().child(seg));
            let rows = if self.view == 0 {
                self.requests
            } else {
                self.agents
            };
            let mut list = div().w_full().flex().flex_col();
            let empty = rows.is_empty();
            for (i, r) in rows.into_iter().enumerate() {
                let row = div()
                    .w_full()
                    .py(theme::s12())
                    .when(i > 0, |el| el.border_t(line).border_color(pal.line))
                    .flex()
                    .items_center()
                    .gap(theme::s16())
                    .text_token(theme::BODY)
                    .text_color(pal.text);
                list = list.child(match r {
                    KnockRow::Waiting(text) => row
                        .child(
                            div()
                                .flex_1()
                                .text_token(theme::SAID)
                                .child(SharedString::from(text)),
                        )
                        .child(open_button("Answer in Knock")),
                    KnockRow::Line(text) => row.child(SharedString::from(text)),
                    KnockRow::Agent { name, doing } => row.child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_token(theme::BODY_MEDIUM)
                                    .child(SharedString::from(name)),
                            )
                            .child(
                                div()
                                    .text_token(theme::SMALL)
                                    .text_color(pal.muted)
                                    .child(SharedString::from(doing)),
                            ),
                    ),
                });
            }
            if empty {
                list = list.child(
                    div()
                        .py(theme::s12())
                        .text_token(theme::BODY)
                        .text_color(pal.muted)
                        .child("No agents are checked in."),
                );
            }
            col = col.child(list);
        }
        if let Some(s) = self.said {
            col = col.child(
                div()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(SharedString::from(s)),
            );
        }
        col
    }
}
