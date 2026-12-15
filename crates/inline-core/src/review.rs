//! Requests for review: anything an agent sends the user to look at (a plan, proof
//! of finished work, a plugin idea). Stored as `reviews/<id>.md` through the usual
//! write path, with attached files in `reviews/<id>/`. The agent gets an id at once
//! and asks for the answer later, with an optional bounded wait, the way Knock's
//! `request --detach` and `result --wait` work for hosts that time out long calls.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::frontmatter::Doc;
use crate::plancheck::{Flag, check_plan};
use crate::store::Change;
use crate::util::{new_id, now_rfc3339, one_line};
use crate::{Error, Result, Vault};

pub const REVIEWS_DIR: &str = "reviews";
/// The biggest attachment Inline keeps.
const MAX_ATTACHMENT: u64 = 20 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewKind {
    Plan,
    Evidence,
    Plugin,
}

impl ReviewKind {
    pub fn parse(s: &str) -> Result<ReviewKind> {
        match s.trim().to_ascii_lowercase().as_str() {
            "plan" => Ok(ReviewKind::Plan),
            "evidence" => Ok(ReviewKind::Evidence),
            "plugin" => Ok(ReviewKind::Plugin),
            other => Err(Error::Invalid(format!(
                "Unknown kind \"{other}\": use plan, evidence or plugin."
            ))),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewKind::Plan => "plan",
            ReviewKind::Evidence => "evidence",
            ReviewKind::Plugin => "plugin",
        }
    }
    /// "its plan", used in sentences.
    pub fn noun(self) -> &'static str {
        match self {
            ReviewKind::Plan => "plan",
            ReviewKind::Evidence => "finished work",
            ReviewKind::Plugin => "plugin idea",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    Pending,
    Approved,
    SentBack,
    Dismissed,
}

impl ReviewStatus {
    pub fn parse(s: &str) -> ReviewStatus {
        match s.trim().to_ascii_lowercase().replace(' ', "_").as_str() {
            "approved" => ReviewStatus::Approved,
            "sent_back" => ReviewStatus::SentBack,
            "dismissed" => ReviewStatus::Dismissed,
            _ => ReviewStatus::Pending,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewStatus::Pending => "pending",
            ReviewStatus::Approved => "approved",
            ReviewStatus::SentBack => "sent_back",
            ReviewStatus::Dismissed => "dismissed",
        }
    }
    /// "sent back", for people.
    pub fn words(self) -> &'static str {
        match self {
            ReviewStatus::Pending => "pending",
            ReviewStatus::Approved => "approved",
            ReviewStatus::SentBack => "sent back",
            ReviewStatus::Dismissed => "dismissed",
        }
    }
    /// Exit codes for `inl review get`, after Knock's: 0 approved, 3 sent back,
    /// 4 dismissed, 7 still pending.
    pub fn exit_code(self) -> i32 {
        match self {
            ReviewStatus::Approved => 0,
            ReviewStatus::SentBack => 3,
            ReviewStatus::Dismissed => 4,
            ReviewStatus::Pending => 7,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Review {
    pub id: String,
    /// `reviews/<id>.md`.
    pub rel: String,
    pub doc: Doc,
}

impl Review {
    pub fn kind(&self) -> ReviewKind {
        self.doc
            .get_str("kind")
            .and_then(|k| ReviewKind::parse(&k).ok())
            .unwrap_or(ReviewKind::Plan)
    }
    pub fn status(&self) -> ReviewStatus {
        self.doc
            .get_str("status")
            .map(|s| ReviewStatus::parse(&s))
            .unwrap_or(ReviewStatus::Pending)
    }
    pub fn title(&self) -> String {
        self.doc
            .get_str("title")
            .map(|t| one_line(&t))
            .unwrap_or_else(|| "Untitled".into())
    }
    /// Who sent it: the agent's name.
    pub fn by(&self) -> String {
        self.doc.get_str("by").unwrap_or_else(|| "an agent".into())
    }
    pub fn created(&self) -> Option<String> {
        self.doc.get_str("created")
    }
    pub fn answered(&self) -> Option<String> {
        self.doc.get_str("answered")
    }
    /// The user's notes with the answer.
    pub fn notes(&self) -> Option<String> {
        self.doc.get_str("notes")
    }
    pub fn folder(&self) -> Option<String> {
        self.doc.get_str("folder")
    }
    pub fn project(&self) -> Option<String> {
        self.doc.get_str("project")
    }
    pub fn body(&self) -> &str {
        &self.doc.body
    }
    /// Attached files, as vault-relative paths.
    pub fn attachments(&self) -> Vec<String> {
        self.doc
            .get_list("attachments")
            .into_iter()
            .map(|f| format!("{REVIEWS_DIR}/{}/{f}", self.id))
            .collect()
    }
    pub fn flags(&self) -> Vec<Flag> {
        self.doc
            .meta
            .get("flags")
            .and_then(|v| yaml_serde::from_value::<Vec<Flag>>(v.clone()).ok())
            .unwrap_or_default()
    }
}

/// What `submit_review` returns to the agent.
#[derive(Debug, Clone, Serialize)]
pub struct Submitted {
    pub id: String,
    pub status: ReviewStatus,
    pub flags: Vec<Flag>,
    pub op: String,
    pub path: String,
    pub message: String,
}

/// The answer, as `inl review get` and MCP `get_review` return it.
#[derive(Debug, Clone, Serialize)]
pub struct ReviewAnswer {
    pub id: String,
    pub title: String,
    pub kind: ReviewKind,
    pub status: ReviewStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answered: Option<String>,
    /// One sentence for the agent.
    pub message: String,
}

/// Input for [`Vault::submit_review`].
#[derive(Debug, Clone)]
pub struct SubmitReview {
    pub kind: ReviewKind,
    pub title: String,
    pub body: String,
    pub attach: Vec<PathBuf>,
}

impl Vault {
    /// Every request for review, oldest first.
    pub fn reviews(&self) -> Vec<Review> {
        let mut out = Vec::new();
        let Ok(entries) = fs::read_dir(self.path(REVIEWS_DIR)) else {
            return out;
        };
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().into_owned();
            let Some(id) = fname.strip_suffix(".md") else {
                continue;
            };
            let Ok(text) = fs::read_to_string(entry.path()) else {
                continue;
            };
            let Ok(doc) = Doc::parse(&text) else { continue };
            out.push(Review {
                id: doc.get_str("id").unwrap_or_else(|| id.to_string()),
                rel: format!("{REVIEWS_DIR}/{fname}"),
                doc,
            });
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    /// A review by id, or a unique prefix of 6+ characters.
    pub fn review(&self, id: &str) -> Result<Review> {
        let want = id.trim().to_ascii_uppercase();
        if want.len() < 6 {
            return Err(Error::Invalid(
                "Give at least 6 characters of the id.".into(),
            ));
        }
        let mut found: Vec<Review> = self
            .reviews()
            .into_iter()
            .filter(|r| r.id.to_ascii_uppercase().starts_with(&want))
            .collect();
        if let Some(i) = found.iter().position(|r| r.id.eq_ignore_ascii_case(&want)) {
            return Ok(found.swap_remove(i));
        }
        match found.len() {
            0 => Err(Error::NotFound(format!(
                "No request for review has the id {id}."
            ))),
            1 => Ok(found.remove(0)),
            n => Err(Error::Invalid(format!(
                "{n} requests start with {id}. Give more of the id."
            ))),
        }
    }

    /// Stores a request for review and returns its id at once. A plan is checked on arrival.
    pub fn submit_review(&self, input: SubmitReview) -> Result<Submitted> {
        let title = one_line(input.title.trim());
        if title.is_empty() {
            return Err(Error::Invalid("A request for review needs a title.".into()));
        }
        let body = input.body.trim_end();
        if body.trim().is_empty() && input.attach.is_empty() {
            return Err(Error::Invalid(
                "A request for review needs a body or an attached file.".into(),
            ));
        }
        let id = new_id();
        let flags = if input.kind == ReviewKind::Plan {
            check_plan(body)
        } else {
            Vec::new()
        };
        let mut changes = Vec::new();
        let mut names: Vec<String> = Vec::new();
        for path in &input.attach {
            let meta = fs::metadata(path).map_err(|e| Error::io(path.display(), e))?;
            if !meta.is_file() {
                return Err(Error::Invalid(format!("{} isn't a file.", path.display())));
            }
            if meta.len() > MAX_ATTACHMENT {
                return Err(Error::Invalid(format!(
                    "{} is over 20 MB. Attach a smaller file.",
                    path.display()
                )));
            }
            let bytes = fs::read(path).map_err(|e| Error::io(path.display(), e))?;
            let base = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".into())
                .replace(['/', '\\'], "_");
            let mut name = base.clone();
            let mut n = 2;
            while names.contains(&name) {
                name = match base.rsplit_once('.') {
                    Some((stem, ext)) => format!("{stem}-{n}.{ext}"),
                    None => format!("{base}-{n}"),
                };
                n += 1;
            }
            changes.push(
                Change::write(format!("{REVIEWS_DIR}/{id}/{name}"), bytes).if_unchanged(None),
            );
            names.push(name);
        }
        let lock = self.write_lock()?;
        let project = self.match_project(self.cwd()).map(|m| m.project.name);
        let mut doc = Doc::default();
        doc.set("id", id.clone());
        doc.set("kind", input.kind.as_str());
        doc.set("title", title.clone());
        doc.set("status", "pending");
        doc.set("by", self.agent().to_string());
        doc.set("created", now_rfc3339());
        doc.set("folder", self.cwd().to_string_lossy().into_owned());
        doc.set_opt("project", project.as_deref());
        if !names.is_empty() {
            doc.set(
                "attachments",
                yaml_serde::Value::Sequence(
                    names
                        .iter()
                        .cloned()
                        .map(yaml_serde::Value::String)
                        .collect(),
                ),
            );
        }
        if !flags.is_empty() {
            doc.set(
                "flags",
                yaml_serde::to_value(&flags)
                    .map_err(|e| Error::Invalid(format!("can't write flags: {e}")))?,
            );
        }
        doc.body = format!("{body}\n");
        let rel = format!("{REVIEWS_DIR}/{id}.md");
        // The request file goes last, so its attachments are in place first.
        changes.push(Change::write(rel.clone(), doc.to_text()?).if_unchanged(None));
        let op = self.commit_locked(
            &lock,
            "submit_review",
            Vec::new(),
            vec![id.clone()],
            changes,
            None,
        )?;
        let flagged = match flags.len() {
            0 => String::new(),
            1 => " Inline flagged one line for the user.".into(),
            n => format!(
                " Inline flagged {} lines for the user.",
                crate::util::count_word(n)
            ),
        };
        Ok(Submitted {
            message: format!(
                "Sent \"{title}\" for review as {id}.{flagged} The user answers in Inline; ask for the answer with get_review."
            ),
            path: self.path(&rel).to_string_lossy().into_owned(),
            id,
            status: ReviewStatus::Pending,
            flags,
            op,
        })
    }

    fn answer_of(&self, r: &Review) -> ReviewAnswer {
        let status = r.status();
        let message = match status {
            ReviewStatus::Pending => "Still waiting for the user. Ask again later.".to_string(),
            ReviewStatus::Approved => "The user approved it.".to_string(),
            ReviewStatus::SentBack => {
                "The user sent it back. Read the notes, change it, and send it again.".to_string()
            }
            ReviewStatus::Dismissed => "The user dismissed it. Don't act on it.".to_string(),
        };
        ReviewAnswer {
            id: r.id.clone(),
            title: r.title(),
            kind: r.kind(),
            status,
            notes: r.notes(),
            answered: r.answered(),
            message,
        }
    }

    /// The answer so far. With `wait`, polls until there is one or the wait runs
    /// out; a wait running out returns pending and never invents an answer.
    pub fn get_review(&self, id: &str, wait: Option<Duration>) -> Result<ReviewAnswer> {
        let first = self.review(id)?;
        let id = first.id.clone();
        let deadline = wait.map(|w| Instant::now() + w);
        let mut r = first;
        while r.status() == ReviewStatus::Pending
            && let Some(d) = deadline
        {
            let now = Instant::now();
            if now >= d {
                break;
            }
            std::thread::sleep((d - now).min(Duration::from_millis(250)));
            r = self.review(&id)?;
        }
        self.log_read("get_review", Vec::new(), vec![id], None);
        Ok(self.answer_of(&r))
    }

    /// The user's answer: approved, sent back or dismissed, with optional notes.
    /// Returns the op id, so Undo can put it back to pending.
    pub fn answer_review(
        &self,
        id: &str,
        status: ReviewStatus,
        notes: Option<&str>,
    ) -> Result<String> {
        if status == ReviewStatus::Pending {
            return Err(Error::Invalid(
                "Answer with approve, send back or dismiss.".into(),
            ));
        }
        let lock = self.write_lock()?;
        let mut r = self.review(id)?;
        let original = self.current_doc_bytes(&r.rel, &r.doc)?;
        if r.status() != ReviewStatus::Pending {
            return Err(Error::Invalid(format!(
                "\"{}\" was already {}.",
                r.title(),
                r.status().words()
            )));
        }
        r.doc.set("status", status.as_str());
        r.doc.set("answered", now_rfc3339());
        match notes.map(str::trim).filter(|n| !n.is_empty()) {
            Some(n) => r.doc.set("notes", n.to_string()),
            None => r.doc.remove("notes"),
        }
        self.commit_locked(
            &lock,
            "answer_review",
            Vec::new(),
            vec![r.id.clone()],
            vec![
                Change::write(r.rel.clone(), r.doc.to_text()?)
                    .if_unchanged(Some(crate::store::sha256_hex(original.as_bytes()))),
            ],
            None,
        )
    }
}
