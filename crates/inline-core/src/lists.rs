//! Lists kept in one file: the Spellbook, your colours, your accounts and what's said about
//! your skills. Undoing a change to one of them takes back that one thing, however much was
//! added or changed around it since.

use std::collections::HashSet;

use toml::{Table, Value};

/// A list's file, the name its things have in it, and what tells them apart.
struct List {
    file: &'static str,
    things: &'static str,
    /// The first of these that's written is the one.
    by: &'static [&'static str],
    /// The words people know it by.
    called: &'static [&'static str],
    /// The file as Inline writes it.
    write: fn(&str) -> Option<String>,
}

const LISTS: [List; 4] = [
    List {
        file: crate::spellbook::FILE,
        things: "spell",
        by: &["id", "word"],
        called: &["word"],
        write: crate::spellbook::rewrite,
    },
    List {
        file: crate::colours::FILE,
        things: "colour",
        by: &["id", "hex"],
        called: &["name", "hex"],
        write: crate::colours::rewrite,
    },
    List {
        file: crate::my_accounts::FILE,
        things: "account",
        by: &["id", "name"],
        called: &["name"],
        write: crate::my_accounts::rewrite,
    },
    List {
        file: crate::skills::FILE,
        things: "skill",
        by: &["name"],
        called: &["name"],
        write: crate::skills::rewrite,
    },
];

pub(crate) fn is_list(file: &str) -> bool {
    LISTS.iter().any(|l| l.file == file)
}

fn first<'a>(t: &'a Table, of: &[&str]) -> &'a str {
    of.iter()
        .filter_map(|k| t.get(*k)?.as_str())
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

/// The things in a file, in order. None when two can't be told apart.
fn read(text: &str, list: &List) -> Option<Vec<Table>> {
    let mut all = Vec::new();
    let mut seen = HashSet::new();
    if let Some(v) = text.parse::<Table>().ok()?.remove(list.things) {
        for t in v.as_array()? {
            let t = t.as_table()?.clone();
            let id = first(&t, list.by).to_string();
            if id.is_empty() || !seen.insert(id) {
                return None;
            }
            all.push(t);
        }
    }
    Some(all)
}

/// `now` without what a change did, which turned `before` into `after`. The error is the name
/// of something that was changed again since. None when it can't be told.
pub(crate) fn without(
    file: &str,
    before: &str,
    after: &str,
    now: &str,
) -> Option<Result<String, String>> {
    let list = LISTS.iter().find(|l| l.file == file)?;
    let (was, then) = (read(before, list)?, read(after, list)?);
    let mut all = read(now, list)?;
    let id = |t: &Table| first(t, list.by).to_string();
    let at = |all: &[Table], one: &str| all.iter().position(|t| first(t, list.by) == one);
    let ids: Vec<String> = then
        .iter()
        .map(id)
        .chain(was.iter().map(id).filter(|i| at(&then, i).is_none()))
        .collect();
    let mut any = false;
    for one in ids {
        let old = at(&was, &one).map(|i| &was[i]);
        let new = at(&then, &one).map(|i| &then[i]);
        if old == new {
            continue;
        }
        let here = at(&all, &one);
        if here.map(|i| &all[i]) != new {
            let named = here.map(|i| &all[i]).or(old).or(new)?;
            return Some(Err(first(named, list.called).to_string()));
        }
        any = true;
        match (old, here) {
            (Some(old), Some(i)) => all[i] = old.clone(),
            (None, Some(i)) => {
                all.remove(i);
            }
            (Some(old), None) => {
                // After whatever came before it and is still there.
                let place = at(&was, &one).unwrap_or(0);
                let near = was[..place].iter().rev().find_map(|t| at(&all, &id(t)));
                all.insert(near.map_or(0, |i| i + 1), old.clone());
            }
            (None, None) => {}
        }
    }
    // Only their order was changed, which can't be put back around what came since.
    if !any {
        return None;
    }
    let mut whole = now.parse::<Table>().ok()?;
    whole.insert(
        list.things.into(),
        Value::Array(all.into_iter().map(Value::Table).collect()),
    );
    (list.write)(&toml::to_string(&whole).ok()?).map(Ok)
}

#[cfg(test)]
mod tests {
    use crate::{Error, MyAccount, Spell, Vault};

