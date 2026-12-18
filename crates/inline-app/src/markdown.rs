//! Notes are Markdown on disk. This reads enough of it to show a note formatted, and works
//! out what the writing bar changes in the text. Anything it doesn't know stays as written.

use std::ops::Range;

/// A run of text that looks one way.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    /// 1 is a title, 2 and up a heading.
    Heading(u8),
    Text,
    /// A list item, with its number when it has one, and how far in it sits.
    Item(Option<String>, usize),
    Quote,
    /// Kept exactly as it is, ready to copy.
    Prompt,
    Rule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    pub spans: Vec<Span>,
    /// The last line it comes from, counted from 0, so a click can put the cursor there.
    pub line: usize,
}

impl Block {
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
}

/// A line's list marker: its number when it has one, how far in, and where its text starts.
fn item(line: &str) -> Option<(Option<String>, usize, usize)> {
    let trimmed = line.trim_start();
    let pad = line.len() - trimmed.len();
    let depth = line[..pad].chars().map(|c| if c == '\t' { 2 } else { 1 });
    let depth = depth.sum::<usize>() / 2;
    if let Some(rest) = trimmed.strip_prefix(['-', '*', '+'])
        && rest.starts_with(' ')
    {
        return Some((None, depth, pad + 2));
    }
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &trimmed[digits..];
    if (1..=4).contains(&digits) && (rest.starts_with(". ") || rest.starts_with(") ")) {
        return Some((Some(trimmed[..digits].to_string()), depth, pad + digits + 2));
    }
    None
}

/// How many `#` start a heading line, and where its text starts.
fn heading(line: &str) -> Option<(u8, usize)> {
    let n = line.bytes().take_while(|b| *b == b'#').count();
    ((1..=6).contains(&n) && line[n..].starts_with(' ')).then(|| (n as u8, n + 1))
}

pub fn parse(text: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    // Lines of text that follow on from each other are one block.
    let mut open: Option<(BlockKind, Vec<&str>, usize)> = None;
    let close = |open: &mut Option<(BlockKind, Vec<&str>, usize)>, out: &mut Vec<Block>| {
        if let Some((kind, lines, line)) = open.take() {
            out.push(Block {
                kind,
                spans: spans(&lines.join("\n")),
                line,
            });
        }
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim_start().starts_with("```") {
            close(&mut open, &mut out);
            let start = i + 1;
            let mut end = start;
            while end < lines.len() && !lines[end].trim_start().starts_with("```") {
                end += 1;
            }
            out.push(Block {
                kind: BlockKind::Prompt,
                spans: vec![Span {
                    text: lines[start..end].join("\n"),
                    ..Default::default()
                }],
                line: end.saturating_sub(1).max(i),
            });
            i = end + 1;
            continue;
        }
        let single = |kind, rest: &str| Block {
            kind,
            spans: spans(rest),
            line: i,
        };
        if line.trim().is_empty() {
            close(&mut open, &mut out);
        } else if let Some((n, at)) = heading(line) {
            close(&mut open, &mut out);
            out.push(single(BlockKind::Heading(n), line[at..].trim()));
        } else if matches!(line.trim(), "---" | "***" | "___") {
            close(&mut open, &mut out);
            out.push(single(BlockKind::Rule, ""));
        } else if let Some((number, depth, at)) = item(line) {
            close(&mut open, &mut out);
            out.push(single(BlockKind::Item(number, depth), &line[at..]));
        } else if let Some(rest) = line.strip_prefix('>') {
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            match &mut open {
                Some((BlockKind::Quote, lines, at)) => {
                    lines.push(rest);
                    *at = i;
                }
                _ => {
                    close(&mut open, &mut out);
                    open = Some((BlockKind::Quote, vec![rest], i));
                }
            }
        } else {
            match &mut open {
                Some((BlockKind::Text, lines, at)) => {
                    lines.push(line);
                    *at = i;
                }
                _ => {
                    close(&mut open, &mut out);
                    open = Some((BlockKind::Text, vec![line], i));
                }
            }
        }
        i += 1;
    }
    close(&mut open, &mut out);
    out
}

/// Bold, italic, code and links in some text. A mark with no partner is just a character.
pub fn spans(text: &str) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    styled(text, &Span::default(), &mut out);
    out
}

