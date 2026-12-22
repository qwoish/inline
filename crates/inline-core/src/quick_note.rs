//! The Quick note's text. While you write, a screenshot stands where you were as its name in
//! quotes, `"image.png"`. In the note's file the words stay as you typed them, and each
//! picture follows on a line of its own at the end, `![image.png](<note>/<file>)`, so Notes
//! shows it. Copied, a name becomes the file's place on this PC, which an agent here can open.

use std::path::Path;

/// What's written, with the pictures it names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuickText {
    pub text: String,
    /// A picture's name in the text, and its file from the notes folder.
    pub pictures: Vec<(String, String)>,
}

/// The name and file of a line that's a picture of ours, and nothing else.
fn picture_line(line: &str) -> Option<(String, String)> {
    let (name, file) = line.trim().strip_prefix("![")?.split_once("](")?;
    let file = file.strip_suffix(')')?;
    let number = name.strip_prefix("image")?.strip_suffix(".png")?;
    let ours = number.chars().all(|c| c.is_ascii_digit()) && !file.is_empty();
    ours.then(|| (name.to_string(), file.to_string()))
}

impl QuickText {
    pub fn parse(body: &str) -> Self {
        let mut pictures = Vec::new();
        let mut lines = Vec::new();
        for line in body.lines() {
            match picture_line(line) {
                Some(p) => pictures.push(p),
                None => lines.push(line),
            }
        }
        Self {
            text: lines.join("\n").trim_end().to_string(),
            pictures,
        }
    }

    /// The note's file: the words, then the pictures they still name.
    pub fn body(&self) -> String {
        let mut out = self.text.trim_end().to_string();
        let named: Vec<String> = self
            .pictures
            .iter()
            .filter(|(name, _)| self.text.contains(&quoted(name)))
            .map(|(name, file)| format!("![{name}]({file})"))
            .collect();
        if !named.is_empty() {
            out.push_str("\n\n");
            out.push_str(&named.join("\n"));
        }
        crate::note_text_as_saved(&out)
    }

    /// What the next picture is called: `image.png`, then `image2.png`.
    pub fn next_name(&self) -> String {
        let last = self
            .pictures
            .iter()
            .filter_map(|(n, _)| n.strip_prefix("image")?.strip_suffix(".png"))
            .map(|n| n.parse::<u32>().unwrap_or(1))
            .max();
        match last {
            None => "image.png".into(),
            Some(n) => format!("image{}.png", n + 1),
        }
    }

    /// The text to paste somewhere else: each picture as its place on this PC.
    pub fn to_copy(&self, notes_folder: &Path) -> String {
        let mut out = self.text.trim_end().to_string();
        for (name, file) in &self.pictures {
            let place = notes_folder.join(file.replace('/', std::path::MAIN_SEPARATOR_STR));
            out = out.replace(&quoted(name), &quoted(&place.display().to_string()));
        }
        out
    }
}

fn quoted(name: &str) -> String {
    format!("\"{name}\"")
}

/// A picture's name to put after `before`, with a space on each side where it needs one.
pub fn picture_words(name: &str, before: Option<char>, after: Option<char>) -> String {
    let lead = before.is_some_and(|c| !c.is_whitespace());
    let trail = after.is_none_or(|c| !c.is_whitespace());
    format!(
        "{}{}{}",
        if lead { " " } else { "" },
        quoted(name),
        if trail { " " } else { "" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two() -> QuickText {
        QuickText {
            text: "I dont like this text here \"image.png\" or how this curves \"image2.png\""
                .into(),
            pictures: vec![
                ("image.png".into(), "a/1.png".into()),
                ("image2.png".into(), "a/2.png".into()),
            ],
        }
    }

    #[test]
    fn it_comes_back_as_it_was_written() {
        let q = two();
        let body = q.body();
        assert!(body.ends_with("\n\n![image.png](a/1.png)\n![image2.png](a/2.png)\n"));
        assert_eq!(QuickText::parse(&body), q);
        assert_eq!(QuickText::parse("").body(), "");
        // A picture someone put in the note some other way stays in the words.
        let other = "one\n![](a/3.png)\ntwo";
        assert_eq!(QuickText::parse(other).text, other);
    }

    #[test]
    fn a_picture_you_deleted_leaves_the_file_and_its_name_isnt_used_again() {
        let mut q = two();
        q.text = "only the curve \"image2.png\"".into();
        assert!(!q.body().contains("a/1.png"));
        assert_eq!(q.next_name(), "image3.png");
        assert_eq!(QuickText::default().next_name(), "image.png");
    }

    #[test]
    fn copied_it_names_the_files_on_this_pc() {
        let copied = two().to_copy(Path::new("C:\\v\\notes"));
        assert_eq!(
            copied.replace('/', "\\"),
            "I dont like this text here \"C:\\v\\notes\\a\\1.png\" or how this curves \
             \"C:\\v\\notes\\a\\2.png\""
        );
    }

    #[test]
    fn a_name_gets_the_spaces_it_needs() {
        assert_eq!(picture_words("image.png", None, None), "\"image.png\" ");
        assert_eq!(
            picture_words("image.png", Some('e'), Some(' ')),
            " \"image.png\""
        );
        assert_eq!(
            picture_words("image.png", Some(' '), None),
            "\"image.png\" "
        );
    }
}