    fn vault() -> (tempfile::TempDir, Vault) {
        let tmp = tempfile::tempdir().expect("folder");
        let v = Vault::open(tmp.path()).expect("vault").with_agent("app");
        (tmp, v)
    }

    fn words(v: &Vault) -> Vec<String> {
        let all = v.spells().expect("words");
        all.into_iter()
            .map(|s| format!("{}: {}", s.word, s.means))
            .collect()
    }

    #[test]
    fn a_removed_word_comes_back_whatever_was_added_since() {
        let (_t, v) = vault();
        let add = |v: &Vault, w: &str, m: &str| v.save_spells(vec![Spell::new(w, m)]).expect("op");
        add(&v, "rim light", "A bright edge.");
        add(&v, "gobo", "Leaf shadows.");
        let gone = v.remove_spell("rim light").expect("removed");
        let agent = v.clone().with_agent("claude-code");
        add(&agent, "poise", "Doesn't flinch.");

        let listed = v.history(true, 20).expect("history");
        assert_eq!(listed.len(), 1);
        assert_eq!(
            (listed[0].title.as_str(), listed[0].words.as_str()),
            ("rim light", "A bright edge.")
        );
        let done = v.undo(Some(&gone)).expect("back");
        let all = [
            "gobo: Leaf shadows.",
            "poise: Doesn't flinch.",
            "rim light: A bright edge.",
        ];
        assert_eq!(words(&v), all);
        assert!(v.history(true, 20).expect("history").is_empty());
        // The file still reads the way Inline writes it.
        let text = std::fs::read_to_string(v.root().join("spellbook.toml")).expect("file");
        assert!(text.starts_with("# Your Spellbook"), "{text}");

        // And the undo can be undone, with more added in between.
        add(&agent, "bloom", "Bright things glow.");
        v.undo(Some(&done.op)).expect("gone again");
        assert_eq!(words(&v).len(), 3);
        assert!(!words(&v).iter().any(|w| w.starts_with("rim")));
    }

    #[test]
    fn a_word_changed_again_since_is_never_put_over() {
        let (_t, v) = vault();
        v.save_spells(vec![Spell::new("gobo", "One.")]).expect("a");
        let second = v.save_spells(vec![Spell::new("gobo", "Two.")]).expect("b");
        v.save_spells(vec![Spell::new("bloom", "Glow.")])
            .expect("c");
        let mut s = v.spell("gobo").expect("word");
        s.means = "Three.".into();
        v.save_spells(vec![s]).expect("d");
        match v.undo(Some(&second)) {
            Err(Error::Conflict(m)) => assert!(m.contains("gobo"), "{m}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(v.spell("gobo").expect("word").means, "Three.");
    }

    #[test]
    fn colours_and_accounts_come_back_too() {
        let (_t, v) = vault();
        let red = v.keep_colour([229, 72, 77], None).expect("red");
        let account = |n: &str| {
            let mut a = MyAccount::default();
            (a.name, a.email) = (n.into(), "a@b.c".into());
            a
        };
        let one = v.save_my_account(account("Claude 1")).expect("one");
        let gone = [
            v.remove_colour(&red.id).expect("colour"),
            v.remove_my_account(&one.id).expect("account"),
        ];
        v.keep_colour([1, 2, 3], None).expect("other");
        v.save_my_account(account("Claude 2")).expect("two");
        let listed = v.history(true, 20).expect("history");
        let names: Vec<_> = listed.iter().map(|l| l.title.as_str()).collect();
        assert_eq!(names, ["Claude 1", "#E5484D"]);
        for op in gone {
            v.undo(Some(&op)).expect("back");
        }
        assert_eq!(v.colours().expect("colours").len(), 2);
        assert_eq!(v.my_accounts().expect("accounts").len(), 2);
        assert!(v.history(true, 20).expect("history").is_empty());
    }

    #[test]
    fn a_file_changed_by_hand_is_left_alone() {
        let (_t, v) = vault();
        v.save_spells(vec![Spell::new("gobo", "One.")]).expect("a");
        let gone = v.remove_spell("gobo").expect("gone");
        let file = v.root().join("spellbook.toml");
        std::fs::write(&file, "[[spell]]\nword = \"mine\"\n").expect("by hand");
        assert!(v.undo(Some(&gone)).is_err());
        assert_eq!(words(&v), ["mine: "]);
    }
}
