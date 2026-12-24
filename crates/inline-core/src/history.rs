//! What happened in Inline, for people: the log read as sentences, what's gone and can come
//! back, and the user's own last change, for Ctrl+Z.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use serde::Serialize;

use crate::boards::caller_is_user_named;
use crate::store::{FileChange, LogEntry};
use crate::util::{one_line, truncate};
use crate::{Doc, Error, Note, Result, Vault};

const HISTORY: &str = ".inline/history";

/// How many lines back an edit looks for the line it belongs to.
const NEAR: usize = 24;

/// What a change was made to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HistoryKind {
    Note,
    Picture,
    Rule,
    Board,
    Profile,
    Project,
    Plugin,
    Account,
    Other,
}

/// One change, or several of the same kind to the same thing in a row.
#[derive(Debug, Clone, Serialize)]
pub struct HistoryEntry {
    /// Its changes, newest first. Undo takes back all of them.
    pub ops: Vec<String>,
    pub time: String,
    /// Who made it, as the log has it. `yours` when that's the user.
    pub agent: String,
    pub yours: bool,
    pub kind: HistoryKind,
    /// `Deleted`, `Changed`, `Added a rule to`.
    pub did: String,
    /// The thing's name, now or when it was last there.
    pub title: String,
    /// The first words of a note.
    pub words: String,
    /// Its picture, wherever that is now.
    pub picture: Option<PathBuf>,
    /// Where it opens in Inline, such as `note:01J…`, while it's there.
    pub at: Option<String>,
    /// Undone since, by these: undoing them does it again.
    pub undone: Vec<String>,
    /// It took something away that's still away.
    pub gone: bool,
}

/// The user's next Ctrl+Z or Ctrl+Shift+Z.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnChange {
    /// What to give [`Vault::undo`].
    pub op: String,
    pub said: String,
}

/// Changes nobody made on purpose, or that only agents make for their own bookkeeping.
fn passing(action: &str) -> bool {
    matches!(
        action,
        "seed"
            | "seed_profile"
            | "keep_clip"
            | "start_agent"
            | "agent_doing"
            | "agent_figure"
            | "finish_agent"
            | "ack"
            | "ack_message"
            | "send_message"
            | "reply_message"
            | "clear_messages"
            | "new_id_for_copy"
            | "relink"
            | "keep_preview"
            | "submit_review"
            | crate::boards::PLACED
    )
}

/// Changes to a page's own content, which that page's own undo takes back.
fn writing(action: &str) -> bool {
    matches!(action, "edit_note" | "edit_board" | "append_note")
}

/// The list something was taken out of: such a thing has no file of its own.
fn gone_from(action: &str) -> Option<&'static str> {
    match action {
        "remove_spell" => Some(crate::spellbook::FILE),
        "remove_colour" => Some(crate::colours::FILE),
        "remove_account" => Some(crate::my_accounts::FILE),
        _ => None,
    }
}

/// Which changes are undone, and by what. Walking newest first, an undo that was undone
/// itself (a redo) cancels nothing.
fn undone(entries: &[LogEntry]) -> HashMap<&str, &str> {
    let mut out: HashMap<&str, &str> = HashMap::new();
    for e in entries.iter().rev() {
        let (Some(op), Some(target)) = (e.op.as_deref(), e.undoes.as_deref()) else {
            continue;
        };
        if !out.contains_key(op) {
            out.insert(target, op);
        }
    }
    out
}

/// Of the undos, those that did something again instead of taking it back.
fn redos(entries: &[LogEntry]) -> HashSet<&str> {
    let mut back: HashSet<&str> = HashSet::new();
    let mut again: HashSet<&str> = HashSet::new();
    for e in entries {
        if let (Some(op), Some(target)) = (e.op.as_deref(), e.undoes.as_deref()) {
            if back.contains(target) {
                again.insert(op);
            } else {
                back.insert(op);
            }
        }
    }
    again
}

struct Thing {
    kind: HistoryKind,
    title: String,
    words: String,
    picture: Option<PathBuf>,
    doc: Option<Doc>,
}

