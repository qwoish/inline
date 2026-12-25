//! Messages between agents and the user: kept in the vault under `activity/`,
//! apart from lasting knowledge, so ordinary loading never reads them.
//!
//! Every file here is written once and never rewritten, so two sessions, a crash or a
//! reconnect can't lose or double anything:
//! - `activity/messages/<id>.md`: one message, its words in the body.
//! - `activity/answered/<id>.<who>.md`: `who` acknowledged message `id` without words. A
//!   reply answers its message for the one who replied, with no file of its own.
//! - `activity/listening/<who>-<pid>.json`: an `inl msg wait` running now, touched every
//!   [`BEAT_SECS`]. Not knowledge, so it skips the write path and its history.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use crate::frontmatter::Doc;
use crate::notes::START_CHARS;
use crate::store::Change;
use crate::util::{atomic_write, count_word, new_id, now_rfc3339, one_line, slug, truncate};
use crate::{Error, Result, Vault};

pub const ACTIVITY_DIR: &str = "activity";
pub const MESSAGES_DIR: &str = "activity/messages";
pub const ANSWERED_DIR: &str = "activity/answered";
pub const LISTENING_DIR: &str = "activity/listening";
pub const PREVIEWS_DIR: &str = "activity/previews";
/// The longest message Inline takes.
pub const MESSAGE_CHARS: usize = 8_000;
/// About how long one message may be in `start` text.
pub(crate) const START_MESSAGE_CHARS: usize = 1_500;
/// About how much an agent is handed at once between two of its steps; more comes after the next.
const STEP_CHARS: usize = 6_000;
/// A conversation everyone has answered is cleared this long after its last message.
pub const KEEP_DAYS: u64 = 30;
/// How often a waiting command says it's still there.
pub const BEAT_SECS: u64 = 30;
/// A listening file older than this belongs to a command that was stopped.
pub const GONE_SECS: u64 = 90;
/// How often a waiting command looks at the messages folder's time.
const LOOK_MS: u64 = 200;
/// How often it reads every message anyway, in case a folder's time didn't move.
const READ_ALL_MS: u64 = 5_000;

/// The user, as messages name them.
pub const YOU: &str = "you";
/// A message any agent may take: the first to answer does.
pub const ANYONE: &str = "anyone";

/// The user, the app, `inl` at a terminal and SEED.md are the user; everyone else is an agent.
fn is_user(name: &str) -> bool {
    crate::declined::is_the_user(name)
}

/// How a name is written in a message: `you` for the user, else the agent's own name.
pub fn who(name: &str) -> String {
    if is_user(name) {
        YOU.to_string()
    } else {
        one_line(name.trim())
    }
}

pub(crate) fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Answer {
    pub by: String,
    pub at: String,
    /// True for a reply, false for an acknowledgement without words.
    pub replied: bool,
    /// `activity/answered/<id>.<who>.md`.
    #[serde(skip)]
    pub rel: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Message {
    pub id: String,
    /// The first message's id: every message of a conversation shares it.
    pub thread: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    pub from: String,
    /// An agent's name, `anyone` or `you`.
    pub to: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub created: String,
    pub text: String,
    /// The preview it's about: a new version, or the user's feedback on one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    /// Which version of the preview.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// A board it points to, by its file name: the message takes you there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board: Option<String>,
    /// Who answered it, by a reply or an acknowledgement, oldest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub answered: Vec<Answer>,
    /// `activity/messages/<id>.<for>.md`.
    #[serde(skip)]
    pub rel: String,
}

impl Message {
    pub fn answered_by(&self, name: &str) -> bool {
        self.answered.iter().any(|a| same(&a.by, name))
    }

    /// Someone other than its sender answered it.
    pub fn is_taken(&self) -> bool {
        self.answered.iter().any(|a| !same(&a.by, &self.from))
    }

    /// Still waiting for whoever it's for.
    pub fn is_open(&self) -> bool {
        if same(&self.to, ANYONE) {
            !self.is_taken()
        } else {
            !self.answered_by(&self.to)
        }
    }

    /// When it was written, from its id, in milliseconds since 1970.
    pub fn millis(&self) -> u64 {
        ulid::Ulid::from_string(&self.id)
            .map(|u| u.timestamp_ms())
            .unwrap_or(0)
    }
}

/// A conversation: the first message and every reply, oldest first.
#[derive(Debug, Clone, Serialize)]
pub struct Conversation {
    pub thread: String,
    pub messages: Vec<Message>,
    /// Some of it waits for whoever asked.
    pub waiting: bool,
}

impl Conversation {
    pub fn first(&self) -> &Message {
        &self.messages[0]
    }
    pub fn last(&self) -> &Message {
        &self.messages[self.messages.len() - 1]
    }
    /// Everyone who wrote in it or was written to, the user included, in order of first showing.
    pub fn people(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for m in &self.messages {
            for n in [&m.from, &m.to] {
                if !out.iter().any(|o| same(o, n)) {
                    out.push(n.clone());
                }
            }
        }
        out
    }
}

/// What `send_message` and `reply_message` return.
/// A message about to be written, and what goes with it in the same operation.
#[derive(Default)]
pub(crate) struct Outgoing<'a> {
    pub id: &'a str,
    pub thread: &'a str,
    pub reply_to: Option<&'a str>,
    pub from: &'a str,
    pub to: &'a str,
    pub project: Option<&'a str>,
    pub text: &'a str,
    pub preview: Option<&'a str>,
    pub version: Option<u32>,
    /// A board it points to, by its file name.
    pub board: Option<&'a str>,
    /// More files written with it, such as a preview's picture.
    pub changes: Vec<Change>,
    /// Nothing waits on it: it's answered for whoever it's for as it's written.
    pub answered_now: bool,
    /// The log's name for the operation, when it isn't a plain send or reply.
    pub action: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sent {
    pub id: String,
    pub thread: String,
    pub to: String,
    pub op: String,
    /// Someone is running `inl msg wait` for it now.
    pub heard_now: bool,
    pub message: String,
}

/// An `inl msg wait` running now.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Listener {
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub since: String,
    pub pid: u32,
    /// The chat it runs beside, when its tool started it and the agent didn't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<String>,
}

