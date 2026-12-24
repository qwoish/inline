//! Accounts: which account you have where, with which email, and your notes on it. Kept in
//! `<vault>/plugins/accounts/data/accounts.toml`, never with a password. (`account.rs` is
//! something else: whether Git pushes as the right person.)

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::services::{Service, service_of};
use crate::store::{Change, sha256_hex};
use crate::util::one_line;
use crate::{Error, Result, Vault};

pub(crate) const FILE: &str = "plugins/accounts/data/accounts.toml";
const TOP: &str =
    "# Your accounts, as Inline's Accounts page shows them. No passwords belong in here.\n\n";
/// The most `inl start` says about them, in characters.
const START_ROOM: usize = 900;

/// An account you have somewhere.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MyAccount {
    #[serde(default)]
    pub id: String,
    /// Your name for it: `Claude 2`.
    pub name: String,
    /// Its email address, or the user name you sign in with.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub email: String,
    /// Its site, when it isn't the service's own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub site: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Agents hear about it at the start of a session.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agents: bool,
    /// Whatever else is in the file stays in it.
    #[serde(flatten)]
    other: toml::Table,
}

#[derive(Default, Serialize, Deserialize)]
struct Book {
    #[serde(default)]
    account: Vec<MyAccount>,
    #[serde(flatten)]
    other: toml::Table,
}

/// The file's text as Inline writes it, for one put together by an undo (`lists.rs`).
pub(crate) fn rewrite(text: &str) -> Option<String> {
    let all: Book = toml::from_str(text).ok()?;
    Some(format!("{TOP}{}", toml::to_string_pretty(&all).ok()?))
}

impl MyAccount {
    pub fn service(&self) -> Option<&'static Service> {
        service_of(&self.name, &self.site)
    }

    /// The address its page opens, if it has one.
    pub fn opens(&self) -> Option<String> {
        let site = match self.site.trim() {
            "" => self.service()?.site,
            s => s,
        };
        Some(if site.contains("://") {
            site.to_string()
        } else {
            format!("https://{site}")
        })
    }
}

/// What to call one more account at a service: "Claude", then "Claude 2" and on.
pub fn next_account_name(service: &str, have: &[MyAccount]) -> String {
    let taken = |n: &str| have.iter().any(|a| a.name.trim().eq_ignore_ascii_case(n));
    let at_it = have
        .iter()
        .filter(|a| {
            a.service()
                .is_some_and(|s| s.name.eq_ignore_ascii_case(service))
                || a.name.trim().eq_ignore_ascii_case(service)
        })
        .count();
    if at_it == 0 && !taken(service) {
        return service.to_string();
    }
    (at_it + 1..)
        .map(|n| format!("{service} {n}"))
        .find(|n| !taken(n))
        .unwrap_or_default()
}

/// Words that are plainly a password, such as `password: hunter2`.
fn holds_a_password(text: &str) -> bool {
    static SAID: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:password|passwd|pass|pwd|pw|pin|passcode)\b\s*[:=]\s*\S").ok()
    });
    SAID.as_ref().is_some_and(|r| r.is_match(text))
}

fn checked(mut a: MyAccount) -> Result<MyAccount> {
    a.name = one_line(&a.name);
    a.email = one_line(&a.email);
    a.site = one_line(&a.site);
    a.note = a.note.replace("\r\n", "\n").trim().to_string();
    if a.name.is_empty() {
        return Err(Error::Invalid(
            "Give it a name first, such as Claude 1.".into(),
        ));
    }
    let site = a.site.to_lowercase();
    if site.contains("://") && !site.starts_with("https://") && !site.starts_with("http://")
        || site.contains(char::is_whitespace)
    {
        return Err(Error::Invalid(format!(
            "\"{}\" isn't a web address.",
            a.site
        )));
    }
    if holds_a_password(&a.note) || holds_a_password(&a.name) {
        return Err(Error::Invalid(
            "That looks like a password. Keep those in a password manager: this file isn't locked."
                .into(),
        ));
    }
    Ok(a)
}

impl Vault {
    fn account_book(&self) -> Result<(Book, Option<String>)> {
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
        // One typed into the file by hand has no id: its name does.
        for a in &mut book.account {
            if a.id.is_empty() {
                a.id = a.name.clone();
            }
        }
        Ok((book, Some(sha256_hex(text.as_bytes()))))
    }