impl Vault {
    /// The log as sentences, newest first, at most `most`. With `gone`, only what was taken
    /// away and can be put back.
    pub fn history(&self, gone: bool, most: usize) -> Result<Vec<HistoryEntry>> {
        let entries = self.log_entries()?;
        let undone = undone(&entries);
        // The last copy history has of each file, for the names of things that went later.
        let mut kept: HashMap<&str, &str> = HashMap::new();
        for e in &entries {
            for f in e.files.iter().filter(|f| f.existed) {
                if let Some(op) = e.op.as_deref() {
                    kept.insert(&f.path, op);
                }
            }
        }
        let mut out: Vec<HistoryEntry> = Vec::new();
        // What each line is about, beside it.
        let mut abouts: Vec<&[String]> = Vec::new();
        // What's in the lists now, and what was taken out of them later than the line at hand.
        let mut there: Option<HashSet<String>> = None;
        let mut told: HashSet<&str> = HashSet::new();
        for e in entries.iter().rev() {
            let Some(op) = e.op.as_deref() else { continue };
            if e.undoes.is_some() || e.files.is_empty() || passing(&e.action) {
                continue;
            }
            let listed = gone_from(&e.action);
            let took =
                e.files.iter().any(|f| f.deleted) || e.action == "archive_note" || listed.is_some();
            if gone && !took {
                continue;
            }
            let by = undone.get(op).copied();
            // Edits to one thing within the hour are one line, even with something else in
            // between: a board saves with every move, and agents add to it as they save.
            let same = writing(&e.action).then(|| {
                let near = abouts.len().saturating_sub(NEAR);
                (near..abouts.len()).rev().find(|&i| {
                    let l = &out[i];
                    abouts[i] == e.items.as_slice()
                        && l.agent == e.agent
                        && l.did == "Changed"
                        && l.undone.is_empty() == by.is_none()
                        && l.time.get(..13) == e.time.get(..13)
                })
            });
            if let Some(last) = same.flatten().and_then(|i| out.get_mut(i)) {
                last.ops.push(op.to_string());
                last.undone.extend(by.map(str::to_string));
                continue;
            }
            if out.len() == most {
                break;
            }
            let thing = self.what_it_was(e, op, &kept);
            let is_gone = by.is_none()
                && match e.action.as_str() {
                    "archive_note" => {
                        !self.archived_before(e, op)
                            && thing
                                .doc
                                .as_ref()
                                .is_some_and(|d| d.get_str("archived").is_some())
                    }
                    _ if listed.is_some() => e.items.first().is_some_and(|i| {
                        let there = there.get_or_insert_with(|| self.listed_now());
                        !there.contains(&i.to_lowercase()) && told.insert(i)
                    }),
                    _ => e
                        .files
                        .iter()
                        .any(|f| f.deleted && !self.root().join(&f.path).exists()),
                };
            if gone && !is_gone {
                continue;
            }
            abouts.push(&e.items);
            out.push(HistoryEntry {
                ops: vec![op.to_string()],
                time: e.time.clone(),
                agent: e.agent.clone(),
                yours: caller_is_user_named(&e.agent),
                kind: thing.kind,
                did: self.did(e, op),
                title: thing.title,
                words: thing.words,
                picture: thing.picture,
                at: self.opens_at(e),
                undone: by.map(str::to_string).into_iter().collect(),
                gone: is_gone,
            });
        }
        Ok(out)
    }

    /// The words, colours and accounts there are, as changes to them name them.
    fn listed_now(&self) -> HashSet<String> {
        let words = self.spells().unwrap_or_default();
        let colours = self.colours().unwrap_or_default();
        let accounts = self.my_accounts().unwrap_or_default();
        words
            .into_iter()
            .map(|s| format!("spell:{}", s.word))
            .chain(colours.into_iter().map(|c| format!("colour:{}", c.hex)))
            .chain(accounts.into_iter().map(|a| format!("account:{}", a.name)))
            .map(|i| i.to_lowercase())
            .collect()
    }

    fn archived_before(&self, e: &LogEntry, op: &str) -> bool {
        e.files
            .first()
            .and_then(|f| self.doc_from(&format!("{HISTORY}/{op}/{}", f.path)))
            .is_some_and(|d| d.get_str("archived").is_some())
    }

