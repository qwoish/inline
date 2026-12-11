//! Agent view: replaces the profile page inside the exact same
//! reading column with what agents receive, the token sentence, and a `Copy text` button.

use gpui::{
    App, ClickEvent, HighlightStyle, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    StyledText, Window, div, font,
};

use crate::components::secondary_button;
use crate::theme::{self, Palette, TextStyled};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct AgentView {
    palette: Palette,
    profile_name: String,
    rendered_text: String,
    tokens: usize,
    budget: Option<u64>,
    copied: bool,
    copy_focused: bool,
    on_copy: Option<ClickHandler>,
}

impl AgentView {
    pub fn new(
        palette: Palette,
        profile_name: impl Into<String>,
        rendered_text: impl Into<String>,
        tokens: usize,
        budget: Option<u64>,
        copied: bool,
    ) -> Self {
        Self {
            palette,
            profile_name: profile_name.into(),
            rendered_text: rendered_text.into(),
            tokens,
            budget,
            copied,
            copy_focused: false,
            on_copy: None,
        }
    }

    pub fn copy_focused(mut self, focused: bool) -> Self {
        self.copy_focused = focused;
        self
    }

    pub fn on_copy(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_copy = Some(Box::new(f));
        self
    }
}

impl RenderOnce for AgentView {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);

        let intro = if self.profile_name == "main" {
            "Sent to every agent by start(). ".to_string()
        } else {
            format!(
                "Sent when an agent calls load_profile(\"{}\"). ",
                self.profile_name
            )
        };

        let over_budget = self.budget.is_some_and(|b| self.tokens as u64 > b);
        let token_phrase = match self.budget {
            Some(b) => format!("{} of {} tokens.", self.tokens, b),
            None => format!("{} tokens.", self.tokens),
        };
        let suffix = if over_budget {
            " Trim it, or move part of it into a child profile."
        } else {
            ""
        };

        let mut sub_font = font(theme::READ.font);
        sub_font.features = theme::tabular_nums();

        let sub_full = format!("{intro}{token_phrase}{suffix}");
        let subtitle = if over_budget {
            let start = intro.len();
            let end = start + token_phrase.len();
            let danger = HighlightStyle {
                color: Some(pal.danger),
                ..Default::default()
            };
            div()
                .mt(theme::s1())
                .text_token(theme::READ)
                .font(sub_font)
                .text_color(pal.text_muted)
                .child(StyledText::new(sub_full).with_highlights(vec![(start..end, danger)]))
        } else {
            div()
                .mt(theme::s1())
                .text_token(theme::READ)
                .font(sub_font)
                .text_color(pal.text_muted)
                .child(sub_full)
        };

        let mut code_block = div()
            .mt(theme::s5())
            .pt(theme::s4())
            .border_t(line)
            .border_color(pal.border)
            .flex()
            .flex_col();

        for raw_line in self.rendered_text.lines() {
            if raw_line.is_empty() {
                code_block = code_block.child(div().h(theme::CODE.line()));
            } else if raw_line.starts_with("# ") || raw_line.starts_with("## ") {
                code_block = code_block.child(
                    div()
                        .text_token(theme::CODE_HEADING)
                        .text_color(pal.text)
                        .child(SharedString::from(raw_line.to_string())),
                );
            } else {
                code_block = code_block.child(
                    div()
                        .text_token(theme::CODE)
                        .text_color(pal.text_muted)
                        .child(SharedString::from(raw_line.to_string())),
                );
            }
        }

        let copy_label = if self.copied { "Copied" } else { "Copy text" };

        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .text_token(theme::TITLE)
                    .text_color(pal.text)
                    .child("What agents receive"),
            )
            .child(subtitle)
            .child(code_block)
            .child(div().mt(theme::s5()).flex().child(secondary_button(
                "agent-view-copy",
                copy_label,
                pal,
                window,
                self.copy_focused,
                self.on_copy,
            )))
    }
}