    /// Every account, those at the same service next to each other, services by name.
    pub fn my_accounts(&self) -> Result<Vec<MyAccount>> {
        let mut all = self.account_book()?.0.account;
        all.sort_by_cached_key(|a| {
            let at = a.service().map_or(a.name.as_str(), |s| s.name);
            (at.to_lowercase(), natural(&a.name))
        });
        Ok(all)
    }

    fn change_accounts(
        &self,
        what: &str,
        item: &str,
        f: impl FnOnce(&mut Vec<MyAccount>) -> Result<()>,
    ) -> Result<String> {
        let lock = self.write_lock()?;
        let (mut book, was) = self.account_book()?;
        f(&mut book.account)?;
        let text = toml::to_string_pretty(&book)
            .map_err(|e| Error::Invalid(format!("Couldn't write your accounts: {e}")))?;
        self.commit_locked(
            &lock,
            what,
            vec![],
            vec![format!("account:{item}")],
            vec![Change::write(FILE, format!("{TOP}{text}")).if_unchanged(was)],
            None,
        )
    }

    /// Saves an account: a new one when its id is empty. Returns it as saved.
    pub fn save_my_account(&self, account: MyAccount) -> Result<MyAccount> {
        let mut a = checked(account)?;
        let new = a.id.is_empty();
        if new {
            a.id = crate::util::new_id();
        }
        let saved = a.clone();
        self.change_accounts("save_account", &saved.name, |all| {
            match all.iter_mut().find(|o| o.id == a.id) {
                Some(o) => *o = a,
                None if new => all.push(a),
                None => {
                    return Err(Error::Conflict(format!(
                        "{} was removed while you were writing.",
                        a.name
                    )));
                }
            }
            Ok(())
        })?;
        Ok(saved)
    }

    /// Removes an account. Returns what `undo` takes to bring it back.
    pub fn remove_my_account(&self, id: &str) -> Result<String> {
        let name = self
            .account_book()?
            .0
            .account
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.name.clone())
            .ok_or_else(|| Error::NotFound("That account isn't there any more.".into()))?;
        self.change_accounts("remove_account", &name, |all| {
            all.retain(|a| a.id != id);
            Ok(())
        })
    }

    /// The accounts you let agents see, for the start of a session. Empty when there are none.
    pub(crate) fn start_accounts_text(&self) -> String {
        let seen: Vec<MyAccount> = self
            .my_accounts()
            .unwrap_or_default()
            .into_iter()
            .filter(|a| a.agents)
            .collect();
        if seen.is_empty() {
            return String::new();
        }
        let mut out = String::from("# The user's accounts\nThe ones they let you know about.\n");
        for (i, a) in seen.iter().enumerate() {
            let mut line = format!("- {}", a.name);
            if !a.email.is_empty() {
                line.push_str(&format!(" ({})", a.email));
            }
            if !a.note.is_empty() {
                line.push_str(&format!(
                    ": {}",
                    crate::util::truncate(&one_line(&a.note), 160)
                ));
            }
            line.push('\n');
            if out.chars().count() + line.chars().count() > START_ROOM {
                out.push_str(&format!(
                    "And {} more, on Inline's Accounts page.\n",
                    crate::util::count_word(seen.len() - i)
                ));
                break;
            }
            out.push_str(&line);
        }
        out
    }
}