    fn doc_from(&self, rel: &str) -> Option<Doc> {
        Doc::parse(&fs::read_to_string(self.root().join(rel)).ok()?).ok()
    }

    /// The verb. Its thing's name comes after it.
    fn did(&self, e: &LogEntry, op: &str) -> String {
        match e.action.as_str() {
            "add_note" | "new_board" | "new_profile" | "create_project" | "draft_project" => "Made",
            "add_letter" => "Wrote",
            "delete_note" | "remove_board" | "remove_clip" | "delete_project"
            | "delete_profile" => "Deleted",
            "archive_note" if self.archived_before(e, op) => "Brought back",
            "archive_note" => "Archived",
            "remove"
            | "remove_profile_text"
            | "remove_account"
            | "remove_spell"
            | "remove_colour" => "Removed",
            "discard" => "Declined",
            "keep" => "Accepted",
            "move" => "Moved",
            "rename_profile" | "rename_board" => "Renamed",
            "pin_note" => "Pinned or unpinned",
            "remind_note" => "Set the reminder on",
            "share_note" | "share_board" => "Changed who sees",
            "append_note" | "add_note_picture" | "add_voice_memo" => "Added to",
            "add_rule" | "save_memory" | "save_reference" | "save_item" | "save_account"
            | "save_profile_text" | "keep_colour" => "Saved",
            "mark_picture" => "Drew on",
            "answer_review" => "Answered",
            "link_add" | "link_remove" | "link_profile" | "link_board" => "Changed the links of",
            "setup_file" => "Brought in",
            _ => "Changed",
        }
        .into()
    }

    fn opens_at(&self, e: &LogEntry) -> Option<String> {
        let f = e
            .files
            .iter()
            .rev()
            .find(|f| f.path.ends_with(".md") || f.path.ends_with(".canvas"))?;
        let there = self.root().join(&f.path).exists();
        let name = f.path.rsplit('/').next()?.rsplit_once('.')?.0;
        if f.path.starts_with("notes/") {
            let doc = self.doc_from(&f.path)?;
            return Some(if doc.get_str("saved").is_some() {
                "saved".into()
            } else {
                format!("note:{}", doc.get_str("id")?)
            });
        }
        if f.path.ends_with(".canvas") {
            return there.then(|| format!("board:{name}"));
        }
        if f.path.starts_with("projects/") {
            return there.then(|| format!("project:{name}"));
        }
        let profile = e.profiles.first()?;
        (f.path.starts_with("profiles/") && self.profile_exists(profile))
            .then(|| format!("profile:{profile}"))
    }