fn styled(text: &str, as_is: &Span, out: &mut Vec<Span>) {
    let mut plain = 0;
    let mut i = 0;
    let push = |t: &str, like: &Span, out: &mut Vec<Span>| {
        if !t.is_empty() {
            out.push(Span {
                text: t.to_string(),
                ..like.clone()
            });
        }
    };
    while i < text.len() {
        let rest = &text[i..];
        // What starts here: where its inside is, where it ends, and how it looks.
        let mut like = as_is.clone();
        let found = if let Some(r) = rest.strip_prefix('`') {
            r.find('`').filter(|n| *n > 0).map(|n| {
                like.code = true;
                (1..1 + n, n + 2)
            })
        } else if rest.starts_with("**") || rest.starts_with("__") {
            closing(text, i, &rest[..2]).map(|n| {
                like.bold = true;
                (2..n, n + 2)
            })
        } else if rest.starts_with('*') || rest.starts_with('_') {
            closing(text, i, &rest[..1]).map(|n| {
                like.italic = true;
                (1..n, n + 1)
            })
        } else if rest.starts_with('[') {
            link(rest).map(|(label, url, end)| {
                like.link = Some(url);
                (label, end)
            })
        } else if rest.starts_with("https://") || rest.starts_with("http://") {
            let end = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"'))
                .unwrap_or(rest.len());
            let url = rest[..end].trim_end_matches(['.', ',', ')', ';', ':', '!', '?']);
            like.link = Some(url.to_string());
            (url.len() > 8).then_some((0..url.len(), url.len()))
        } else {
            None
        };
        match found {
            Some((inside, end)) => {
                push(&text[plain..i], as_is, out);
                let inner = &rest[inside];
                if like.code || like.link.is_some() {
                    push(inner, &like, out);
                } else {
                    styled(inner, &like, out);
                }
                i += end;
                plain = i;
            }
            None => i += rest.chars().next().map_or(1, char::len_utf8),
        }
    }
    push(&text[plain..], as_is, out);
}

/// Where the mark opened at `at` closes, counted from `at`. Marks inside words, such as
/// `snake_case`, and ones beside a space don't count.
fn closing(text: &str, at: usize, mark: &str) -> Option<usize> {
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let rest = &text[at..];
    let inside = &rest[mark.len()..];
    if word(text[..at].chars().next_back())
        || inside.chars().next().is_none_or(char::is_whitespace)
        || inside.starts_with(mark.chars().next()?)
    {
        return None;
    }
    let mut from = mark.len();
    while let Some(n) = rest[from..].find(mark) {
        let end = from + n;
        let before = rest[..end].chars().next_back();
        let after = rest[end + mark.len()..].chars().next();
        // `*` inside `**bold**` isn't the end of an italic.
        let doubled = mark.len() == 1 && after == mark.chars().next();
        if end > mark.len() && !before.is_some_and(char::is_whitespace) && !word(after) && !doubled
        {
            return Some(end);
        }
        from = end + mark.len() + usize::from(doubled);
        if rest[..end].contains("\n\n") || from > rest.len() {
            return None;
        }
    }
    None
}

/// `[label](https://…)` at the start of `rest`: the label's place, the address, the end.
fn link(rest: &str) -> Option<(Range<usize>, String, usize)> {
    let label = rest.find("](")?;
    let from = label + 2;
    let end = from + rest[from..].find(')')?;
    let url = &rest[from..end];
    let fine = (url.starts_with("https://") || url.starts_with("http://"))
        && !url.contains(char::is_whitespace)
        && !rest[1..label].contains('\n');
    (fine && label > 1).then(|| (1..label, url.to_string(), end + 1))
}

/// What a button on the writing bar does to the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pen {
    Title,
    Heading,
    Text,
    Bold,
    Italic,
    Bullets,
    Numbers,
    Quote,
    Prompt,
}

/// A change to make: what to replace, what with, and where the cursor goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub range: Range<usize>,
    pub text: String,
    pub cursor: usize,
}

/// The whole lines a selection touches.
fn whole_lines(text: &str, sel: &Range<usize>) -> Range<usize> {
    let start = text[..sel.start].rfind('\n').map_or(0, |i| i + 1);
    let end = text[sel.end..]
        .find('\n')
        .map_or(text.len(), |i| sel.end + i);
    start..end
}

