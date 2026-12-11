//! Agent view: replaces the profile page inside the exact same
//! reading column with what agents receive, the token sentence, and a `Copy text` button.

use std::ops::Range;

use gpui::{
    App, ClickEvent, HighlightStyle, IntoElement, ParentElement, RenderOnce, Styled, StyledText,
    Window, div, font,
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
                let highlights = heading_highlights(raw_line, pal);
                code_block = code_block.child(
                    div()
                        .text_token(theme::CODE_HEADING)
                        .text_color(pal.text)
                        .child(StyledText::new(raw_line.to_string()).with_highlights(highlights)),
                );
            } else {
                let highlights = body_highlights(raw_line, pal);
                code_block = code_block.child(
                    div()
                        .text_token(theme::CODE)
                        .text_color(pal.text_muted)
                        .child(StyledText::new(raw_line.to_string()).with_highlights(highlights)),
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

/// Character pass: quiet Markdown heading markers (`# `, `## `) and parenthetical
/// hints (`(fetch with get)`) in `text_faint` so the rendered prompt scans without adding chrome.
fn heading_highlights(line: &str, pal: Palette) -> Vec<(Range<usize>, HighlightStyle)> {
    let faint = HighlightStyle {
        color: Some(pal.text_faint),
        ..Default::default()
    };
    let mut out = Vec::new();
    let prefix_len = if line.starts_with("## ") {
        3
    } else if line.starts_with("# ") {
        2
    } else {
        0
    };
    if prefix_len > 0 {
        out.push((0..prefix_len, faint));
    }
    if let Some(idx) = line.rfind(" (")
        && line.ends_with(')')
        && idx >= prefix_len
    {
        out.push((idx + 1..line.len(), faint));
    }
    out
}

/// Character pass: quiet bullet markers (`- `) and trailing `(screenshot: get …)`
/// or `(get …)` references in `text_faint`, while giving the rule text itself full `text` ink.
fn body_highlights(line: &str, pal: Palette) -> Vec<(Range<usize>, HighlightStyle)> {
    let faint = HighlightStyle {
        color: Some(pal.text_faint),
        ..Default::default()
    };
    let ink = HighlightStyle {
        color: Some(pal.text),
        ..Default::default()
    };
    let mut out = Vec::new();
    let Some(rest) = line.strip_prefix("- ") else {
        return out;
    };
    out.push((0..2, faint));
    let tail_start = trailing_ref_start(line);
    let body_end = tail_start.unwrap_or(line.len());
    if !rest.is_empty() && body_end > 2 {
        out.push((2..body_end, ink));
    }
    if let Some(start) = tail_start {
        out.push((start..line.len(), faint));
    }
    out
}

fn trailing_ref_start(line: &str) -> Option<usize> {
    if !line.ends_with(')') {
        return None;
    }
    for marker in [" (screenshot: get ", " (get ", " — get "] {
        if let Some(idx) = line.rfind(marker) {
            return Some(idx + 1);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_highlights_mark_prefix_and_hint() {
        let pal = Palette::day();
        let h = heading_highlights("## References (fetch with get)", pal);
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].0, 0..3);
        assert_eq!(h[1].0, 14..30);
    }

    #[test]
    fn body_highlights_separate_marker_text_and_ref() {
        let pal = Palette::day();
        let line = "- No tall pills (screenshot: get 01ARZ3NDEKTSV4RRFFQ69G5FAV)";
        let h = body_highlights(line, pal);
        assert_eq!(h.len(), 3);
        assert_eq!(h[0].0, 0..2);
        assert_eq!(h[1].0, 2..16);
        assert_eq!(h[2].0, 16..line.len());
    }
}
