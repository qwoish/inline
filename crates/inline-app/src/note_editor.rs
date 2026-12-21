//! A note is one page you write on: its Markdown shows formatted as you
//! type, bold bold and italic italic, with the marks still there so the file stays plain and
//! nothing is hidden. List, heading and quote marks are faint; the marks around a word take
//! that word's look, as gpui-component keeps only the outer style inside a line. gpui-component's editor does the highlighting with tree-sitter; this
//! gives it the Markdown grammar (only that one, not the 28 its own switch would bring) and
//! colours from Inline's palette.

use std::sync::{Arc, Once};

use gpui::{App, Hsla, Rgba};
use gpui_component::highlighter::{HighlightTheme, LanguageConfig, LanguageRegistry};
use inline_ui::theme::{Palette, ThemeMode};

/// The language name the note editor asks for.
pub const MARKDOWN: &str = "markdown";

/// Headings, list marks, quotes and code blocks.
const BLOCK: &str = r#"
(atx_heading (inline) @title)
(setext_heading (paragraph) @title)
[
  (atx_h1_marker) (atx_h2_marker) (atx_h3_marker)
  (atx_h4_marker) (atx_h5_marker) (atx_h6_marker)
  (setext_h1_underline) (setext_h2_underline)
  (block_quote_marker) (block_continuation)
] @punctuation.special
[
  (list_marker_plus) (list_marker_minus) (list_marker_star)
  (list_marker_dot) (list_marker_parenthesis) (thematic_break)
] @punctuation.list_marker
[(fenced_code_block) (indented_code_block)] @text.literal
(fenced_code_block_delimiter) @punctuation.delimiter
"#;

/// The words inside a line go to the inline grammar.
const BLOCK_INJECTIONS: &str =
    r#"((inline) @injection.content (#set! injection.language "markdown_inline"))"#;

/// Bold, italic, code and links, and their marks.
const INLINE: &str = r#"
(emphasis) @emphasis
(strong_emphasis) @emphasis.strong
(code_span) @text.literal
[(emphasis_delimiter) (code_span_delimiter)] @punctuation.delimiter
[(link_destination) (uri_autolink)] @link_uri
[(link_label) (link_text) (image_description)] @link_text
(backslash_escape) @string.escape
"#;

/// Gives the editor the Markdown grammar, once.
pub fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let registry = LanguageRegistry::singleton();
        registry.register(
            "markdown_inline",
            &LanguageConfig::new(
                "markdown_inline",
                tree_sitter::Language::new(tree_sitter_md::INLINE_LANGUAGE),
                vec![],
                INLINE,
                "",
                "",
            ),
        );
        registry.register(
            MARKDOWN,
            &LanguageConfig::new(
                MARKDOWN,
                tree_sitter::Language::new(tree_sitter_md::LANGUAGE),
                vec!["markdown_inline".into()],
                BLOCK,
                BLOCK_INJECTIONS,
                "",
            ),
        );
    });
}

fn hex(c: Hsla) -> String {
    let c = Rgba::from(c);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}{:02x}",
        byte(c.r),
        byte(c.g),
        byte(c.b),
        byte(c.a)
    )
}

/// The note editor's colours: the page's own ground and ink, strong words in the text
/// colour, and every Markdown mark faint.
///
/// Each style that changes the font also changes the colour, if only by a hair: GPUI 0.2.2
/// joins a run to the one before it, keeping that one's font, when their colours match, so
/// bold beside plain words, or italic beside bold, would otherwise not show. The editor's own
/// words are `ink` (the page sets it), so these all differ from it and from each other.
pub fn highlight_theme(pal: Palette) -> Option<Arc<HighlightTheme>> {
    let faint = hex(pal.muted.opacity(0.55));
    let strong = hex(pal.text);
    let leaning = hex(pal.text.opacity(0.98));
    let heading = hex(pal.text.opacity(0.99));
    let clear = hex(pal.paper.opacity(0.0));
    let json = serde_json::json!({
        "name": theme_name(pal),
        "appearance": if pal.mode == ThemeMode::Night { "dark" } else { "light" },
        "style": {
            "editor.background": clear,
            "editor.foreground": hex(pal.ink),
            "editor.active_line.background": clear,
            "editor.line_number": clear,
            "editor.active_line_number": clear,
            "syntax": {
                "title": { "color": heading, "font_weight": 600 },
                "emphasis": { "color": leaning, "font_style": "italic" },
                "emphasis.strong": { "color": strong, "font_weight": 600 },
                "punctuation.delimiter": { "color": faint },
                "punctuation.special": { "color": faint },
                "punctuation.list_marker": { "color": hex(pal.muted) },
                "text.literal": { "color": hex(pal.muted) },
                "link_text": { "color": strong },
                "link_uri": { "color": faint },
                "string.escape": { "color": faint }
            }
        }
    });
    serde_json::from_value::<HighlightTheme>(json)
        .ok()
        .map(Arc::new)
}