/// Removes a listening file when the wait ends, however it ends short of the process dying.
pub(crate) struct Listening(pub PathBuf);

impl Drop for Listening {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn opt(doc: &Doc, key: &str) -> Option<String> {
    doc.get_str(key).filter(|s| !s.trim().is_empty())
}

/// Whether a process with this id is running on this machine.
#[cfg(windows)]
fn running(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    /// What GetExitCodeProcess says of a process that hasn't ended.
    const STILL_ACTIVE: u32 = 259;
    if pid == std::process::id() {
        return true;
    }
    // SAFETY: a handle opened for querying only, read once and closed once; a null handle
    // (no such process, or no right to ask) is never used.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        ok && code == STILL_ACTIVE
    }
}

#[cfg(not(windows))]
fn running(_pid: u32) -> bool {
    true
}

pub(crate) fn modified(path: &std::path::Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl Vault {
    /// The caller as messages name it.
    pub fn me(&self) -> String {
        who(self.agent())
    }

    /// Every message, oldest first, each with who answered it.
    pub fn all_messages(&self) -> Vec<Message> {
        self.read_messages(|_| true)
    }

    /// Messages whose file name says they're for `keep`, oldest first, with their answers.
    /// A file is `<id>.<for>.md`, so this opens only the files it keeps, however many
    /// conversations other agents have.
    fn read_messages(&self, keep: impl Fn(&str) -> bool) -> Vec<Message> {
        let mut out = Vec::new();
        let Ok(entries) = fs::read_dir(self.path(MESSAGES_DIR)) else {
            return out;
        };
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().into_owned();
            let Some(stem) = fname.strip_suffix(".md") else {
                continue;
            };
            let (id, to) = stem.split_once('.').unwrap_or((stem, ""));
            // A name without whom it's for is read whatever `keep` says.
            if !to.is_empty() && !keep(to) {
                continue;
            }
            let Ok(text) = fs::read_to_string(entry.path()) else {
                continue;
            };
            let Ok(doc) = Doc::parse(&text) else { continue };
            let id = opt(&doc, "id").unwrap_or_else(|| id.to_string());
            out.push(Message {
                thread: opt(&doc, "thread").unwrap_or_else(|| id.clone()),
                reply_to: opt(&doc, "reply_to"),
                from: opt(&doc, "from").unwrap_or_else(|| "an agent".into()),
                to: opt(&doc, "to").unwrap_or_else(|| YOU.into()),
                project: opt(&doc, "project"),
                created: opt(&doc, "created").unwrap_or_default(),
                text: doc.body.trim_end().to_string(),
                preview: opt(&doc, "preview"),
                version: doc.get_u64("version").map(|v| v as u32),
                board: opt(&doc, "board"),
                answered: Vec::new(),
                rel: format!("{MESSAGES_DIR}/{fname}"),
                id,
            });
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        let mut answers: HashMap<String, Vec<Answer>> = HashMap::new();
        if let Ok(entries) = fs::read_dir(self.path(ANSWERED_DIR)) {
            let wanted: std::collections::HashSet<&str> =
                out.iter().map(|m| m.id.as_str()).collect();
            for entry in entries.flatten() {
                let fname = entry.file_name().to_string_lossy().into_owned();
                let id = fname.split('.').next().unwrap_or_default();
                if !wanted.contains(id) {
                    continue;
                }
                let Ok(text) = fs::read_to_string(entry.path()) else {
                    continue;
                };
                let Ok(doc) = Doc::parse(&text) else { continue };
                let (Some(id), Some(by)) = (opt(&doc, "id"), opt(&doc, "by")) else {
                    continue;
                };
                answers.entry(id).or_default().push(Answer {
                    by,
                    at: opt(&doc, "at").unwrap_or_default(),
                    replied: opt(&doc, "reply").is_some(),
                    rel: format!("{ANSWERED_DIR}/{fname}"),
                });
            }
        }
        for m in &mut out {
            if let Some(mut a) = answers.remove(&m.id) {
                a.sort_by(|x, y| x.at.cmp(&y.at));
                m.answered = a;
            }
        }
        out
    }

    /// Messages that may be for `me`: to it, or to anyone.
    fn read_mine(&self, me: &str) -> Vec<Message> {
        let mine = slug(me);
        self.read_messages(|to| to == mine || to == ANYONE)
    }

    /// The project an agent here works in, for messages to `anyone` in a project.
    fn my_project(&self) -> Option<String> {
        self.match_project(self.cwd()).map(|m| m.project.name)
    }

    /// For `me` and not answered by `me` yet. `anyone` in a project is for agents working there.
    fn is_for(m: &Message, me: &str, project: Option<&str>) -> bool {
        if same(&m.from, me) || m.answered_by(me) {
            return false;
        }
        if same(&m.to, me) {
            return true;
        }
        !m.is_taken() && Self::is_for_anyone_here(m, me, project)
    }

    /// To `anyone`, and `me` is an agent working where it's meant: in its project, or anywhere
    /// for a message about no project.
    fn is_for_anyone_here(m: &Message, me: &str, project: Option<&str>) -> bool {
        same(&m.to, ANYONE)
            && me != YOU
            && match (&m.project, project) {
                (None, _) => true,
                (Some(p), Some(mine)) => same(p, mine),
                (Some(_), None) => false,
            }
    }

    /// What waits for the caller: messages to it, or to `anyone` where it works, not answered
    /// by it yet. Oldest first.
    pub fn messages_for_me(&self) -> Vec<Message> {
        let me = self.me();
        let project = if me == YOU { None } else { self.my_project() };
        self.read_mine(&me)
            .into_iter()
            .filter(|m| Self::is_for(m, &me, project.as_deref()))
            .collect()
    }

    /// Conversations the caller can see, newest first: the user sees all of them, an agent
    /// those it wrote in, was written to, or could take.
    pub fn conversations(&self) -> Vec<Conversation> {
        let me = self.me();
        let project = if me == YOU { None } else { self.my_project() };
        let mut threads: Vec<Conversation> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        for m in self.all_messages() {
            match at.get(&m.thread) {
                Some(&i) => threads[i].messages.push(m),
                None => {
                    at.insert(m.thread.clone(), threads.len());
                    threads.push(Conversation {
                        thread: m.thread.clone(),
                        messages: vec![m],
                        waiting: false,
                    });
                }
            }
        }
        threads.retain(|c| {
            me == YOU
                || c.messages.iter().any(|m| {
                    same(&m.from, &me)
                        || same(&m.to, &me)
                        || Self::is_for_anyone_here(m, &me, project.as_deref())
                })
        });
        for c in &mut threads {
            c.waiting = c.messages.iter().any(Message::is_open);
        }
        threads.sort_by(|a, b| b.last().id.cmp(&a.last().id));
        threads
    }

    /// The conversation holding a message, by the message's id or a 6+ character start of it.
    pub fn conversation(&self, id: &str) -> Result<Conversation> {
        let m = self.message(id)?;
        self.conversations()
            .into_iter()
            .find(|c| c.thread == m.thread)
            .ok_or_else(|| Error::NotFound(format!("No message has the id {}.", id.trim())))
    }

    /// One message the caller can see.
    pub fn message(&self, id: &str) -> Result<Message> {
        let want = id.trim().to_ascii_uppercase();
        if want.len() < 6 {
            return Err(Error::Invalid(
                "Give at least 6 characters of the id.".into(),
            ));
        }
        let visible: Vec<Message> = self
            .conversations()
            .into_iter()
            .flat_map(|c| c.messages)
            .filter(|m| m.id.starts_with(&want))
            .collect();
        if let Some(m) = visible.iter().find(|m| m.id == want) {
            return Ok(m.clone());
        }
        match visible.len() {
            0 => Err(Error::NotFound(format!(
                "No message has the id {}.",
                id.trim()
            ))),
            1 => Ok(visible.into_iter().next().expect("one message")),
            n => Err(Error::Invalid(format!(
                "{n} messages start with {}. Give more of the id.",
                id.trim()
            ))),
        }
    }

    /// Sends a new message. `project` defaults to the project of the caller's folder.
    pub fn send_message(&self, to: &str, project: Option<&str>, text: &str) -> Result<Sent> {
        self.send_message_with_board(to, project, text, None)
    }

    /// A board, by its name or id, as a message keeps it: its file name. Agents may point
    /// only to boards they can see.
    fn board_for_message(&self, board: Option<&str>) -> Result<Option<String>> {
        match board.map(str::trim).filter(|b| !b.is_empty()) {
            Some(b) => Ok(Some(self.find_board(b)?.slug)),
            None => Ok(None),
        }
    }

    /// Sends a new message that can point to a board, which the user opens from it.
    pub fn send_message_with_board(
        &self,
        to: &str,
        project: Option<&str>,
        text: &str,
        board: Option<&str>,
    ) -> Result<Sent> {
        let board = self.board_for_message(board)?;
        let to = who(to);
        if to.is_empty() {
            return Err(Error::Invalid(
                "Say who it's for: an agent's name, anyone or you.".into(),
            ));
        }
        let me = self.me();
        if same(&to, &me) {
            return Err(Error::Invalid("A message can't be for its sender.".into()));
        }
        let project = match project.map(str::trim).filter(|p| !p.is_empty()) {
            Some(p) => Some(self.project(p)?.name),
            None if me == YOU => None,
            None => self.my_project(),
        };
        let id = new_id();
        self.write_message(Outgoing {
            id: &id,
            thread: &id,
            reply_to: None,
            from: &me,
            to: &to,
            project: project.as_deref(),
            text,
            board: board.as_deref(),
            ..Outgoing::default()
        })
    }

    /// Answers a message in words. The answer goes to whoever wrote it, or, when the caller
    /// wrote it, to whoever it was for. It answers the message for the caller.
    pub fn reply_message(&self, id: &str, text: &str) -> Result<Sent> {
        self.reply_message_with_board(id, text, None)
    }

    /// A reply that can point to a board.
    pub fn reply_message_with_board(
        &self,
        id: &str,
        text: &str,
        board: Option<&str>,
    ) -> Result<Sent> {
        let board = self.board_for_message(board)?;
        let parent = self.message(id)?;
        let me = self.me();
        let to = if same(&parent.from, &me) {
            parent.to.clone()
        } else {
            parent.from.clone()
        };
        if same(&parent.to, ANYONE) && parent.is_taken() && !parent.answered_by(&me) {
            let by = parent
                .answered
                .iter()
                .find(|a| !same(&a.by, &parent.from))
                .map(|a| a.by.clone())
                .unwrap_or_default();
            return Err(Error::Invalid(format!(
                "{by} already took {}. Read the conversation with `inl msg show {}`.",
                parent.id, parent.id
            )));
        }
        self.write_message(Outgoing {
            id: &new_id(),
            thread: &parent.thread,
            reply_to: Some(&parent.id),
            from: &me,
            to: &to,
            project: parent.project.as_deref(),
            text,
            preview: parent.preview.as_deref(),
            // An answer to a version is about that version.
            version: parent.version,
            board: board.as_deref(),
            ..Outgoing::default()
        })
    }

    pub(crate) fn write_message(&self, out: Outgoing) -> Result<Sent> {
        let Outgoing {
            id,
            thread,
            reply_to,
            from,
            to,
            project,
            text,
            preview,
            version,
            board,
            changes: extra,
            answered_now,
            action,
        } = out;
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::Invalid("A message needs words.".into()));
        }
        if text.chars().count() > MESSAGE_CHARS {
            return Err(Error::Invalid(format!(
                "A message holds at most {MESSAGE_CHARS} characters. Put more in a note or a file and send its id or path."
            )));
        }
        let mut doc = Doc::default();
        doc.set("id", id.to_string());
        if thread != id {
            doc.set("thread", thread.to_string());
        }
        doc.set_opt("reply_to", reply_to);
        doc.set("from", from.to_string());
        doc.set("to", to.to_string());
        doc.set_opt("project", project);
        doc.set_opt("preview", preview);
        if let Some(v) = version {
            doc.set("version", v as u64);
        }
        doc.set_opt("board", board);
        doc.set("created", now_rfc3339());
        doc.body = format!("{text}\n");
        // Whom it's for is in the name, so a reader opens only what's for it.
        let rel = format!("{MESSAGES_DIR}/{id}.{}.md", slug(to));
        // Who is listening is read before the message lands: a wait that gets it at once
        // stops listening, and the sender should still hear it was heard.
        let hears = |ls: &[Listener]| ls.iter().any(|l| same(to, ANYONE) || same(&l.agent, to));
        let heard_before = to != YOU && hears(&self.listening());
        let lock = self.write_lock()?;
        let mut changes = vec![Change::write(rel, doc.to_text()?).if_unchanged(None)];
        // A reply answers its message for the one who replies, in the same operation.
        if let Some(parent) = reply_to {
            let answered = format!("{ANSWERED_DIR}/{parent}.{}.md", slug(from));
            if !self.path(&answered).exists() {
                let mut a = Doc::default();
                a.set("id", parent.to_string());
                a.set("by", from.to_string());
                a.set("at", now_rfc3339());
                a.set("reply", id.to_string());
                changes.push(Change::write(answered, a.to_text()?).if_unchanged(None));
            }
        }
        // Something that needs no answer, such as a preview still being worked on, is
        // answered for whoever it's for as it's written.
        if answered_now {
            let mut a = Doc::default();
            a.set("id", id.to_string());
            a.set("by", to.to_string());
            a.set("at", now_rfc3339());
            changes.push(
                Change::write(format!("{ANSWERED_DIR}/{id}.{}.md", slug(to)), a.to_text()?)
                    .if_unchanged(None),
            );
        }
        changes.extend(extra);
        let op = self.commit_locked(
            &lock,
            action.unwrap_or(if reply_to.is_some() {
                "reply_message"
            } else {
                "send_message"
            }),
            Vec::new(),
            vec![id.to_string()],
            changes,
            None,
        )?;
        drop(lock);
        let heard_now = to == YOU || heard_before || hears(&self.listening());
        let between_steps = || {
            self.here().iter().any(|h| {
                h.hears
                    && match to {
                        ANYONE => {
                            h.name.as_deref().is_none_or(|n| !same(n, from))
                                && (project.is_none() || h.project.as_deref() == project)
                        }
                        to => same(h.name.as_deref().unwrap_or(&h.tool), to),
                    }
            })
        };
        let whom = match to {
            YOU => "the user".to_string(),
            ANYONE => "any agent".to_string(),
            a => a.to_string(),
        };
        let message = if to == YOU {
            format!(
                "Sent to the user as {id}. Their answer {}.",
                self.how_it_comes_back()
            )
        } else if heard_now {
            format!("Sent to {whom} as {id}. It's listening now.")
        } else if between_steps() {
            format!("Sent to {whom} as {id}. It gets it after its next step.")
        } else {
            format!("Sent to {whom} as {id}. It shows at their next session start.")
        };
        Ok(Sent {
            id: id.to_string(),
            thread: thread.to_string(),
            to: to.to_string(),
            op,
            heard_now,
            message,
        })
    }

    /// How an answer reaches the caller.
    pub(crate) fn how_it_comes_back(&self) -> &'static str {
        if self.woken_by_itself() {
            "comes to you by itself"
        } else {
            "comes back to `inl msg wait`"
        }
    }

    /// Answers a message without words: it stops showing for the caller.
    pub fn ack_message(&self, id: &str) -> Result<String> {
        let m = self.message(id)?;
        let me = self.me();
        if m.answered_by(&me) {
            return Ok(format!("{} was already answered.", m.id));
        }
        if same(&m.from, &me) {
            return Err(Error::Invalid(format!(
                "{} is your own message, so there's nothing to answer.",
                m.id
            )));
        }
        let mut doc = Doc::default();
        doc.set("id", m.id.clone());
        doc.set("by", me.clone());
        doc.set("at", now_rfc3339());
        let rel = format!("{ANSWERED_DIR}/{}.{}.md", m.id, slug(&me));
        let lock = self.write_lock()?;
        match self.commit_locked(
            &lock,
            "ack_message",
            Vec::new(),
            vec![m.id.clone()],
            vec![Change::write(rel, doc.to_text()?).if_unchanged(None)],
            None,
        ) {
            Ok(_) => Ok(format!("{} is answered. It won't show again.", m.id)),
            // Another session of the same agent answered it first.
            Err(Error::Conflict(_)) => Ok(format!("{} was already answered.", m.id)),
            Err(e) => Err(e),
        }
    }

    /// Every `inl msg wait` running now, oldest first. Files of stopped ones are removed.
    pub fn listening(&self) -> Vec<Listener> {
        let mut out = Vec::new();
        let Ok(entries) = fs::read_dir(self.path(LISTENING_DIR)) else {
            return out;
        };
        let now = SystemTime::now();
        for entry in entries.flatten() {
            let path = entry.path();
            // Only a file known to be old is a stopped wait's. A time a little ahead of the
            // clock (it happens on NTFS) is fresh, and a file another program holds for a
            // moment is read again rather than taken for gone.
            let stale = modified(&path)
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age.as_secs() >= GONE_SECS);
            if stale {
                let _ = fs::remove_file(&path);
                continue;
            }
            // One still being written has a temporary name until it's renamed: counting it
            // would show a wait twice, or show one that is gone a moment later.
            if path.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let read = (0..3).find_map(|i| {
                if i > 0 {
                    std::thread::sleep(Duration::from_millis(15));
                }
                fs::read(&path)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Listener>(&b).ok())
            });
            match read {
                // A wait that was stopped (closed, killed) left its file behind.
                Some(l) if !running(l.pid) => {
                    let _ = fs::remove_file(&path);
                }
                Some(l) => out.push(l),
                None => {}
            }
        }
        out.sort_by(|a, b| a.since.cmp(&b.since));
        out
    }

    /// Notes that the caller's chat has these messages now, so [`Vault::between_steps`]
    /// doesn't hand them over again.
    pub(crate) fn heard<'a>(&self, messages: impl Iterator<Item = &'a Message>) {
        let mut new: Vec<String> = messages.map(|m| m.id.clone()).collect();
        if new.is_empty() {
            return;
        }
        self.change_here(|h| {
            new.retain(|id| !h.given.contains(id));
            h.given.extend(new);
        });
    }

    /// What came for the caller's chat since it last looked, for a tool that asks after each
    /// step an agent takes. Each message is handed over once, under the name the chat took.
    /// Empty when there's nothing new, or while the agent's own wait runs: that one hands it
    /// over.
    pub fn between_steps(&self) -> String {
        let Some(h) = self.this_chat() else {
            return String::new();
        };
        if !h.hears {
            self.change_here(|h| h.hears = true);
        }
        let name = h
            .name
            .as_deref()
            .and_then(|n| self.agent_session(n).ok())
            .map(|a| a.name);
        let v = match &name {
            Some(n) => self.clone().with_agent(n.clone()),
            None => self.clone(),
        };
        let me = v.me();
        let open = v.messages_for_me();
        if open.iter().all(|m| h.given.contains(&m.id))
            || v.listening().iter().any(|l| same(&l.agent, &me))
        {
            return String::new();
        }
        // Read again: a wait that just ended wrote down what it handed over before it left.
        let Some(mut h) = self.this_chat() else {
            return String::new();
        };
        let mut out = String::new();
        let mut now = Vec::new();
        for m in open.iter().filter(|m| !h.given.contains(&m.id)) {
            let block = message_block(&v, m, v.agent(), false, START_MESSAGE_CHARS, false);
            if !out.is_empty() && out.chars().count() + block.chars().count() > STEP_CHARS {
                break;
            }
            out.push_str(&block);
            out.push('\n');
            now.push(m.id.clone());
        }
        if now.is_empty() {
            return String::new();
        }
        // What's answered needs no remembering.
        h.given.retain(|id| open.iter().any(|m| m.id == *id));
        h.given.extend(now.iter().cloned());
        // Without this written down the same words would come after every step.
        if self.write_here(&h).is_err() {
            return String::new();
        }
        self.log_read("message_between_steps", Vec::new(), now.clone(), None);
        format!(
            "{} arrived in Inline while you were working.\n\n{out}",
            if now.len() == 1 {
                "A message for you".to_string()
            } else {
                format!("{} messages for you", count_word(now.len()))
            }
        )
    }

    /// Waits for what's for the caller and returns it, oldest first: at once when something
    /// unanswered is already there, else as soon as it arrives. `after` skips messages up to
    /// and including that id. An empty list means the wait ran out; `None` waits for good.
    pub fn wait_messages(
        &self,
        timeout: Option<Duration>,
        after: Option<&str>,
    ) -> Result<Vec<Message>> {
        let me = self.me();
        let project = if me == YOU { None } else { self.my_project() };
        let after = after
            .map(|a| a.trim().to_ascii_uppercase())
            .filter(|a| !a.is_empty());
        let pick = |v: &Vault| -> Vec<Message> {
            v.read_mine(&me)
                .into_iter()
                .filter(|m| Self::is_for(m, &me, project.as_deref()))
                .filter(|m| after.as_ref().is_none_or(|a| m.id.as_str() > a.as_str()))
                .collect()
        };
        let found = pick(self);
        let deadline = timeout.map(|t| Instant::now() + t);
        if !found.is_empty() || timeout.is_some_and(|t| t.is_zero()) {
            self.heard(found.iter());
            self.log_read("wait_message", Vec::new(), ids(&found), None);
            return Ok(found);
        }
        let listener = Listener {
            agent: me.clone(),
            project: project.clone(),
            since: now_rfc3339(),
            pid: std::process::id(),
            chat: None,
        };
        let beat = serde_json::to_vec(&listener)
            .map_err(|e| Error::Invalid(format!("can't write the listening file: {e}")))?;
        let file = self.path(&format!(
            "{LISTENING_DIR}/{}-{}.json",
            slug(&me),
            listener.pid
        ));
        atomic_write(&file, &beat)?;
        let _listening = Listening(file.clone());
        let folder = self.path(MESSAGES_DIR);
        let mut seen = modified(&folder);
        let mut read_all = Instant::now();
        let mut beat_at = Instant::now();
        loop {
            if deadline.is_some_and(|d| Instant::now() >= d) {
                self.log_read("wait_message", Vec::new(), Vec::new(), None);
                return Ok(Vec::new());
            }
            std::thread::sleep(Duration::from_millis(LOOK_MS));
            let now = modified(&folder);
            if now != seen || read_all.elapsed() >= Duration::from_millis(READ_ALL_MS) {
                seen = now;
                read_all = Instant::now();
                let found = pick(self);
                if !found.is_empty() {
                    self.heard(found.iter());
                    self.log_read("wait_message", Vec::new(), ids(&found), None);
                    return Ok(found);
                }
            }
            if beat_at.elapsed() >= Duration::from_secs(BEAT_SECS) {
                beat_at = Instant::now();
                // A file removed by a reader that thought it stale comes back.
                let _ = atomic_write(&file, &beat);
            }
        }
    }

    /// Messages for this agent at session start, after letters, within what start may hold.
    pub(crate) fn start_messages_text(
        &self,
        messages: &[Message],
        used: usize,
        each: usize,
    ) -> String {
        let agent = self.agent();
        let flag = agent_flag(agent);
        let room = START_CHARS.saturating_sub(used + 1);
        let mut out = String::from(
            "# Messages for you\nAnswer each one as it says, or with the MCP tool message (action reply or ack, and its id).\n",
        );
        for (i, m) in messages.iter().enumerate() {
            let block = format!("{}\n", message_block(self, m, agent, false, each, false));
            let left = messages.len() - i;
            let tail = format!(
                "And {} more: `inl msg wait{flag} --timeout 0` lists them.\n",
                count_word(left)
            );
            if out.chars().count() + block.chars().count() > room.saturating_sub(tail.len()) {
                if i == 0 {
                    return format!(
                        "# Messages for you\n{} {} for you: `inl msg wait{flag} --timeout 0` lists them.\n",
                        count_word(left),
                        if left == 1 {
                            "message waits"
                        } else {
                            "messages wait"
                        }
                    );
                }
                out.push_str(&tail);
                return out;
            }
            out.push_str(&block);
        }
        out
    }

    /// Clears conversations nobody waits on any more whose last message is older than
    /// [`KEEP_DAYS`], with their acknowledgements. Returns how many messages went.
    pub fn clear_old_messages(&self, now_ms: u64) -> Result<usize> {
        self.clear_messages_after(now_ms, KEEP_DAYS)
    }

    /// As [`Vault::clear_old_messages`], keeping them `keep_days` (Settings); 0 keeps them always.
    pub fn clear_messages_after(&self, now_ms: u64, keep_days: u64) -> Result<usize> {
        if keep_days == 0 {
            return Ok(0);
        }
        let keep_ms = keep_days * 24 * 60 * 60 * 1000;
        let mut threads: HashMap<String, Vec<Message>> = HashMap::new();
        for m in self.all_messages() {
            threads.entry(m.thread.clone()).or_default().push(m);
        }
        let mut changes = Vec::new();
        let mut gone = Vec::new();
        let mut previews = Vec::new();
        for msgs in threads.values() {
            let last = msgs.iter().map(Message::millis).max().unwrap_or(0);
            if msgs.iter().any(Message::is_open) || now_ms.saturating_sub(last) < keep_ms {
                continue;
            }
            // A preview is its conversation's: a kept one stays, any other goes with it.
            let thread = &msgs[0].thread;
            if self.preview_kept(thread) {
                continue;
            }
            if let Some(files) = self.preview_files(thread) {
                changes.extend(files.into_iter().map(Change::delete));
                previews.push(thread.clone());
            }
            for m in msgs {
                changes.push(Change::delete(m.rel.clone()));
                for a in &m.answered {
                    changes.push(Change::delete(a.rel.clone()));
                }
                gone.push(m.id.clone());
            }
        }
        if gone.is_empty() {
            return Ok(0);
        }
        let lock = self.write_lock()?;
        self.commit_locked(
            &lock,
            "clear_messages",
            Vec::new(),
            gone.clone(),
            changes,
            None,
        )?;
        drop(lock);
        // Cleared previews come off the boards they were on.
        if !previews.is_empty() {
            for summary in self.boards() {
                let Ok(board) = self.find_board(&summary.slug) else {
                    continue;
                };
                let edits: Vec<crate::BoardEdit> = board
                    .nodes
                    .iter()
                    .filter(|n| n.preview.as_ref().is_some_and(|p| previews.contains(p)))
                    .map(|n| crate::BoardEdit::Remove { id: n.id.clone() })
                    .collect();
                // One board that fails doesn't keep the others' broken pictures.
                if !edits.is_empty() {
                    let _ = self.edit_board(&board.slug, edits);
                }
            }
        }
        Ok(gone.len())
    }
}

