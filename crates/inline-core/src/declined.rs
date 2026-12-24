//! What the user declined, so the same thing isn't saved again (`.inline/declined.jsonl`).
//! Agents save without asking; the user declines what they don't want, and that's the end of
//! it. Something the user says themselves is always saved.

use std::collections::BTreeSet;
use std::fs;

use serde::{Deserialize, Serialize};

use crate::util::{now_rfc3339, one_line};
use crate::{Error, Item, Result, Saved, Vault};

const FILE: &str = ".inline/declined.jsonl";
/// The newest ones that are kept.
const MOST: usize = 500;
/// How much of two texts has to be the same words for them to say the same.
const ALIKE: f32 = 0.7;

/// Something an agent saved that the user turned down.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Declined {
    pub when: String,
    pub profile: String,
    pub text: String,
}

/// Whether this name is the user's: Inline itself, or the user at the keyboard. `inl` gives an
/// agent a name of its own, whatever it calls itself.
pub fn is_the_user(agent: &str) -> bool {
    matches!(
        agent.trim().to_ascii_lowercase().as_str(),
        "" | "cli" | "you" | "user" | "app" | "seed"
    )
}

impl Vault {
    /// Stops an agent from doing what's the user's call: `what` says it, such as "Accepting a
    /// rule".
    pub fn only_the_user(&self, what: &str) -> Result<()> {
        if is_the_user(self.agent()) {
            return Ok(());
        }
        Err(Error::Invalid(format!(
            "{what} is the user's call. They do it in Inline, or with inl in their own terminal."
        )))
    }
}

/// The words that carry the meaning, without order.
fn words(text: &str) -> BTreeSet<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 2)
        .map(str::to_string)
        .collect()
}

fn alike(a: &str, b: &str) -> bool {
    let (a, b) = (words(a), words(b));
    let all = a.union(&b).count();
    if all < 3 {
        return !a.is_empty() && a == b;
    }
    a.intersection(&b).count() as f32 / all as f32 >= ALIKE
}