fn word_at(text: &str, at: usize) -> Range<usize> {
    let inside = |c: char| c.is_alphanumeric() || matches!(c, '\'' | '-');
    let start = text[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| inside(*c))
        .last()
        .map_or(at, |(i, _)| i);
    let end = text[at..]
        .char_indices()
        .find(|(_, c)| !inside(*c))
        .map_or(text.len(), |(i, _)| at + i);
    start..end
}

/// Whether the cursor is at the end of bold or italic words, just inside the closing mark.
/// Pressing Ctrl+B there ends the bold, so you can keep typing.
fn closes(text: &str, at: usize, mark: &str) -> bool {
    let line = text[..at].rsplit('\n').next().unwrap_or_default();
    let rest = &text[at..];
    let (before, after) = if mark.len() == 1 {
        (
            line.replace("**", ""),
            rest.starts_with("***") || (rest.starts_with('*') && !rest.starts_with("**")),
        )
    } else {
        (line.to_string(), rest.starts_with(mark))
    };
    after && before.matches(mark).count() % 2 == 1 && !line.ends_with(mark)
}

/// Applies a button to the selection, or undoes it when it's on already.
pub fn pen(text: &str, sel: Range<usize>, pen: Pen) -> Change {
    let around = |mark: &str| {
        if sel.is_empty() && closes(text, sel.start, mark) {
            return Change {
                range: sel.clone(),
                text: String::new(),
                cursor: sel.start + mark.len(),
            };
        }
        let range = if sel.is_empty() {
            word_at(text, sel.start)
        } else {
            // Marks go next to the words, not next to spaces.
            let t = &text[sel.clone()];
            let start = sel.start + (t.len() - t.trim_start().len());
            start..(start + t.trim().len()).max(start)
        };
        let m = mark.len();
        let t = &text[range.clone()];
        let outside = text[..range.start].ends_with(mark) && text[range.end..].starts_with(mark);
        // One `*` beside a `**` is bold's own mark.
        let bold = m == 1 && text[..range.start].ends_with("**");
        if outside && !bold {
            return Change {
                range: range.start - m..range.end + m,
                text: t.to_string(),
                cursor: range.end - m,
            };
        }
        if t.len() >= m * 2
            && t.starts_with(mark)
            && t.ends_with(mark)
            && !(m == 1 && t.starts_with("**"))
        {
            let bare = &t[m..t.len() - m];
            return Change {
                cursor: range.start + bare.len(),
                text: bare.to_string(),
                range,
            };
        }
        Change {
            cursor: if t.is_empty() {
                range.start + m
            } else {
                range.end + m * 2
            },
            text: format!("{mark}{t}{mark}"),
            range,
        }
    };
    let lines = || {
        let range = whole_lines(text, &sel);
        (range.clone(), &text[range])
    };
    let rewrite = |range: Range<usize>, new: String| Change {
        cursor: range.start + new.len(),
        range,
        text: new,
    };
    match pen {
        Pen::Bold => around("**"),
        Pen::Italic => around("*"),
        Pen::Title | Pen::Heading | Pen::Text => {
            let (range, old) = lines();
            let mark = match pen {
                Pen::Title => "# ",
                Pen::Heading => "## ",
                _ => "",
            };
            let new: Vec<String> = old
                .split('\n')
                .map(|l| format!("{mark}{}", bare(l)))
                .collect();
            rewrite(range, new.join("\n"))
        }
        Pen::Bullets | Pen::Numbers | Pen::Quote => {
            let (range, old) = lines();
            let is = |l: &str| match pen {
                Pen::Bullets => matches!(item(l), Some((None, _, _))),
                Pen::Numbers => matches!(item(l), Some((Some(_), _, _))),
                _ => l.starts_with('>'),
            };
            let written = || old.split('\n').filter(|l| !l.trim().is_empty());
            let on = written().next().is_some() && written().all(is);
            let mut n = 0;
            let new: Vec<String> = old
                .split('\n')
                .map(|l| {
                    if l.trim().is_empty() && old.contains('\n') {
                        return l.to_string();
                    }
                    if on {
                        return bare(l).to_string();
                    }
                    n += 1;
                    match pen {
                        Pen::Bullets => format!("- {}", bare(l)),
                        Pen::Numbers => format!("{n}. {}", bare(l)),
                        _ => format!("> {}", bare(l)),
                    }
                })
                .collect();
            rewrite(range, new.join("\n"))
        }
        Pen::Prompt => {
            let (range, old) = lines();
            let before = if range.start == 0 { "" } else { "\n" };
            let new = format!("{before}```\n{old}\n```");
            Change {
                cursor: range.start + new.len() - 4,
                range,
                text: new,
            }
        }
    }
}

