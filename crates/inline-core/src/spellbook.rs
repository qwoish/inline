//! The Spellbook: words that get what you mean out of a prompt, each with what it does and
//! pictures of it. One file you can read and edit, `<vault>/spellbook.toml`, with the pictures
//! beside it in `spellbook/`. Agents add to it and look words up, like you.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::store::{Change, sha256_hex};
use crate::util::one_line;
use crate::{Error, GetResult, ImageInput, Result, Vault};

pub(crate) const FILE: &str = "spellbook.toml";
const PICTURES: &str = "spellbook";
const TOP: &str = "# Your Spellbook: words for prompting, and what they do.\n\n";

/// A word or a phrase, and what it gets you.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Spell {
    #[serde(default)]
    pub id: String,
    pub word: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub means: String,
    /// What kind of word it is, in your own words: `light`, `camera`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// File names in `spellbook/`, the one that shows first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<String>,
    /// The agent that added it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// Whatever else is in the file stays in it.
    #[serde(flatten)]
    other: toml::Table,
}

#[derive(Default, Serialize, Deserialize)]
struct Book {
    #[serde(default)]
    spell: Vec<Spell>,
    #[serde(flatten)]
    other: toml::Table,
}

/// The file's text as Inline writes it, for one put together by an undo (`lists.rs`).
pub(crate) fn rewrite(text: &str) -> Option<String> {
    let all: Book = toml::from_str(text).ok()?;
    Some(format!("{TOP}{}", toml::to_string_pretty(&all).ok()?))
}

/// What an empty Spellbook offers to start with.
pub const STARTER_SPELLS: [(&str, &str); 12] = [
    (
        "negative space",
        "Empty room left on purpose, so one thing stands out.",
    ),
    (
        "visual hierarchy",
        "Size and weight say what to look at first.",
    ),
    ("tactile", "Looks like you could press or touch it."),
    (
        "editorial layout",
        "Set like a magazine page: big type, uneven columns.",
    ),
    ("rim light", "Light from behind that draws a bright edge."),
    ("golden hour", "Low, warm sun with long shadows."),
    ("low poly", "Models made of few, visible flat faces."),
    ("silhouette", "Reads from its outline alone."),
    ("ease out", "Starts fast and settles softly."),
    ("anticipation", "A small move back before the big one."),
    ("edge cases", "The odd inputs that usually break things."),
    (
        "step by step",
        "Asks for the work in order, one part at a time.",
    ),
];

impl Spell {
    pub fn new(word: impl Into<String>, means: impl Into<String>) -> Self {
        Self {
            word: word.into(),
            means: means.into(),
            ..Self::default()
        }
    }

    /// Whether it has these words in it, in any order.
    pub fn matches(&self, typed: &str) -> bool {
        let all = format!("{} {} {}", self.word, self.means, self.tags.join(" ")).to_lowercase();
        typed
            .to_lowercase()
            .split_whitespace()
            .all(|w| all.contains(w))
    }
}

