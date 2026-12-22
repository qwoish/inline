//! A note is one page you write on: its Markdown shows formatted as you
//! type, bold bold and italic italic. The marks stay in the text, so the file stays plain;
//! `marks` finds them so the page can hide them, which it does unless you ask to see them. List, heading and quote marks are faint; the marks around a word take
//! that word's look, as gpui-component keeps only the outer style inside a line. gpui-component's editor does the highlighting with tree-sitter; this
//! gives it the Markdown grammar (only that one, not the 28 its own switch would bring) and
//! colours from Inline's palette.

use std::ops::Range;
use std::sync::{Arc, Once};

use gpui::{App, Hsla, Rgba, SharedString};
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

/// The fonts a mark is written in while marks are hidden (inline-ui's assets): one with no
/// width and nothing drawn, one that draws a list's mark as a dot and a quote's as a bar.
const HIDDEN: &str = "Inline Hidden";
const DRAWN: &str = "Inline Marks";

/// Where Markdown's marks are in `text`, in order, and the font that hides or draws each.
/// Only what the editor also shows as formatted: a lone `*` stays, and so does what has no
/// look of its own here, such as a struck-out word or a table's bars.
pub fn marks(text: &str) -> Vec<(Range<usize>, SharedString)> {
    let mut parser = tree_sitter::Parser::new();
    let block = tree_sitter::Language::new(tree_sitter_md::LANGUAGE);
    let inline = tree_sitter::Language::new(tree_sitter_md::INLINE_LANGUAGE);
    // The grammar wants every line ended.
    let ended = format!("{text}\n");
    let mut found: Vec<(Range<usize>, &'static str)> = Vec::new();
    let mut lines = Vec::new();
    if parser.set_language(&block).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(&ended, None) else {
        return Vec::new();
    };
    each(tree.root_node(), &mut |n| {
        let at = n.byte_range();
        let spaces = |from: usize| {
            ended[from..]
                .bytes()
                .take_while(|b| matches!(b, b' ' | b'\t'))
                .count()
        };
        match n.kind() {
            "inline" => lines.push(n.range()),
            k if k.starts_with("atx_h") && k.ends_with("_marker") => {
                found.push((at.start..at.end + spaces(at.end), HIDDEN));
            }
            "fenced_code_block_delimiter" | "info_string" => found.push((at, HIDDEN)),
            "list_marker_minus" | "list_marker_star" | "list_marker_plus" => {
                let mark = at.start + spaces(at.start);
                found.push((mark..mark + 1, DRAWN));
            }
            "block_quote_marker" | "block_continuation" => {
                for (i, _) in ended[at.clone()].match_indices('>') {
                    found.push((at.start + i..at.start + i + 1, DRAWN));
                }
            }
            _ => {}
        }
    });
    if parser.set_language(&inline).is_ok() {
        for line in lines {
            if parser.set_included_ranges(&[line]).is_err() {
                continue;
            }
            let Some(tree) = parser.parse(&ended, None) else {
                continue;
            };
            each(tree.root_node(), &mut |n| {
                let at = n.byte_range();
                match n.kind() {
                    "emphasis_delimiter" | "code_span_delimiter" => {
                        if n.parent().is_none_or(|p| p.kind() != "strikethrough") {
                            found.push((at, HIDDEN));
                        }
                    }
                    "backslash_escape" => found.push((at.start..at.start + 1, HIDDEN)),
                    "inline_link" | "image" => {
                        let words = (0..n.child_count())
                            .filter_map(|i| n.child(i))
                            .find(|c| matches!(c.kind(), "link_text" | "image_description"));
                        // With no words of its own the address is all there is to read.
                        if let Some(w) = words.map(|w| w.byte_range()).filter(|w| !w.is_empty()) {
                            found.push((at.start..w.start, HIDDEN));
                            found.push((w.end..at.end, HIDDEN));
                        }
                    }
                    _ => {}
                }
            });
        }
    }
    found.sort_by_key(|(r, _)| (r.start, r.end));
    let mut done = 0;
    let mut out = Vec::with_capacity(found.len());
    for (r, font) in found {
        // A mark inside one already hidden, such as `_` in a link's address.
        let r = r.start.max(done)..r.end.min(text.len());
        if r.is_empty() {
            continue;
        }
        done = r.end;
        // A line's end stays: only what's written on it is hidden.
        let mut from = r.start;
        for part in text[r].split_inclusive('\n') {
            let shown = part.trim_end_matches(['\n', '\r']).len();
            if shown > 0 {
                out.push((from..from + shown, SharedString::from(font)));
            }
            from += part.len();
        }
    }
    out
}

/// Every node, parents first.
fn each<'t>(n: tree_sitter::Node<'t>, f: &mut impl FnMut(tree_sitter::Node<'t>)) {
    f(n);
    let mut cursor = n.walk();
    for c in n.children(&mut cursor) {
        each(c, f);
    }
}

/// With its marks hidden, Backspace at the start of a heading, list line or quote takes the
/// space you can't see after the mark. This is what's left of that mark, to go with it.
pub fn left_of_a_mark(before: &str, after: &str) -> Option<Range<usize>> {
    if before.len() != after.len() + 1 {
        return None;
    }
    let at = before
        .bytes()
        .zip(after.bytes())
        .position(|(a, b)| a != b)
        .unwrap_or(after.len());
    if before.as_bytes().get(at) != Some(&b' ') {
        return None;
    }
    let start = before[..at].rfind('\n').map_or(0, |i| i + 1);
    let mark = before[start..at].trim_start();
    let heading = !mark.is_empty() && mark.len() <= 6 && mark.bytes().all(|b| b == b'#');
    (heading || matches!(mark, "-" | "*" | "+" | ">")).then(|| at - mark.len()..at)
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

    /// `text` as it reads with its marks hidden: a dot and a bar where they're drawn.
    fn reads(text: &str) -> String {
        let mut out = String::new();
        let mut at = 0;
        for (r, font) in marks(text) {
            out.push_str(&text[at..r.start]);
            if font == DRAWN {
                out.push(if &text[r.clone()] == ">" {
                    '|'
                } else {
                    '\u{2022}'
                });
            }
            at = r.end;
        }
        out.push_str(&text[at..]);
        out
    }

    #[test]
    fn marks_are_hidden_and_words_stay() {
        for (text, wanted) in [
            ("# Title\n\n## Part two", "Title\n\nPart two"),
            ("Try **one** and *two*, `code`.", "Try one and two, code."),
            ("***both***", "both"),
            (
                "- a **b**\n- c\n  - d",
                "\u{2022} a b\n\u{2022} c\n  \u{2022} d",
            ),
            ("1. one\n2. two", "1. one\n2. two"),
            ("> said *so*\n> twice", "| said so\n| twice"),
            ("See [the page](https://a.b/c_d_e).", "See the page."),
            ("```rust\nlet a = 1 * 2;\n```", "\nlet a = 1 * 2;\n"),
            (
                "2 * 3 * 4, snake_case_name, #45",
                "2 * 3 * 4, snake_case_name, #45",
            ),
            ("a \\* b", "a * b"),
            ("~~old~~", "~~old~~"),
            (
                "Na\u{ef}ve **caf\u{e9}** \u{1f600} *ok*",
                "Na\u{ef}ve caf\u{e9} \u{1f600} ok",
            ),
            ("", ""),
        ] {
            assert_eq!(reads(text), wanted, "{text:?}: {:?}", marks(text));
        }
    }

    #[test]
    fn backspace_takes_the_whole_hidden_mark() {
        assert_eq!(left_of_a_mark("a\n## Part", "a\n##Part"), Some(2..4));
        assert_eq!(left_of_a_mark("- one", "-one"), Some(0..1));
        assert_eq!(left_of_a_mark("one two", "onetwo"), None);
        assert_eq!(left_of_a_mark("a - b", "a -b"), None);
        assert_eq!(left_of_a_mark("## Part", "## Par"), None);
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