fn theme_name(pal: Palette) -> &'static str {
    match pal.mode {
        ThemeMode::Night => "Inline Night",
        ThemeMode::Day => "Inline Day",
    }
}

/// Puts the note editor's colours on gpui-component's theme, unless they're there already.
/// gpui-component puts its own back when its theme changes, so the note page asks each time
/// it draws.
pub fn apply(pal: Palette, cx: &mut App) {
    register();
    if gpui_component::Theme::global(cx).highlight_theme.name == theme_name(pal) {
        return;
    }
    if let Some(t) = highlight_theme(pal) {
        gpui_component::Theme::global_mut(cx).highlight_theme = t;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_colours_read_in_both_themes() {
        for pal in [Palette::night(), Palette::day()] {
            let t = highlight_theme(pal).expect("the theme should read");
            assert!(t.style.syntax.emphasis_strong.is_some());
            assert!(t.style.syntax.punctuation_delimiter.is_some());
        }
    }

    #[test]
    fn bold_reads_bold_and_its_marks_faint() {
        use gpui_component::highlighter::SyntaxHighlighter;
        register();
        let text = "Try **one** light, then *maybe* a rim.\n";
        let mut h = SyntaxHighlighter::new(MARKDOWN);
        h.update(None, &gpui_component::Rope::from(text));
        let theme = highlight_theme(Palette::night()).expect("theme");
        let styles = h.styles(&(0..text.len()), &theme);
        let bold = styles
            .iter()
            .find(|(r, _)| text[r.clone()].contains("one"))
            .map(|(_, s)| s.font_weight);
        assert_eq!(bold, Some(Some(gpui::FontWeight::SEMIBOLD)), "{styles:?}");
    }

    #[test]
    fn it_highlights_after_an_edit_as_the_editor_sends_it() {
        use gpui_component::highlighter::SyntaxHighlighter;
        register();
        let text = "Try **one** light.\n- Under 60\n";
        let mut h = SyntaxHighlighter::new(MARKDOWN);
        h.update(None, &gpui_component::Rope::from(""));
        let rows = text.lines().count();
        h.update(
            Some(tree_sitter::InputEdit {
                start_byte: 0,
                old_end_byte: 0,
                new_end_byte: text.len(),
                start_position: tree_sitter::Point::new(0, 0),
                old_end_position: tree_sitter::Point::new(0, 0),
                new_end_position: tree_sitter::Point::new(rows, 0),
            }),
            &gpui_component::Rope::from(text),
        );
        let theme = highlight_theme(Palette::night()).expect("theme");
        let line = 0..("Try **one** light.\n".len());
        let styles = h.styles(&line, &theme);
        assert!(
            styles.iter().any(|(_, s)| s.font_weight.is_some()),
            "{styles:?}"
        );
    }

    #[test]
    fn the_grammar_and_its_queries_load() {
        register();
        let lang = LanguageRegistry::singleton()
            .language(MARKDOWN)
            .expect("markdown should be registered");
        let ts = tree_sitter::Language::new(tree_sitter_md::LANGUAGE);
        assert!(tree_sitter::Query::new(&ts, &lang.highlights).is_ok());
        let inline = tree_sitter::Language::new(tree_sitter_md::INLINE_LANGUAGE);
        assert!(tree_sitter::Query::new(&inline, INLINE).is_ok());
        assert!(tree_sitter::Query::new(&ts, BLOCK_INJECTIONS).is_ok());
    }
}
