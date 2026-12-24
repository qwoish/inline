//! A project's orchestrator: the key on its cover with the name, and the panel under it that
//! says what it's on, the rules it keeps and the files it looks after.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, Entity, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, svg,
};
use gpui_component::input::InputState;
use inline_core::LeadDesk;

use crate::assets;
use crate::components::{
    Button, ButtonKind, ClickHandler, float_panel, keyboard_target, motion, plain_input, raised,
};
use crate::theme::{self, Palette, TextStyled};

/// Design px.
const WIDE_PX: f32 = 420.0;
/// How many of its rules show before the rest is a number.
const RULES: usize = 6;
const RULE_CHARS: usize = 120;

/// The key on the cover. Without an orchestrator it's a quiet way to name one.
pub fn lead_key(
    name: Option<&str>,
    pal: Palette,
    window: &mut Window,
    cx: &mut App,
    on: ClickHandler,
) -> AnyElement {
    let Some(name) = name else {
        return Button::new("project-lead", "Orchestrator", pal)
            .kind(ButtonKind::Quiet)
            .icon(assets::PLUS)
            .keyboard()
            .on_click(on)
            .into_any_element();
    };
    let (h, on_hover) = motion::hover("project-lead", window, cx);
    let key = keyboard_target(div().id("project-lead"), pal, window)
        .relative()
        .flex_shrink_0()
        .h(theme::ctl_height())
        .px(theme::ctl_pad_x())
        .rounded(theme::r_ctl())
        .flex()
        .items_center()
        .gap(theme::r(7.0))
        .whitespace_nowrap()
        .cursor_pointer()
        .text_token(theme::SMALL_MEDIUM);
    raised(key, pal, window)
        .bg(theme::mix(pal.control, pal.control_hi, h))
        .on_hover(on_hover)
        .on_click(on)
        .child(
            svg()
                .path(assets::AGENTS)
                .size(theme::icon_small())
                .text_color(pal.ink),
        )
        .child(div().text_color(pal.ink).child("Orchestrator"))
        .child(
            div()
                .text_color(pal.text)
                .child(SharedString::from(name.to_string())),
        )
        .into_any_element()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeadPick {
    /// Open one of its files, or its page.
    File(PathBuf),
    /// Its page among the agents, with its messages.
    Messages,
    Rename,
    Save,
    /// Nobody leads this project any more.
    Off,
}

type Handler = Rc<dyn Fn(&LeadPick, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct LeadPanel {
    pub palette: Palette,
    pub desk: Option<LeadDesk>,
    /// Now, in seconds since 1970.
    pub now: u64,
    /// The field its name is typed in, while it's being named.
    pub naming: Option<Entity<InputState>>,
    pub on_pick: Handler,
}

/// What it's on, or how it left things.
pub fn standing(desk: &LeadDesk, now: u64) -> String {
    let Some(a) = &desk.session else {
        return "It hasn't started here yet. The next chat on this project takes the name.".into();
    };
    let ago = crate::model::age_of(a.finished_ms.unwrap_or(a.updated_ms) / 1000, now);
    match a.finished() {
        true => match inline_core::first_sentence(&a.summary) {
            Some(s) => format!("Last here {ago}: {s}"),
            None => format!("Last here {ago}."),
        },
        false if a.doing.is_empty() => format!("Here {ago}."),
        false => format!("On {}, {ago}.", a.doing.trim_end_matches('.')),
    }
}

/// A rule as the panel says it: its first sentence, whole, unless that's a very long one.
fn rule_line(rule: &str) -> String {
    let first = inline_core::first_sentence(rule).unwrap_or_default();
    inline_core::truncate(&first, RULE_CHARS)
}

impl LeadPanel {
    fn button(
        &self,
        id: &'static str,
        says: &'static str,
        pick: LeadPick,
        kind: ButtonKind,
    ) -> Button {
        let on = self.on_pick.clone();
        Button::new(id, says, self.palette)
            .kind(kind)
            .keyboard()
            .on_click(move |_, w, cx| on(&pick, w, cx))
    }

    fn file(
        &self,
        i: usize,
        name: &str,
        ago: String,
        path: &Path,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let pal = self.palette;
        let id = ElementId::NamedInteger("lead-file".into(), i as u64);
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let (on, pick) = (self.on_pick.clone(), LeadPick::File(path.to_path_buf()));
        keyboard_target(div().id(id), pal, window)
            .w_full()
            .h(theme::r(34.0))
            .px(theme::s8())
            .rounded(theme::r_ctl())
            .flex()
            .items_center()
            .justify_between()
            .gap(theme::s12())
            .cursor_pointer()
            .on_hover(on_hover)
            .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
            .on_click(move |_, w, cx| on(&pick, w, cx))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_token(theme::BODY_MEDIUM)
                    .text_color(pal.text)
                    .child(SharedString::from(name.to_string())),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(SharedString::from(ago)),
            )
            .into_any_element()
    }
}

impl RenderOnce for LeadPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let heading = |s: &'static str| {
            div()
                .pt(theme::s16())
                .pb(theme::s4())
                .text_token(theme::SMALL_STRONG)
                .text_color(pal.ink)
                .child(s)
        };
        let words = |s: String| {
            div()
                .w_full()
                .text_token(theme::BODY)
                .text_color(pal.muted)
                .child(SharedString::from(s))
        };
        let panel = float_panel(pal, window)
            .w(theme::r(WIDE_PX))
            .p(theme::s20())
            .flex()
            .flex_col();
        if let Some(input) = &self.naming {
            let had = self.desk.is_some();
            return panel
                .child(
                    div()
                        .text_token(theme::LEAD_STRONG)
                        .text_color(pal.text)
                        .child("Name the orchestrator"),
                )
                .child(words(
                    "The agent you talk the whole project through with. Every new chat goes on \
                     as the same one, with its own rules and files."
                        .into(),
                ))
                .child(
                    div()
                        .mt(theme::s16())
                        .h(theme::r(42.0))
                        .px(theme::s12())
                        .rounded(theme::r_row())
                        .flex()
                        .items_center()
                        .bg(pal.well)
                        .border(line)
                        .border_color(pal.line_strong)
                        .text_color(pal.text)
                        .child(plain_input(input, theme::LEAD)),
                )
                .child(
                    div()
                        .pt(theme::s12())
                        .flex()
                        .gap(theme::s8())
                        .child(self.button("lead-save", "Save", LeadPick::Save, ButtonKind::Main))
                        .when(had, |el| {
                            el.child(self.button(
                                "lead-off",
                                "Take the name off",
                                LeadPick::Off,
                                ButtonKind::Quiet,
                            ))
                        }),
                )
                .into_any_element();
        }
        let Some(desk) = &self.desk else {
            return panel.into_any_element();
        };
        let more = desk.rules.len().saturating_sub(RULES);
        let rules = desk.rules.iter().take(RULES).map(|r| {
            div()
                .w_full()
                .py(theme::r(3.0))
                .flex()
                .items_start()
                .gap(theme::s8())
                .child(
                    div()
                        .mt(theme::r(9.0))
                        .size(theme::r(4.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(pal.muted),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_token(theme::BODY)
                        .text_color(pal.text)
                        .child(SharedString::from(rule_line(r))),
                )
        });
        let rules: Vec<AnyElement> = rules.map(IntoElement::into_any_element).collect();
        let files: Vec<AnyElement> = desk
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let ago = crate::model::age_of(f.changed_ms / 1000, self.now);
                self.file(i, &f.name, ago, &f.path, window, cx)
            })
            .collect();
        panel
            .child(
                div()
                    .text_token(theme::LARGE)
                    .text_color(pal.text)
                    .child(SharedString::from(desk.name.clone())),
            )
            .child(words(standing(desk, self.now)))
            .child(heading("Its rules"))
            .when(rules.is_empty(), |el| {
                el.child(words(match desk.page {
                    Some(_) => "Its page has no list of rules yet.".into(),
                    None => format!(
                        "{} hasn't written its page yet. It's asked to when it starts: \
                         knowledge/LEAD.md in the project's folder.",
                        desk.name
                    ),
                }))
            })
            .children(rules)
            .when(more > 0, |el| {
                el.child(words(format!("And {more} more on its page.")))
            })
            .when(!files.is_empty(), |el| {
                el.child(heading("Looks after"))
                    .child(div().mx(-theme::s8()).flex().flex_col().children(files))
            })
            .child(
                div()
                    .mt(theme::s16())
                    .flex()
                    .gap(theme::s8())
                    .when_some(desk.page.clone(), |el, p| {
                        el.child(self.button(
                            "lead-page",
                            "Open its page",
                            LeadPick::File(p),
                            ButtonKind::Default,
                        ))
                    })
                    .when(desk.session.is_some(), |el| {
                        el.child(self.button(
                            "lead-messages",
                            "Messages",
                            LeadPick::Messages,
                            ButtonKind::Default,
                        ))
                    })
                    .child(self.button(
                        "lead-rename",
                        "Rename",
                        LeadPick::Rename,
                        ButtonKind::Quiet,
                    )),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_is_its_first_sentence() {
        assert_eq!(rule_line("Say it once. Then go on."), "Say it once.");
        let long = rule_line(&"word ".repeat(60));
        assert!(long.ends_with('…') && long.chars().count() <= RULE_CHARS + 1);
    }

    #[test]
    fn an_orchestrator_says_where_it_stands() {
        let mut desk = LeadDesk {
            name: "Jev".into(),
            ..Default::default()
        };
        assert!(standing(&desk, 1000).starts_with("It hasn't started"));
        let mut a = inline_core::AgentSession {
            name: "Jev".into(),
            tool: "claude-code".into(),
            project: None,
            doing: "the Spellbook.".into(),
            started_ms: 0,
            updated_ms: 1_000_000,
            finished_ms: None,
            summary: String::new(),
            report: None,
            figure: None,
        };
        desk.session = Some(a.clone());
        assert_eq!(standing(&desk, 1300), "On the Spellbook, five minutes ago.");
        a.finished_ms = Some(1_000_000);
        a.summary = "Built it. And more.".into();
        desk.session = Some(a);
        assert_eq!(
            standing(&desk, 1300),
            "Last here five minutes ago: Built it."
        );
    }
}