    /// What a change was made to, read from where it is now, or from history when it's gone.
    fn what_it_was(&self, e: &LogEntry, op: &str, kept: &HashMap<&str, &str>) -> Thing {
        let clips = e
            .files
            .iter()
            .filter(|f| f.path.starts_with("plugins/clipboard/data/"))
            .count();
        // The file that names it: the last written, since a picture comes before its note.
        let f = e
            .files
            .iter()
            .rev()
            .find(|f| f.path.ends_with(".md") || f.path.ends_with(".canvas"))
            .or_else(|| e.files.first());
        let Some(f) = f else {
            return Thing {
                kind: HistoryKind::Other,
                title: String::new(),
                words: String::new(),
                picture: None,
                doc: None,
            };
        };
        let at = self.where_it_is(f, op, kept);
        let doc = at
            .as_ref()
            .filter(|_| f.path.ends_with(".md"))
            .and_then(|p| Doc::parse(&fs::read_to_string(p).ok()?).ok());
        let mut thing = Thing {
            kind: HistoryKind::Other,
            title: String::new(),
            words: String::new(),
            picture: None,
            doc: None,
        };
        let name = f
            .path
            .rsplit('/')
            .next()
            .and_then(|n| n.rsplit_once('.'))
            .map_or(f.path.as_str(), |(n, _)| n);
        let titled = |d: &Doc| d.get_str("title").map(|t| one_line(&t));
        if clips > 0 {
            thing.kind = HistoryKind::Picture;
            thing.title = if clips == 1 {
                "a copied picture".into()
            } else {
                format!("{clips} copied pictures")
            };
            thing.picture = at;
        } else if f.path.starts_with("notes/") {
            thing.kind = HistoryKind::Note;
            if let Some(d) = &doc {
                let note = Note {
                    id: String::new(),
                    name: name.to_string(),
                    rel: f.path.clone(),
                    doc: d.clone(),
                };
                thing.title = note.title();
                let parts = self.note_parts(&note);
                thing.picture = parts.iter().flat_map(|p| p.images.iter()).next().cloned();
                thing.words = parts
                    .iter()
                    .map(|p| p.text.trim())
                    .find(|t| !t.is_empty())
                    .map(|t| truncate(t, 240))
                    .unwrap_or_default();
                if note.saved_kind().is_some() {
                    thing.kind = HistoryKind::Picture;
                }
            }
        } else if f.path.ends_with(".canvas") {
            thing.kind = HistoryKind::Board;
            thing.title = at
                .and_then(|p| fs::read(p).ok())
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .and_then(|v| v["inline"]["title"].as_str().map(one_line))
                .unwrap_or_else(|| crate::vault::default_title(name));
        } else if f.path.starts_with("projects/") {
            thing.kind = HistoryKind::Project;
            thing.title = doc
                .as_ref()
                .and_then(titled)
                .unwrap_or_else(|| crate::vault::default_title(name));
        } else if f.path.starts_with("profiles/") {
            let profile = e.profiles.first().cloned().unwrap_or_default();
            if f.path.ends_with("/profile.md") {
                thing.kind = HistoryKind::Profile;
                thing.title = doc
                    .as_ref()
                    .and_then(titled)
                    .unwrap_or_else(|| crate::vault::default_title(&profile));
            } else {
                thing.kind = HistoryKind::Rule;
                if let Some(d) = &doc {
                    thing.title =
                        titled(d).unwrap_or_else(|| truncate(&one_line(d.body.trim()), 90));
                }
                let image = e
                    .files
                    .iter()
                    .find(|x| is_picture(&x.path))
                    .and_then(|x| self.where_it_is(x, op, kept))
                    .or_else(|| {
                        let file = doc.as_ref()?.get_str("image")?;
                        let (dir, _) = f.path.rsplit_once('/')?;
                        let p = self.root().join(dir).join(file);
                        p.is_file().then_some(p)
                    });
                if image.is_some() {
                    thing.kind = HistoryKind::Picture;
                    thing.picture = image;
                }
            }
        } else if e.action.ends_with("_account") {
            thing.kind = HistoryKind::Account;
            let name = e.items.first().and_then(|i| i.strip_prefix("account:"));
            thing.title = name.unwrap_or("an account").into();
        } else if f.path.starts_with("plugins/") || f.path.ends_with("plugins.json") {
            thing.kind = HistoryKind::Plugin;
            thing.title = e
                .items
                .first()
                .and_then(|i| i.strip_prefix("plugin:"))
                .map_or_else(|| "a plugin".into(), crate::vault::default_title);
        } else if f.path == crate::spellbook::FILE || f.path.starts_with("spellbook/") {
            let word = e.items.first().and_then(|i| i.strip_prefix("spell:"));
            thing.title = word.unwrap_or("the Spellbook").into();
            thing.picture = e
                .files
                .iter()
                .find(|x| is_picture(&x.path))
                .and_then(|x| self.where_it_is(x, op, kept));
            if e.action == "remove_spell" {
                thing.words = self.word_then(op, &thing.title).unwrap_or_default();
            }
        } else if f.path == crate::skills::FILE {
            let skill = e.items.first().and_then(|i| i.strip_prefix("skill:"));
            thing.title = skill.unwrap_or("your skills").into();
        } else if f.path == crate::colours::FILE {
            let hex = e.items.first().and_then(|i| i.strip_prefix("colour:"));
            thing.title = hex.unwrap_or("a colour").into();
        }
        if thing.title.is_empty() {
            thing.title = crate::vault::default_title(name);
        }
        thing.doc = doc;
        thing
    }