/// For sorting: numbers by their size, so `Claude 10` comes after `Claude 2`.
fn natural(s: &str) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = Vec::new();
    let mut words = String::new();
    let s = s.to_lowercase();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(d) = c.to_digit(10) {
            let mut n = u64::from(d);
            while let Some(d) = chars.peek().and_then(|c| c.to_digit(10)) {
                n = n.saturating_mul(10).saturating_add(u64::from(d));
                chars.next();
            }
            out.push((std::mem::take(&mut words), n));
        } else {
            words.push(c);
        }
    }
    out.push((words, 0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let v = Vault::open(dir.path()).unwrap();
        (dir, v)
    }

    fn account(name: &str, email: &str) -> MyAccount {
        MyAccount {
            name: name.into(),
            email: email.into(),
            ..Default::default()
        }
    }

    #[test]
    fn one_more_at_a_service_gets_the_next_number() {
        let a = |n: &str| MyAccount {
            name: n.into(),
            ..Default::default()
        };
        assert_eq!(next_account_name("Claude", &[]), "Claude");
        assert_eq!(next_account_name("Claude", &[a("Claude")]), "Claude 2");
        let three = [a("Claude 1"), a("Claude 2"), a("Work Claude"), a("Discord")];
        assert_eq!(next_account_name("Claude", &three), "Claude 4");
        // A number that's taken is left out.
        let gap = [a("Claude 1"), a("Claude 3")];
        assert_eq!(next_account_name("Claude", &gap), "Claude 4");
        assert_eq!(next_account_name("My bank", &[a("My bank")]), "My bank 2");
    }

    #[test]
    fn accounts_are_kept_changed_and_removed() {
        let (_dir, v) = vault();
        assert_eq!(v.my_accounts().unwrap(), []);
        for n in ["Spotify", "Claude 10", "Claude 2", "ChatGPT"] {
            v.save_my_account(account(n, "mara@example.com")).unwrap();
        }
        let names = |v: &Vault| -> Vec<String> {
            v.my_accounts()
                .unwrap()
                .into_iter()
                .map(|a| a.name)
                .collect()
        };
        assert_eq!(names(&v), ["ChatGPT", "Claude 2", "Claude 10", "Spotify"]);

        let mut two = v.my_accounts().unwrap()[1].clone();
        two.note = "Use this one for audits.\nRenews on the 4th.".into();
        v.save_my_account(two.clone()).unwrap();
        assert_eq!(v.my_accounts().unwrap()[1], two);
        assert_eq!(two.opens().as_deref(), Some("https://claude.ai"));

        let op = v.remove_my_account(&two.id).unwrap();
        assert_eq!(names(&v).len(), 3);
        // A window that still had it open doesn't bring it back by accident.
        assert!(matches!(v.save_my_account(two), Err(Error::Conflict(_))));
        v.undo(Some(&op)).unwrap();
        assert_eq!(names(&v).len(), 4);
    }

    #[test]
    fn passwords_are_refused_and_talk_of_them_isn_t() {
        let (_dir, v) = vault();
        let with = |note: &str| MyAccount {
            note: note.into(),
            ..account("Claude", "")
        };
        for bad in ["password: hunter2", "PW = tulip", "pin:1234"] {
            assert!(v.save_my_account(with(bad)).is_err(), "{bad}");
        }
        v.save_my_account(with("The password is in Bitwarden."))
            .unwrap();
        assert!(v.save_my_account(account("  ", "a@example.com")).is_err());
        assert_eq!(v.my_accounts().unwrap().len(), 1);
    }

    #[test]
    fn a_file_changed_by_hand_keeps_what_inline_doesn_t_know() {
        let (_dir, v) = vault();
        let path = v.root().join(FILE);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "[[account]]\nname = \"Claude\"\ncolour = \"red\"\n").unwrap();
        let mut a = v.my_accounts().unwrap().remove(0);
        a.note = "Mine".into();
        v.save_my_account(a).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("colour = \"red\"") && text.contains("note = \"Mine\""),
            "{text}"
        );

        std::fs::write(&path, "[[account]\n").unwrap();
        assert!(v.my_accounts().is_err());
        assert!(
            v.save_my_account(account("X", "")).is_err(),
            "a broken file isn't written over"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[[account]\n");
    }

    #[test]
    fn agents_only_hear_about_the_ones_you_let_them_see() {
        let (_dir, v) = vault();
        v.save_my_account(account("Bank", "private@example.com"))
            .unwrap();
        assert_eq!(v.start_accounts_text(), "");
        v.save_my_account(MyAccount {
            note: "Use this one for audits.".into(),
            agents: true,
            ..account("Claude 2", "audits@example.com")
        })
        .unwrap();
        let text = v.start().unwrap().text;
        assert!(
            text.contains("- Claude 2 (audits@example.com): Use this one for audits."),
            "{text}"
        );
        assert!(!text.contains("private@example.com"));
        for i in 0..40 {
            v.save_my_account(MyAccount {
                note: "word ".repeat(60),
                agents: true,
                ..account(&format!("Site {i}"), "someone@example.com")
            })
            .unwrap();
        }
        let text = v.start_accounts_text();
        assert!(text.chars().count() < START_ROOM + 80 && text.contains("more, on Inline's"));
    }
}