/// Tags as they're kept: small letters, each once.
fn tidy_tags(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        let t = one_line(t.trim().trim_start_matches('#')).to_lowercase();
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

impl Vault {
    fn spell_file(&self) -> Result<(Book, Option<String>)> {
        let path = self.root().join(FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Book::default(), None));
            }
            Err(e) => return Err(Error::io(path.display(), e)),
        };
        let mut book: Book = toml::from_str(&text).map_err(|e| {
            Error::Invalid(format!(
                "Inline can't read {}: {}",
                path.display(),
                one_line(e.message())
            ))
        })?;
        // One typed into the file by hand has no id: its word does.
        for s in &mut book.spell {
            if s.id.is_empty() {
                s.id = s.word.clone();
            }
        }
        Ok((book, Some(sha256_hex(text.as_bytes()))))
    }

    /// Every word in the Spellbook, A to Z.
    pub fn spells(&self) -> Result<Vec<Spell>> {
        let mut all = self.spell_file()?.0.spell;
        all.sort_by_cached_key(|s| s.word.to_lowercase());
        Ok(all)
    }

    fn change_spells(
        &self,
        what: &str,
        item: &str,
        files: Vec<Change>,
        f: impl FnOnce(&mut Vec<Spell>) -> Result<()>,
    ) -> Result<String> {
        let lock = self.write_lock()?;
        let (mut book, was) = self.spell_file()?;
        f(&mut book.spell)?;
        let text = toml::to_string_pretty(&book)
            .map_err(|e| Error::Invalid(format!("Couldn't write your Spellbook: {e}")))?;
        let mut changes = files;
        changes.push(Change::write(FILE, format!("{TOP}{text}")).if_unchanged(was));
        let items = vec![format!("spell:{item}")];
        self.commit_locked(&lock, what, vec![], items, changes, None)
    }

    /// Saves words: a new one when its id is empty, else the one with that id. A new one that's
    /// there already takes what it means now. Returns what `undo` takes.
    /// From an agent, one that's there keeps what it means.
    pub fn save_spells(&self, spells: Vec<Spell>) -> Result<String> {
        self.save_with_pictures(spells.into_iter().map(|s| (s, Vec::new())).collect())
    }

    /// Learns many words at once, each with its pictures: one change, that one `undo` takes
    /// back. A word that has pictures already keeps those and gets no more, so the same list
    /// twice adds nothing.
    pub fn learn_words(&self, words: Vec<(Spell, Vec<ImageInput>)>) -> Result<String> {
        self.save_with_pictures(words)
    }

    fn save_with_pictures(&self, words: Vec<(Spell, Vec<ImageInput>)>) -> Result<String> {
        let had: Vec<String> = self
            .spells()?
            .into_iter()
            .filter(|s| !s.pictures.is_empty())
            .map(|s| s.word.to_lowercase())
            .collect();
        let mut files = Vec::new();
        let mut spells = Vec::new();
        let mut shown = Vec::new();
        for (s, pictures) in words {
            let word = one_line(s.word.trim()).to_lowercase();
            let mut names = Vec::new();
            if !had.contains(&word) {
                for p in &pictures {
                    let (bytes, ext) = p.load()?;
                    let name = format!("{}.{ext}", crate::util::new_id());
                    files.push(Change::write(format!("{PICTURES}/{name}"), bytes));
                    names.push(name);
                }
            }
            shown.push((word, names));
            spells.push(s);
        }
        for s in &mut spells {
            s.word = one_line(s.word.trim());
            s.means = one_line(s.means.trim());
            s.tags = tidy_tags(&s.tags);
            if s.word.is_empty() {
                return Err(Error::Invalid("Type the word first.".into()));
            }
        }
        let name = match &spells[..] {
            [] => return Err(Error::Invalid("There's nothing to save.".into())),
            [one] => one.word.clone(),
            all => format!("{} words", crate::util::count_word(all.len())),
        };
        let by = (!self.caller_is_user()).then(|| self.agent().to_string());
        self.change_spells("save_spell", &name, files, |all| {
            for mut s in spells {
                let at = all.iter().position(|o| {
                    if s.id.is_empty() {
                        o.word.eq_ignore_ascii_case(&s.word)
                    } else {
                        o.id == s.id
                    }
                });
                match at {
                    Some(i) => {
                        let was = &all[i];
                        // Typed again, it keeps what came with it the first time.
                        if s.id.is_empty() {
                            s.pictures = was.pictures.clone();
                            s.tags = tidy_tags(&[was.tags.clone(), s.tags].concat());
                            if s.means.is_empty() || (by.is_some() && !was.means.is_empty()) {
                                s.means = was.means.clone();
                            }
                        }
                        s.by = was.by.clone();
                        s.id = was.id.clone();
                        if s.other.is_empty() {
                            s.other = all[i].other.clone();
                        }
                        all[i] = s;
                    }
                    None if s.id.is_empty() => {
                        s.id = crate::util::new_id();
                        s.by = by.clone();
                        all.push(s);
                    }
                    None => {
                        return Err(Error::Conflict(format!(
                            "{} was removed while you were writing.",
                            s.word
                        )));
                    }
                }
            }
            for (word, names) in shown {
                if let Some(s) = all.iter_mut().find(|s| s.word.to_lowercase() == word) {
                    s.pictures.extend(names);
                }
            }
            Ok(())
        })
    }

    /// Removes a word. Returns what `undo` takes to bring it back.
    pub fn remove_spell(&self, id: &str) -> Result<String> {
        let gone = self.spell(id)?;
        let files = self.picture_files(&gone).map(Change::delete).collect();
        self.change_spells("remove_spell", &gone.word, files, |all| {
            all.retain(|s| s.id != gone.id);
            Ok(())
        })
    }

    /// The word with this id, or written like this.
    pub fn spell(&self, id: &str) -> Result<Spell> {
        let all = self.spell_file()?.0.spell;
        let by_word = || all.iter().find(|s| s.word.eq_ignore_ascii_case(id.trim()));
        all.iter()
            .find(|s| s.id == id)
            .or_else(by_word)
            .cloned()
            .ok_or_else(|| Error::NotFound("That word isn't there any more.".into()))
    }

    /// Where a word's pictures are, in the vault, of the ones that are there.
    fn picture_files<'a>(&'a self, s: &'a Spell) -> impl Iterator<Item = String> + 'a {
        s.pictures
            .iter()
            // Written by hand it could say anything; it's a name in that folder or nothing.
            .filter(|p| !p.contains(['/', '\\', ':']) && !p.starts_with('.'))
            .map(|p| format!("{PICTURES}/{p}"))
            .filter(|rel| self.root().join(rel).is_file())
    }

    /// A word's pictures as files.
    pub fn spell_pictures(&self, s: &Spell) -> Vec<PathBuf> {
        self.picture_files(s)
            .map(|rel| self.root().join(rel))
            .collect()
    }

    /// Puts pictures with a word, after the ones it has. Returns what `undo` takes.
    pub fn add_spell_pictures(&self, id: &str, pictures: &[ImageInput]) -> Result<String> {
        let s = self.spell(id)?;
        let mut files = Vec::new();
        let mut names = Vec::new();
        for p in pictures {
            let (bytes, ext) = p.load()?;
            let name = format!("{}.{ext}", crate::util::new_id());
            files.push(Change::write(format!("{PICTURES}/{name}"), bytes));
            names.push(name);
        }
        if names.is_empty() {
            return Err(Error::Invalid("Give a picture.".into()));
        }
        self.change_spells("save_spell", &s.word, files, |all| {
            if let Some(mine) = all.iter_mut().find(|o| o.id == s.id) {
                mine.pictures.extend(names);
            }
            Ok(())
        })
    }

    /// Saves one word with its tags and pictures in one go. Says what happened.
    pub fn learn_word(&self, spell: Spell, pictures: &[ImageInput]) -> Result<crate::Saved> {
        // A picture that can't be read leaves no half-saved word behind.
        for p in pictures {
            p.load()?;
        }
        let word = one_line(spell.word.trim());
        let mut op = self.save_spells(vec![spell])?;
        if !pictures.is_empty() {
            op = self.add_spell_pictures(&word, pictures)?;
        }
        let s = self.spell(&word)?;
        Ok(crate::Saved {
            kind: "word".into(),
            id: s.id,
            profile: String::new(),
            path: FILE.into(),
            status: None,
            screenshot: None,
            op: Some(op),
            message: format!("{} is in the Spellbook.", s.word),
        })
    }

    /// Makes one of a word's pictures the one it's shown by, by its place among
    /// [`Vault::spell_pictures`].
    pub fn front_spell_picture(&self, id: &str, at: usize) -> Result<String> {
        let s = self.spell(id)?;
        let first = self
            .picture_files(&s)
            .nth(at)
            .ok_or_else(|| Error::NotFound("That picture isn't there any more.".into()))?;
        let name = first.rsplit('/').next().unwrap_or_default().to_string();
        self.change_spells("save_spell", &s.word, vec![], |all| {
            if let Some(mine) = all.iter_mut().find(|o| o.id == s.id) {
                mine.pictures.retain(|p| *p != name);
                mine.pictures.insert(0, name);
            }
            Ok(())
        })
    }

    /// Takes one picture off a word, by its place among [`Vault::spell_pictures`].
    pub fn remove_spell_picture(&self, id: &str, at: usize) -> Result<String> {
        let s = self.spell(id)?;
        let gone = self
            .picture_files(&s)
            .nth(at)
            .ok_or_else(|| Error::NotFound("That picture isn't there any more.".into()))?;
        let name = gone.rsplit('/').next().unwrap_or_default().to_string();
        let files = vec![Change::delete(gone)];
        self.change_spells("save_spell", &s.word, files, |all| {
            if let Some(mine) = all.iter_mut().find(|o| o.id == s.id) {
                mine.pictures.retain(|p| *p != name);
            }
            Ok(())
        })
    }

    /// A word as an agent reads it, with its first picture.
    pub(crate) fn spell_got(&self, asked: &str) -> Option<Result<GetResult>> {
        let all = self.spell_file().ok()?.0.spell;
        let s = all.iter().find(|s| crate::util::id_matches(&s.id, asked))?;
        let pictures = self.spell_pictures(s);
        let mut text = format!("# {}\n", s.word);
        for line in [s.means.clone(), s.tags.join(", ")] {
            if !line.is_empty() {
                text.push_str(&format!("{line}\n"));
            }
        }
        for p in pictures.iter().skip(1) {
            text.push_str(&format!("Another picture: {}\n", p.display()));
        }
        let first = pictures.first();
        let bytes = first.and_then(|p| std::fs::read(p).ok());
        let mime = bytes
            .as_deref()
            .and_then(crate::util::image_ext)
            .map(|(_, m)| m.to_string());
        Some(Ok(GetResult {
            id: s.id.clone(),
            kind: "word".into(),
            profile: String::new(),
            text,
            image_path: first.map(|p| p.to_string_lossy().into_owned()),
            image: bytes.filter(|_| mime.is_some()),
            mime,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_kept_changed_removed_and_undone() {
        let dir = tempfile::tempdir().unwrap();
        let v = Vault::open(dir.path()).unwrap().with_agent("app");
        assert_eq!(v.spells().unwrap(), []);
        v.save_spells(vec![
            Spell::new("Rim light", "A bright edge"),
            Spell::new("bokeh", ""),
        ])
        .unwrap();
        let words = |v: &Vault| -> Vec<String> {
            v.spells().unwrap().into_iter().map(|s| s.word).collect()
        };
        assert_eq!(words(&v), ["bokeh", "Rim light"]);

        // The same word again changes what it means, and never stands twice.
        v.save_spells(vec![Spell::new("rim light", "Light from behind")])
            .unwrap();
        let all = v.spells().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].means, "Light from behind");
        assert!(all[1].matches("behind rim"));
        assert!(!all[1].matches("bokeh"));

        let op = v.remove_spell(&all[0].id).unwrap();
        assert_eq!(words(&v), ["rim light"]);
        v.undo(Some(&op)).unwrap();
        assert_eq!(words(&v).len(), 2);
        assert!(v.save_spells(vec![Spell::new("  ", "nothing")]).is_err());
    }

    /// The smallest PNG there is.
    fn dot() -> ImageInput {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        ImageInput::from_arg(png).unwrap()
    }

    #[test]
    fn many_words_are_learned_and_taken_back_in_one_go() {
        let dir = tempfile::tempdir().unwrap();
        let v = Vault::open(dir.path()).unwrap().with_agent("app");
        v.save_spells(vec![Spell::new("Bokeh", "Mine")]).unwrap();
        let list = || {
            vec![
                (Spell::new("bokeh", "Blurred lights"), vec![dot()]),
                (
                    Spell::new("Gobo", "A shape in front of a light"),
                    vec![dot()],
                ),
                (Spell::new("Hit stop", "A tiny freeze on impact"), vec![]),
            ]
        };
        let agent = Vault::open(dir.path()).unwrap().with_agent("WORDS-1");
        let op = agent.learn_words(list()).unwrap();
        let words = |v: &Vault| -> Vec<(String, String, usize)> {
            let of = |s: Spell| (s.word.clone(), s.means.clone(), v.spell_pictures(&s).len());
            v.spells().unwrap().into_iter().map(of).collect()
        };
        let all = words(&v);
        // What you wrote stays yours; the picture comes along.
        assert_eq!(all[0].1, "Mine");
        assert_eq!(all.iter().map(|w| w.2).collect::<Vec<_>>(), [1, 1, 0]);

        // The same list again adds nothing.
        agent.learn_words(list()).unwrap();
        assert_eq!(words(&v), all);
        let last = v.undo(None).unwrap();
        drop(last);
        v.undo(Some(&op)).unwrap();
        assert_eq!(words(&v), [("Bokeh".to_string(), "Mine".to_string(), 0)]);
    }

    #[test]
    fn a_word_keeps_its_pictures_and_takes_them_along() {
        let dir = tempfile::tempdir().unwrap();
        let v = Vault::open(dir.path()).unwrap().with_agent("app");
        v.save_spells(vec![Spell::new("god rays", "Light you can see in the air")])
            .unwrap();
        v.add_spell_pictures("God rays", &[dot(), dot()]).unwrap();
        let s = v.spell("god rays").unwrap();
        assert_eq!(v.spell_pictures(&s).len(), 2);
        // Typed again it changes what it means, and keeps the rest.
        v.save_spells(vec![Spell::new("God rays", "Beams")])
            .unwrap();
        assert_eq!(v.spell("god rays").unwrap().pictures.len(), 2);

        let was = v.spell("god rays").unwrap().pictures;
        v.front_spell_picture(&s.id, 1).unwrap();
        let now = v.spell("god rays").unwrap().pictures;
        assert_eq!((&now[0], &now[1]), (&was[1], &was[0]));

        v.remove_spell_picture(&s.id, 0).unwrap();
        let s = v.spell(&s.id).unwrap();
        let left = v.spell_pictures(&s);
        assert_eq!(left.len(), 1);
        let op = v.remove_spell(&s.id).unwrap();
        assert!(!left[0].exists());
        let said = v.history(false, 1).unwrap();
        assert_eq!((&*said[0].did, &*said[0].title), ("Removed", "God rays"));
        v.undo(Some(&op)).unwrap();
        assert!(left[0].exists());

        // Written by hand, a path out of its folder is no picture.
        let mut odd = s.clone();
        odd.pictures = vec!["../spellbook.toml".into(), "C:/x.png".into()];
        assert!(v.spell_pictures(&odd).is_empty());
    }

    #[test]
    fn agents_add_words_and_find_them_and_never_change_what_yours_means() {
        let dir = tempfile::tempdir().unwrap();
        let app = Vault::open(dir.path()).unwrap().with_agent("app");
        app.save_spells(vec![Spell::new("rim light", "A bright edge")])
            .unwrap();
        let agent = app.clone().with_agent("claude-code");
        let mut again = Spell::new("Rim light", "Something else");
        again.tags = vec!["#Light".into(), "light".into()];
        agent
            .save_spells(vec![
                again,
                Spell::new("volumetric god rays", "Beams of light"),
            ])
            .unwrap();
        let mine = app.spell("rim light").unwrap();
        assert_eq!(mine.means, "A bright edge");
        assert_eq!((mine.tags, mine.by), (vec!["light".to_string()], None));
        let theirs = app.spell("volumetric god rays").unwrap();
        assert_eq!(theirs.by.as_deref(), Some("claude-code"));
        app.add_spell_pictures(&theirs.id, &[dot()]).unwrap();

        let hits = agent.search("god rays", None).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].section, "Spellbook");
        let got = agent.get(hits[0].id.as_deref().unwrap()).unwrap();
        assert!(got.text.contains("Beams of light") && got.image.is_some());
    }

    #[test]
    fn a_broken_file_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let v = Vault::open(dir.path()).unwrap();
        let app = v.with_agent("app");
        std::fs::write(dir.path().join(FILE), "spell = [").unwrap();
        assert!(app.spells().is_err());
        assert!(app.save_spells(vec![Spell::new("a", "")]).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join(FILE)).unwrap(),
            "spell = ["
        );
        // Extra keys someone wrote stay.
        std::fs::write(
            dir.path().join(FILE),
            "[[spell]]\nword = \"glow\"\ncolour = \"red\"\n",
        )
        .unwrap();
        app.save_spells(vec![Spell::new("Glow", "soft")]).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(text.contains("colour = \"red\"") && text.contains("soft"));
    }
}