/// A line without its heading, list or quote mark.
fn bare(line: &str) -> &str {
    if let Some((_, at)) = heading(line) {
        &line[at..]
    } else if let Some((_, _, at)) = item(line) {
        &line[at..]
    } else if let Some(rest) = line.strip_prefix('>') {
        rest.strip_prefix(' ').unwrap_or(rest)
    } else {
        line
    }
}

/// Byte places and the UTF-16 ones the text field speaks in.
pub fn to_utf16(text: &str, at: usize) -> usize {
    text[..at].encode_utf16().count()
}

pub fn from_utf16(text: &str, at: usize) -> usize {
    let mut units = 0;
    for (i, c) in text.char_indices() {
        if units >= at {
            return i;
        }
        units += c.len_utf16();
    }
    text.len()
}

/// The line and the character in it at a byte place.
pub fn spot(text: &str, at: usize) -> (u32, u32) {
    let before = &text[..at];
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    (
        before.matches('\n').count() as u32,
        before[start..].chars().count() as u32,
    )
}

/// Which of Title, Heading and Text the line at `at` is.
pub fn style_at(text: &str, at: usize) -> Pen {
    let line = &text[whole_lines(text, &(at..at))];
    match heading(line) {
        Some((1, _)) => Pen::Title,
        Some(_) => Pen::Heading,
        None => Pen::Text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(text: &str) -> Vec<String> {
        spans(text)
            .into_iter()
            .map(|s| {
                let mut tags = String::new();
                for (on, tag) in [(s.bold, "b"), (s.italic, "i"), (s.code, "c")] {
                    if on {
                        tags.push_str(tag);
                    }
                }
                if let Some(u) = s.link {
                    tags = format!("{tags}→{u}");
                }
                format!("{}|{tags}", s.text)
            })
            .collect()
    }

    #[test]
    fn marks_become_looks_and_strays_stay() {
        assert_eq!(look("a **b** c"), ["a |", "b|b", " c|"]);
        assert_eq!(look("**a *b* c**"), ["a |b", "b|bi", " c|b"]);
        assert_eq!(
            look("say *this* and `that`"),
            ["say |", "this|i", " and |", "that|c"]
        );
        assert_eq!(
            look("snake_case_name 2 * 3 * 4"),
            ["snake_case_name 2 * 3 * 4|"]
        );
        assert_eq!(look("**not closed"), ["**not closed|"]);
        assert_eq!(
            look("[Inline](https://a.dev/x) ok"),
            ["Inline|→https://a.dev/x", " ok|"]
        );
        assert_eq!(
            look("see https://a.dev/x."),
            ["see |", "https://a.dev/x|→https://a.dev/x", ".|"]
        );
        assert_eq!(look("[x](file:///c)"), ["[x](file:///c)|"]);
        assert_eq!(look("日本 **語** é"), ["日本 |", "語|b", " é|"]);
    }

    #[test]
    fn blocks_keep_their_lines() {
        let text = "# Title\n\nOne\ntwo\n\n- a\n  - b\n3. c\n> said\n> so\n\n```\nx **y**\n\nz\n```\n---\nend";
        let got: Vec<(BlockKind, String, usize)> = parse(text)
            .into_iter()
            .map(|b| (b.kind.clone(), b.text(), b.line))
            .collect();
        assert_eq!(
            got,
            [
                (BlockKind::Heading(1), "Title".into(), 0),
                (BlockKind::Text, "One\ntwo".into(), 3),
                (BlockKind::Item(None, 0), "a".into(), 5),
                (BlockKind::Item(None, 1), "b".into(), 6),
                (BlockKind::Item(Some("3".into()), 0), "c".into(), 7),
                (BlockKind::Quote, "said\nso".into(), 9),
                (BlockKind::Prompt, "x **y**\n\nz".into(), 14),
                (BlockKind::Rule, "".into(), 16),
                (BlockKind::Text, "end".into(), 17),
            ]
        );
        assert_eq!(parse("```\nnever closed")[0].text(), "never closed");
        assert!(parse("").is_empty());
    }

    fn press(text: &str, sel: Range<usize>, p: Pen) -> String {
        let c = pen(text, sel, p);
        let mut t = text.to_string();
        t.replace_range(c.range, &c.text);
        assert!(t.is_char_boundary(c.cursor), "{t:?} at {}", c.cursor);
        t
    }

    /// Whatever a note holds, reading it and pressing the bar's buttons anywhere in it must
    /// never stop Inline.
    #[test]
    fn awkward_text_never_breaks_it() {
        const BITS: [&str; 24] = [
            "*",
            "**",
            "***",
            "`",
            "```",
            "\n",
            "\n\n",
            "#",
            "# ",
            "> ",
            "- ",
            "1. ",
            "99999. ",
            "[",
            "](",
            ")",
            "http://",
            "https://a.b",
            "日本",
            "😀",
            "é",
            " ",
            "word",
            "\t",
        ];
        let pens = [
            Pen::Title,
            Pen::Heading,
            Pen::Text,
            Pen::Bold,
            Pen::Italic,
            Pen::Bullets,
            Pen::Numbers,
            Pen::Quote,
            Pen::Prompt,
        ];
        let mut seed = 7_u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % n
        };
        for _ in 0..4000 {
            let text: String = (0..next(9)).map(|_| BITS[next(BITS.len())]).collect();
            for block in parse(&text) {
                let _ = block.text();
            }
            let _ = spans(&text);
            let mut places: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
            places.push(text.len());
            let (a, b) = (places[next(places.len())], places[next(places.len())]);
            let sel = a.min(b)..a.max(b);
            let _ = (style_at(&text, a), spot(&text, a));
            assert_eq!(from_utf16(&text, to_utf16(&text, a)), a, "{text:?}");
            for sel in [sel, a..a] {
                press(&text, sel, pens[next(pens.len())]);
            }
        }
    }

    #[test]
    fn the_bar_writes_markdown_and_takes_it_back() {
        assert_eq!(press("a word here", 3..3, Pen::Bold), "a **word** here");
        assert_eq!(press("a **word** here", 5..5, Pen::Bold), "a word here");
        assert_eq!(press("a word here", 1..7, Pen::Italic), "a *word* here");
        assert_eq!(press("a **word** x", 5..5, Pen::Italic), "a ***word*** x");
        // At the end of bold words it steps past the mark, so what you type next is plain.
        let end = pen("a **big coat**", 12..12, Pen::Bold);
        assert_eq!((end.range, end.text.as_str(), end.cursor), (12..12, "", 14));
        assert_eq!(pen("**a *b***", 6..6, Pen::Italic).cursor, 7);
        assert_eq!(press("a **** b", 4..4, Pen::Bold), "a  b");
        assert_eq!(press("", 0..0, Pen::Bold), "****");
        assert_eq!(press("one\ntwo", 0..7, Pen::Bullets), "- one\n- two");
        assert_eq!(press("- one\n- two", 0..11, Pen::Bullets), "one\ntwo");
        assert_eq!(
            press("- one\n\n- two", 0..12, Pen::Numbers),
            "1. one\n\n2. two"
        );
        assert_eq!(press("# one", 2..2, Pen::Heading), "## one");
        assert_eq!(press("# one", 2..2, Pen::Text), "one");
        assert_eq!(press("x\nsay", 3..3, Pen::Quote), "x\n> say");
        assert_eq!(press("x\nsay", 3..3, Pen::Prompt), "x\n\n```\nsay\n```");
        assert_eq!(press("日本", 3..3, Pen::Bold), "**日本**");
        assert_eq!(to_utf16("a😀b", 5), 3);
        assert_eq!(from_utf16("a😀b", 3), 5);
        assert_eq!(spot("a\n日b", 5), (1, 1));
        assert_eq!(style_at("# a\nb", 1), Pen::Title);
        assert_eq!(style_at("# a\nb", 5), Pen::Text);
    }
}