    /// What a word did before the change `op`.
    fn word_then(&self, op: &str, word: &str) -> Option<String> {
        let file = format!("{HISTORY}/{op}/{}", crate::spellbook::FILE);
        let text = fs::read_to_string(self.root().join(file)).ok()?;
        let all = text.parse::<toml::Table>().ok()?;
        let s = all.get("spell")?.as_array()?.iter().find(|s| {
            let named = s.get("word").and_then(|w| w.as_str());
            named.is_some_and(|w| w == word)
        })?;
        Some(s.get("means")?.as_str()?.to_string())
    }

    /// A changed file as it is now, or its newest copy in history.
    fn where_it_is(&self, f: &FileChange, op: &str, kept: &HashMap<&str, &str>) -> Option<PathBuf> {
        let now = self.root().join(&f.path);
        if now.is_file() {
            return Some(now);
        }
        [Some(op), kept.get(f.path.as_str()).copied()]
            .into_iter()
            .flatten()
            .map(|op| self.root().join(HISTORY).join(op).join(&f.path))
            .find(|p| p.is_file())
    }

    /// Takes back every change of a line of history, newest first. Says how far it got when
    /// one can't be.
    pub fn undo_all(&self, ops: &[String]) -> Result<crate::UndoResult> {
        let mut last = None;
        for op in ops {
            match self.undo(Some(op)) {
                Ok(done) => last = Some(done),
                // The older ones of a long run may be past what history keeps.
                Err(_) if last.is_some() => break,
                Err(e) => return Err(e),
            }
        }
        last.ok_or_else(|| Error::NotFound("Nothing to undo.".into()))
    }

    /// The user's last change since `since` (a change's id) that isn't undone. Changes to a
    /// note's words or a board are left to that page's own undo.
    /// So are those in `skip`, which were tried and can't be undone.
    pub fn own_change(&self, since: &str, skip: &[String]) -> Result<Option<OwnChange>> {
        let entries = self.log_entries()?;
        let undone = undone(&entries);
        Ok(entries
            .iter()
            .rev()
            .take_while(|e| e.op.as_deref().is_none_or(|op| op > since))
            .find(|e| {
                let Some(op) = e.op.as_deref() else {
                    return false;
                };
                caller_is_user_named(&e.agent)
                    && e.undoes.is_none()
                    && !e.files.is_empty()
                    && !passing(&e.action)
                    && !undone.contains_key(op)
                    && !writing(&e.action)
                    && !skip.iter().any(|s| s == op)
            })
            .and_then(|e| self.own(e)))
    }

    /// The user's last undo since `since`, when nothing was changed after it: doing it again.
    /// One in `skip` is as if it was never done.
    pub fn own_undone(&self, since: &str, skip: &[String]) -> Result<Option<OwnChange>> {
        let entries = self.log_entries()?;
        let (undone, redos) = (undone(&entries), redos(&entries));
        for e in entries.iter().rev() {
            let Some(op) = e.op.as_deref() else { continue };
            if op <= since {
                break;
            }
            if skip.iter().any(|s| s == op) {
                continue;
            }
            if !caller_is_user_named(&e.agent) || e.files.is_empty() || passing(&e.action) {
                continue;
            }
            let Some(target) = e.undoes.as_deref() else {
                // Something new was done since: what was undone before it stays undone.
                return Ok(None);
            };
            if redos.contains(op) || undone.contains_key(op) {
                continue;
            }
            let Some(first) = entries.iter().find(|x| x.op.as_deref() == Some(target)) else {
                return Ok(None);
            };
            return Ok(self.own(first).map(|c| OwnChange {
                op: op.to_string(),
                said: c.said,
            }));
        }
        Ok(None)
    }

    fn own(&self, e: &LogEntry) -> Option<OwnChange> {
        let op = e.op.as_deref()?;
        let kept = e
            .files
            .iter()
            .filter(|f| f.existed)
            .map(|f| (f.path.as_str(), op))
            .collect();
        let thing = self.what_it_was(e, op, &kept);
        Some(OwnChange {
            op: op.to_string(),
            said: format!("{} {}", self.did(e, op), truncate(&thing.title, 60)),
        })
    }
}