fn ids(messages: &[Message]) -> Vec<String> {
    messages.iter().map(|m| m.id.clone()).collect()
}

/// Who a message is from, for an agent: "the user" or the agent's name.
fn from_words(m: &Message) -> String {
    if m.from == YOU {
        "the user".into()
    } else {
        m.from.clone()
    }
}

/// ` --agent <name>`, for the commands an agent is told to run.
pub(crate) fn agent_flag(agent: &str) -> String {
    match agent {
        "" | "cli" | "mcp" => String::new(),
        a => format!(" --agent {a}"),
    }
}

/// How an agent answers: by `inl` with its name, or by the MCP tool.
fn how(agent: &str, mcp: bool) -> (String, String, String) {
    if mcp {
        return (
            "the message tool with action reply, id {id} and your text".into(),
            "action ack, id {id}".into(),
            "the message tool with action wait, after {id}".into(),
        );
    }
    let flag = agent_flag(agent);
    (
        format!("`inl msg reply{flag} {{id}} \"…\"`"),
        format!("`inl msg ack{flag} {{id}}`"),
        format!("`inl msg wait{flag} --after {{id}}`"),
    )
}

/// One message as an agent reads it, `most` characters of it, ending in how to answer it. A
/// `settled` one waits for nothing any more.
pub(crate) fn message_block(
    vault: &Vault,
    m: &Message,
    agent: &str,
    mcp: bool,
    most: usize,
    settled: bool,
) -> String {
    let place = m
        .project
        .as_deref()
        .map(|p| format!(" in {p}"))
        .unwrap_or_default();
    let to = match m.to.as_str() {
        ANYONE => ", to any agent",
        _ => "",
    };
    let text = if m.text.chars().count() > most {
        let all = if mcp {
            format!("the message tool with action show, id {},", m.id)
        } else {
            format!("`inl msg show{} {}`", agent_flag(agent), m.id)
        };
        format!("{}\n(Cut: {all} has all of it.)", truncate(&m.text, most))
    } else {
        m.text.clone()
    };
    let about = match &m.reply_to {
        Some(r) => format!(", answering {r}"),
        None => String::new(),
    };
    let (reply, ack, _) = how(agent, mcp);
    let preview = preview_words(vault, m);
    // Every line marked, so what an agent writes can't look like a message from someone else.
    let text: String = text.lines().map(|l| format!("> {l}\n")).collect();
    let reply = reply.replace("{id}", &m.id);
    let end = if settled {
        format!("Nothing to send back, unless you have something to say: {reply}.")
    } else {
        let ack = ack.replace("{id}", &m.id);
        format!("Answer with {reply}, or {ack} if it needs no words.")
    };
    format!(
        "## From {}{place}{to} ({}{about})\n{text}{preview}{end}\n",
        from_words(m),
        m.id,
    )
}