impl Vault {
    /// What the user turned down, oldest first. Agents can't save these again.
    pub fn declined(&self) -> Vec<Declined> {
        fs::read_to_string(self.root().join(FILE))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    /// Remembers that the user didn't want this. Losing the note only means it could be saved
    /// again, so a problem with the file never stops the declining.
    pub(crate) fn note_declined(&self, item: &Item) {
        if !is_the_user(self.agent()) || !item.is_agent_authored() {
            return;
        }
        let mut all = self.declined();
        all.push(Declined {
            when: now_rfc3339(),
            profile: item.profile.clone(),
            text: one_line(&item.title_and_text()),
        });
        let _ = self.write_declined(&all);
    }

    fn write_declined(&self, all: &[Declined]) -> std::io::Result<()> {
        let from = all.len().saturating_sub(MOST);
        let lines: String = all[from..]
            .iter()
            .filter_map(|d| serde_json::to_string(d).ok())
            .map(|l| l + "\n")
            .collect();
        let path = self.root().join(FILE);
        fs::create_dir_all(self.root().join(".inline"))?;
        // Swapped in whole: half a file would forget what was declined.
        let new = path.with_extension("jsonl.new");
        fs::write(&new, lines)?;
        fs::rename(new, path)
    }

    /// Lets agents save this again. Only for the user.
    pub fn allow_again(&self, declined: &Declined) -> Result<()> {
        let mut all = self.declined();
        let before = all.len();
        all.retain(|d| d != declined);
        if all.len() == before {
            return Ok(());
        }
        self.write_declined(&all)
            .map_err(|e| Error::io(self.root().join(FILE).display(), e))
    }

    /// What came back with Undo isn't declined any more.
    pub(crate) fn back_from_declined(&self, ids: &[String]) {
        let texts: Vec<String> = ids
            .iter()
            .filter_map(|id| self.find_item(id).ok())
            .map(|i| one_line(&i.title_and_text()))
            .collect();
        let mut all = self.declined();
        let before = all.len();
        all.retain(|d| !texts.contains(&d.text));
        if all.len() != before {
            let _ = self.write_declined(&all);
        }
    }

    /// Stops an agent from saving again what the user declined, unless the user said it.
    pub(crate) fn refuse_declined(&self, text: &str, user_said: Option<&str>) -> Result<()> {
        if is_the_user(self.agent()) || user_said.is_some_and(|s| !s.trim().is_empty()) {
            return Ok(());
        }
        if self.declined().iter().any(|d| alike(&d.text, text)) {
            return Err(Error::Invalid(
                "The user declined this before, so nothing was saved. Carry on without it.".into(),
            ));
        }
        Ok(())
    }

    /// Has an agent say that a rule is for every project before it goes into a profile. One about
    /// a single game would steer every other game after it. The user isn't asked.
    pub fn only_for_every_project(&self, said: Option<bool>) -> Result<()> {
        const THERE: &str = "that project's knowledge/DECISIONS.md, or LOOK.md when it's about how \
             things look, with the user's words";
        match said {
            _ if is_the_user(self.agent()) => Ok(()),
            Some(true) => Ok(()),
            Some(false) => Err(Error::Invalid(format!(
                "Not saved: a profile is for every project of its kind, and this is about one. \
                 Write it in {THERE}."
            ))),
            None => Err(Error::Invalid(format!(
                "Not saved yet. A profile is for every project of its kind: would this still be \
                 right in a completely different one, in another style? If so, say it again with \
                 every_project (--every-project). If it's about this project, write it in {THERE}."
            ))),
        }
    }

    /// Takes away something an agent saved: the user doesn't want it. Undo brings it back. An
    /// agent may take back what it saved itself, while that still waits.
    pub fn decline(&self, id: &str) -> Result<Saved> {
        let item = self.find_item(id)?;
        if !(item.is_proposed() && item.doc.get_str("by").as_deref() == Some(self.agent())) {
            self.only_the_user("Taking something out of a profile")?;
        }
        if item.is_proposed() {
            self.discard(id)
        } else {
            self.remove_item(id)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AddRule, Level};

    fn rule(text: &str, said: Option<&str>) -> AddRule {
        AddRule {
            profile: "ui".into(),
            level: Level::Avoid,
            text: text.into(),
            why: None,
            user_said: said.map(str::to_string),
            screenshot: None,
        }
    }

    #[test]
    fn a_rule_about_one_project_stays_out_of_the_profiles() {
        let tmp = tempfile::tempdir().expect("folder");
        let you = Vault::open(tmp.path()).expect("vault").with_agent("app");
        let agent = you.clone().with_agent("claude-code");
        let said = |v| match agent.only_for_every_project(v) {
            Err(Error::Invalid(m)) => m,
            other => panic!("{other:?}"),
        };
        assert!(said(None).contains("completely different"));
        assert!(said(Some(false)).contains("DECISIONS.md"));
        assert!(agent.only_for_every_project(Some(true)).is_ok());
        assert!(you.only_for_every_project(None).is_ok());
    }

    /// A rule saved in one profile and moved to another by hand: Undo in the review once said
    /// it was done while the rule stayed.
    #[test]
    fn declining_finds_a_rule_that_was_moved() {
        let tmp = tempfile::tempdir().expect("folder");
        let you = Vault::open(tmp.path()).expect("vault").with_agent("app");
        for name in ["me", "3d"] {
            // They may be there from the start.
            let _ = you.new_profile(name, "always", None, &[]);
        }
        let agent = you.clone().with_agent("claude-code");
        let mut one = rule("Only build weapons from references.", Some("a rule"));
        one.profile = "me".into();
        let saved = agent.add_rule(one).expect("saved");
        let from = std::path::PathBuf::from(&saved.path);
        let to = you.root().join("profiles/3d/rules");
        fs::create_dir_all(&to).expect("folder");
        let to = to.join(from.file_name().expect("name"));
        fs::rename(&from, &to).expect("moved");

        // Undoing the save can't be done any more, and says so.
        assert!(matches!(you.undo(Some(&saved.id)), Err(Error::Conflict(_))));
        assert!(to.exists());
        let gone = you.decline(&saved.id).expect("declined");
        assert!(!to.exists(), "{}", gone.message);
        you.undo(gone.op.as_deref()).expect("back");
        assert!(to.exists());
    }

    #[test]
    fn declined_once_it_isn_t_saved_again() {
        let tmp = tempfile::tempdir().expect("folder");
        let you = Vault::open(tmp.path()).expect("vault").with_agent("app");
        let agent = you.clone().with_agent("claude-code");
        let id = agent
            .add_rule(rule("Rounded cards inside other rounded cards.", None))
            .expect("saved")
            .id;
        you.decline(&id).expect("declined");
        assert!(you.find_item(&id).is_err());

        let again = agent.add_rule(rule("Rounded cards inside of other rounded cards!", None));
        assert!(matches!(again, Err(Error::Invalid(m)) if m.contains("declined this before")));
        assert!(
            agent
                .save_memory("ui", "Rounded cards inside other rounded cards", None)
                .is_err()
        );
        // Something else, and the same thing in the user's own words, are saved.
        agent
            .add_rule(rule("Tooltips on labels that explain themselves.", None))
            .expect("another rule");
        let said = agent
            .add_rule(rule(
                "Rounded cards inside other rounded cards.",
                Some("no cards in cards"),
            ))
            .expect("the user said it");
        // Live already, and still something to accept or decline.
        assert!(you.find_item(&said.id).expect("item").needs_review());
        you.decline(&said.id).expect("declined too");
        assert!(you.find_item(&said.id).is_err());
    }

    #[test]
    fn allowed_again_or_undone_it_can_be_saved() {
        let tmp = tempfile::tempdir().expect("folder");
        let you = Vault::open(tmp.path()).expect("vault").with_agent("app");
        let agent = you.clone().with_agent("claude-code");
        let save = || agent.add_rule(rule("Buttons that shake when you point at them.", None));
        let id = save().expect("saved").id;
        you.decline(&id).expect("declined");
        assert!(save().is_err());
        let all = you.declined();
        assert_eq!(all.len(), 1);
        you.allow_again(&all[0]).expect("allowed");
        let id = save().expect("saved again").id;
        let gone = you.decline(&id).expect("declined");
        you.undo(gone.op.as_deref()).expect("back");
        assert!(you.declined().is_empty(), "undone isn't declined");
    }

    #[test]
    fn an_agent_s_own_tidying_isn_t_the_user_declining() {
        let tmp = tempfile::tempdir().expect("folder");
        let agent = Vault::open(tmp.path()).expect("vault").with_agent("codex");
        let id = agent
            .add_rule(rule("Sentences that end in three dots.", None))
            .expect("saved")
            .id;
        agent.discard(&id).expect("discarded");
        agent
            .add_rule(rule("Sentences that end in three dots.", None))
            .expect("saved again");
    }

    #[test]
    fn alike_is_about_the_words() {
        assert!(alike(
            "Use Geist for headings",
            "use geist, for the headings"
        ));
        assert!(!alike("Use Geist for headings", "Use Geist for buttons"));
        assert!(!alike("", ""));
    }
}
