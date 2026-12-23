//! The Spellbook: words that get what you mean out of a prompt, each with what it does. One
//! file you can read and edit, `<vault>/spellbook.toml`.

use serde::{Deserialize, Serialize};

use crate::store::{Change, sha256_hex};
use crate::util::one_line;
use crate::{Error, Result, Vault};

pub(crate) const FILE: &str = "spellbook.toml";
const TOP: &str = "# Your Spellbook: words for prompting, and what they do.\n\n";

/// A word or a phrase, and what it gets you.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Spell {
    #[serde(default)]
    pub id: String,
    pub word: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub means: String,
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
        let all = format!("{} {}", self.word, self.means).to_lowercase();
        typed
            .to_lowercase()
            .split_whitespace()
            .all(|w| all.contains(w))
    }
}

fn mine(vault: &Vault) -> Result<()> {
    if vault.caller_is_user() {
        return Ok(());
    }
    Err(Error::Invalid(
        "The Spellbook is the user's own: only they change it.".into(),
    ))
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
        f: impl FnOnce(&mut Vec<Spell>) -> Result<()>,
    ) -> Result<String> {
        mine(self)?;
        let lock = self.write_lock()?;
        let (mut book, was) = self.spell_file()?;
        f(&mut book.spell)?;
        let text = toml::to_string_pretty(&book)
            .map_err(|e| Error::Invalid(format!("Couldn't write your Spellbook: {e}")))?;
        self.commit_locked(
            &lock,
            what,
            vec![],
            vec![format!("spell:{item}")],
            vec![Change::write(FILE, format!("{TOP}{text}")).if_unchanged(was)],
            None,
        )
    }

    /// Saves words: a new one when its id is empty, else the one with that id. A new one that's
    /// there already takes what it means now. Returns what `undo` takes.
    pub fn save_spells(&self, spells: Vec<Spell>) -> Result<String> {
        let mut spells = spells;
        for s in &mut spells {
            s.word = one_line(s.word.trim());
            s.means = one_line(s.means.trim());
            if s.word.is_empty() {
                return Err(Error::Invalid("Type the word first.".into()));
            }
        }
        let name = match &spells[..] {
            [] => return Err(Error::Invalid("There's nothing to save.".into())),
            [one] => one.word.clone(),
            all => format!("{} words", crate::util::count_word(all.len())),
        };
        self.change_spells("save_spell", &name, |all| {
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
                        s.id = all[i].id.clone();
                        if s.other.is_empty() {
                            s.other = all[i].other.clone();
                        }
                        all[i] = s;
                    }
                    None if s.id.is_empty() => {
                        s.id = crate::util::new_id();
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
            Ok(())
        })
    }

    /// Removes a word. Returns what `undo` takes to bring it back.
    pub fn remove_spell(&self, id: &str) -> Result<String> {
        let all = self.spell_file()?.0.spell;
        let word = all
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.word.clone())
            .ok_or_else(|| Error::NotFound("That word isn't there any more.".into()))?;
        self.change_spells("remove_spell", &word, |all| {
            all.retain(|s| s.id != id);
            Ok(())
        })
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

    #[test]
    fn agents_change_nothing_and_a_broken_file_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let v = Vault::open(dir.path()).unwrap();
        let agent = v.clone().with_agent("claude-code");
        assert!(agent.save_spells(vec![Spell::new("a", "")]).is_err());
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