/// For the user's message about a preview: which version, where the marks are and the
/// picture with them drawn on. Empty for any other message.
fn preview_words(vault: &Vault, m: &Message) -> String {
    let (Some(p), Some(v)) = (&m.preview, m.version) else {
        return String::new();
    };
    if m.from != YOU {
        return String::new();
    }
    let title = vault
        .read_preview(p)
        .map(|p| format!("“{}”", p.title))
        .unwrap_or_else(|| "the preview".into());
    let mut out = format!("(About version {v} of {title}, preview {p}.)\n");
    if let Some(f) = vault.feedback_of(p, &m.id) {
        let size = vault
            .read_preview(p)
            .and_then(|p| p.version(v).map(|x| x.path.clone()))
            .and_then(|path| crate::markup::image_size(&path).ok());
        if let Some(size) = size {
            out.push_str(&crate::markup::marks_words(&f.marks, size));
            out.push('\n');
        }
        if let Some(pic) = f.picture {
            out.push_str(&format!(
                "The version with their marks drawn on: {}\n",
                pic.display()
            ));
        }
    }
    out
}

/// Messages as `inl msg wait` (or, with `mcp`, the MCP tool) gives them to an agent.
pub fn messages_text(vault: &Vault, messages: &[Message], agent: &str, mcp: bool) -> String {
    let mut out = String::new();
    for m in messages {
        out.push_str(&message_block(vault, m, agent, mcp, MESSAGE_CHARS, false));
        out.push('\n');
    }
    if let Some(last) = messages.last()
        && !vault.woken_by_itself()
    {
        let (_, _, again) = how(agent, mcp);
        out.push_str(&format!(
            "Then wait again with {}.\n",
            again.replace("{id}", &last.id)
        ));
    }
    out
}
