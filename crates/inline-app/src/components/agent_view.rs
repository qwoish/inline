//! Agent view: the line saying when this text is sent, and the sheet showing
//! exactly what agents receive. The bytes are never changed; only their colour is.

use std::ops::Range;

use gpui::{
    App, ClickEvent, HighlightStyle, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    StyledText, Window, div, font,
};

use crate::components::{ClickHandler, Link, LinkTone};
use crate::theme::{self, Palette, TextStyled};

/// `Sent when an agent calls load_profile("ui"). 288 of 900 tokens.  Copy text`
#[derive(IntoElement)]
pub struct AgentLine {
    palette: Palette,
    profile_name: String,
    tokens: usize,
    budget: Option<u64>,
    copied: bool,
    focused: bool,
    intro: Option<String>,
    on_copy: Option<ClickHandler>,
}

impl AgentLine {
    pub fn new(
        palette: Palette,
        profile_name: impl Into<String>,
        tokens: usize,
        budget: Option<u64>,
        copied: bool,
    ) -> Self {
        Self {
            palette,
            profile_name: profile_name.into(),
            tokens,
            budget,
            copied,
            focused: false,
            intro: None,
            on_copy: None,
        }
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Replaces "Sent when an agent calls load_profile(…)." (a project page says when
    /// `start` sends its lines). Ends with a space.
    pub fn intro(mut self, intro: impl Into<String>) -> Self {
        self.intro = Some(intro.into());
        self
    }

    pub fn on_copy(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_copy = Some(Box::new(f));
        self
    }
}

impl RenderOnce for AgentLine {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let intro = if let Some(intro) = self.intro {
            intro
        } else if self.profile_name == "main" {
            "Sent to every agent by start(). ".to_string()
        } else {
            format!(
                "Sent when an agent calls load_profile(\"{}\"). ",
                self.profile_name
            )
        };
        let over = self.budget.is_some_and(|b| self.tokens as u64 > b);
        let numbers = match self.budget {
            Some(b) => format!("{} of {} tokens.", self.tokens, b),
            None => format!("{} tokens.", self.tokens),
        };
        let suffix = if over {
            " Trim it, or move part of it into a child profile."
        } else {
            ""
        };
        let full = format!("{intro}{numbers}{suffix}");
        let mut highlights = Vec::new();
        if over {
            highlights.push((
                intro.len()..intro.len() + numbers.len(),
                HighlightStyle {
                    color: Some(pal.danger),
                    ..Default::default()
                },
            ));
        }
        let mut sentence_font = font(theme::SANS);
        sentence_font.features =
            gpui::FontFeatures(std::sync::Arc::new(vec![("tnum".to_string(), 1)]));

        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(theme::s12())
            .child(
                div()
                    .text_token(theme::BODY)
                    .font(sentence_font)
                    .text_color(pal.muted)
                    .child(StyledText::new(full).with_highlights(highlights)),
            )
            .child(
                Link::new(
                    "agent-copy",
                    if self.copied { "Copied" } else { "Copy text" },
                    LinkTone::Muted,
                    pal,
                )
                .style(theme::BODY_MEDIUM)
                .focused(self.focused)
                .on_click_opt(self.on_copy),
            )
    }
}

/// The exact rendered text, in `code`, on the sheet.
#[derive(IntoElement)]
pub struct AgentSheet {
    palette: Palette,
    text: String,
    danger: Vec<String>,
}

impl AgentSheet {
    pub fn new(palette: Palette, text: impl Into<String>) -> Self {
        Self {
            palette,
            text: text.into(),
            danger: Vec::new(),
        }
    }

    /// Whole lines shown in `danger` (the account check's sentences).
    pub fn danger_lines(mut self, lines: Vec<String>) -> Self {
        self.danger = lines;
        self
    }
}

impl RenderOnce for AgentSheet {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let narrow = theme::layout_width(window) < theme::NARROW_WIDTH;
        let mut lines = div().flex().flex_col();
        for raw in self.text.lines() {
            if raw.is_empty() {
                lines = lines.child(div().h(theme::CODE.line()));
                continue;
            }
            if self.danger.iter().any(|d| d == raw) {
                lines = lines.child(
                    div()
                        .text_token(theme::CODE)
                        .text_color(pal.danger)
                        .child(SharedString::from(raw.to_string())),
                );
                continue;
            }
            let ranges = muted_ranges(raw);
            let highlights = ranges
                .into_iter()
                .map(|r| {
                    (
                        r,
                        HighlightStyle {
                            color: Some(pal.muted),
                            ..Default::default()
                        },
                    )
                })
                .collect::<Vec<_>>();
            lines = lines.child(div().text_token(theme::CODE).text_color(pal.text).child(
                StyledText::new(SharedString::from(raw.to_string())).with_highlights(highlights),
            ));
        }
        div()
            .w_full()
            .px(theme::sheet_pad_x(narrow))
            .py(theme::s24())
            .rounded(theme::r_card())
            .bg(pal.surface)
            .border(theme::hairline(window))
            .border_color(pal.edge)
            .child(lines)
    }
}

/// The parts of a rendered line shown in `muted`: whole heading lines, `- ` markers, and
/// trailing `(get …)` / `(screenshot: get …)` references.
fn muted_ranges(line: &str) -> Vec<Range<usize>> {
    if line.starts_with("# ") || line.starts_with("## ") {
        return std::iter::once(0..line.len()).collect();
    }
    let Some(rest) = line.strip_prefix("- ") else {
        return Vec::new();
    };
    let mut out: Vec<Range<usize>> = std::iter::once(0..2).collect();
    if !rest.is_empty()
        && let Some(start) = trailing_ref_start(line)
    {
        out.push(start..line.len());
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
    fn headings_are_muted_whole() {
        assert_eq!(muted_ranges("## References (fetch with get)"), vec![0..30]);
        assert_eq!(muted_ranges("# UI"), vec![0..4]);
    }

    #[test]
    fn bullets_mute_marker_and_reference_only() {
        let line = "- No tall pills (screenshot: get 01ARZ3NDEKTSV4RRFFQ69G5FAV)";
        assert_eq!(muted_ranges(line), vec![0..2, 16..line.len()]);
        assert_eq!(muted_ranges("- Plain rule"), vec![0..2]);
        assert!(muted_ranges("Building any interface.").is_empty());
    }
}