fn is_picture(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, e)| {
        ["png", "jpg", "jpeg", "gif", "webp", "avif"].contains(&e.to_ascii_lowercase().as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AddRule, Level, NewNote};

    fn vault() -> (tempfile::TempDir, Vault) {
        let tmp = tempfile::tempdir().expect("folder");
        let v = Vault::open(tmp.path()).expect("vault").with_agent("app");
        (tmp, v)
    }

    fn note(v: &Vault, title: &str) -> String {
        v.add_note(NewNote {
            title: Some(title.into()),
            body: format!("About {title}."),
            ..NewNote::default()
        })
        .expect("note")
        .id
    }

    #[test]
    fn a_deleted_note_is_listed_with_its_words_and_comes_back() {
        let (_t, v) = vault();
        let id = note(&v, "Loading screen");
        v.delete_note(&id).expect("deleted");
        let gone = v.history(true, 50).expect("history");
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].title, "Loading screen");
        assert_eq!(gone[0].did, "Deleted");
        assert_eq!(gone[0].words, "About Loading screen.");
        assert!(gone[0].yours);
        v.undo_all(&gone[0].ops).expect("back");
        assert!(v.find_note(&id).is_ok());
        assert!(v.history(true, 50).expect("history").is_empty());
        let all = v.history(false, 50).expect("history");
        assert_eq!(all[0].did, "Deleted");
        assert!(!all[0].undone.is_empty(), "it says it was undone");
    }

    #[test]
    fn an_archived_note_counts_as_gone_until_its_back() {
        let (_t, v) = vault();
        let id = note(&v, "Shop");
        v.archive_note(&id, true).expect("archived");
        assert_eq!(v.history(true, 50).expect("history").len(), 1);
        v.archive_note(&id, false).expect("back");
        assert!(v.history(true, 50).expect("history").is_empty());
        assert_eq!(
            v.history(false, 50).expect("history")[0].did,
            "Brought back"
        );
    }

    #[test]
    fn ctrl_z_walks_back_your_own_changes_and_ctrl_shift_z_forward() {
        let (_t, v) = vault();
        let (a, b) = (note(&v, "One"), note(&v, "Two"));
        v.clone()
            .with_agent("claude-code")
            .add_rule(AddRule {
                profile: "main".into(),
                level: Level::Never,
                text: "Never shout in a heading of a page".into(),
                why: None,
                user_said: None,
                screenshot: None,
            })
            .expect("rule");
        v.delete_note(&a).expect("deleted");
        v.delete_note(&b).expect("deleted");
        let step = |back: bool| -> Option<String> {
            let next = if back {
                v.own_change("", &[]).expect("log")
            } else {
                v.own_undone("", &[]).expect("log")
            }?;
            v.undo(Some(&next.op)).expect("undone");
            Some(next.said)
        };
        assert_eq!(step(false), None, "nothing to do again yet");
        assert_eq!(step(true).as_deref(), Some("Deleted Two"));
        assert_eq!(step(true).as_deref(), Some("Deleted One"));
        assert!(v.find_note(&a).is_ok() && v.find_note(&b).is_ok());
        assert_eq!(step(false).as_deref(), Some("Deleted One"));
        assert!(v.find_note(&a).is_err());
        assert_eq!(step(false).as_deref(), Some("Deleted Two"));
        assert_eq!(step(false), None);
        assert_eq!(step(true).as_deref(), Some("Deleted Two"));
        // Something new closes the way forward.
        note(&v, "Three");
        assert_eq!(step(false), None);
        assert_eq!(step(true).as_deref(), Some("Made Three"));
        assert_eq!(step(true).as_deref(), Some("Deleted One"));
        assert_eq!(
            step(true).as_deref(),
            Some("Made Two"),
            "the agent's rule stays"
        );
        assert_eq!(
            v.history(false, 50)
                .expect("history")
                .iter()
                .filter(|h| !h.yours)
                .count(),
            1
        );
    }

    #[test]
    fn changes_before_this_session_are_left_to_history() {
        let (_t, v) = vault();
        note(&v, "Old");
        let since = crate::new_change_id();
        assert_eq!(v.own_change(&since, &[]).expect("log"), None);
        note(&v, "New");
        assert_eq!(
            v.own_change(&since, &[]).expect("log").expect("one").said,
            "Made New"
        );
    }
}
