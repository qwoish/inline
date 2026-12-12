//! Notes: `notes/<slug>.md`, with images in `notes/<slug>/`. A note is about a
//! project, a profile or an item, or about nothing (a loose note). Notes are private:
//! agents see one only when it's shared (`share: agents`) or a letter.
//!
//! A letter is a note with `for: agents` about a project or a profile. It's shown at
//! every start in that project, or every load of that profile, until an agent
//! acknowledges it with `inl ack <id>`. Claude Code's start hook also fires on
//! `/compact`, resume and fork, so "shown once" would lose letters; reading stays
//! read-only and only `ack` writes.

use std::fs;

use serde::Serialize;

use crate::frontmatter::Doc;
use crate::links::{Link, Target, doc_links};
use crate::ops::{ImageInput, Names, item_doc};
use crate::store::Change;
use crate::util::{new_id, now_rfc3339, one_line, slug, truncate};
use crate::{Error, Result, Saved, Vault};

pub const NOTES_DIR: &str = "notes";

#[derive(Debug, Clone)]
pub struct Note {
    pub id: String,
    /// The file name without `.md`; images sit in `notes/<name>/`.
    pub name: String,
    /// `notes/<name>.md`.
    pub rel: String,
    pub doc: Doc,
}

impl Note {
    pub fn title(&self) -> String {
        self.doc
            .get_str("title")
            .map(|t| one_line(&t))
            .unwrap_or_else(|| {
                self.doc
                    .body
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .map(|l| truncate(l.trim_start_matches(['#', ' ']), 60))
                    .unwrap_or_else(|| self.name.clone())
            })
    }
    pub fn body(&self) -> &str {
        &self.doc.body
    }
    /// What the note is about: `project:`, `profile:` or `id:`. None for a loose note.
    pub fn about(&self) -> Option<Target> {
        self.doc
            .get_str("about")
            .and_then(|a| Target::parse(&a).ok())
    }
    pub fn is_letter(&self) -> bool {
        self.doc
            .get_str("for")
            .is_some_and(|f| f.trim().eq_ignore_ascii_case("agents"))
    }
    pub fn is_shared(&self) -> bool {
        self.doc.get_str("share").is_some_and(|s| {
            let s = s.trim().to_ascii_lowercase();
            s == "agents" || s == "true"
        })
    }
    /// Agents may see it: it's shared, or it's a letter the user has let through.
    pub fn agents_see(&self) -> bool {
        (self.is_letter() && !self.is_proposed()) || self.is_shared()
    }
    /// `YYYY-MM-DD`, when it should come back to the user.
    pub fn remind(&self) -> Option<String> {
        self.doc.get_str("remind").map(|r| r.trim().to_string())
    }
    pub fn acked_by(&self) -> Option<String> {
        self.doc.get_str("acked_by")
    }
    pub fn acked_at(&self) -> Option<String> {
        self.doc.get_str("acked_at")
    }
    /// A letter an agent wrote, waiting for the user to send it on.
    pub fn is_proposed(&self) -> bool {
        self.doc.get_str("status").as_deref() == Some("proposed")
    }
    /// A sent letter no agent has acknowledged yet.
    pub fn is_waiting(&self) -> bool {
        self.is_letter() && !self.is_proposed() && self.acked_by().is_none()
    }
    pub fn links(&self) -> Vec<Link> {
        doc_links(&self.doc)
    }
    pub fn created(&self) -> Option<String> {
        self.doc.get_str("created")
    }
    pub fn by(&self) -> Option<String> {
        self.doc.get_str("by")
    }
}

/// Input for [`Vault::add_note`].
#[derive(Debug, Clone, Default)]
pub struct NewNote {
    /// Default: the body's first line.
    pub title: Option<String>,
    pub body: String,
    /// `project:<name>`, `profile:<name>` or `id:<id>`; None for a loose note.
    pub about: Option<String>,
    /// A letter to agents (`for: agents`). Needs a project or a profile.
    pub letter: bool,
    /// Shared with agents (`share: agents`).
    pub share: bool,
    /// `YYYY-MM-DD`.
    pub remind: Option<String>,
    pub image: Option<ImageInput>,
}

/// Which notes `note_list` returns: the Notes tab's All, Loose, Letters and Shared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoteFilter {
    #[default]
    All,
    Loose,
    Letters,
    Shared,
}

/// One note, for lists.
#[derive(Debug, Clone, Serialize)]
pub struct NoteSummary {
    pub id: String,
    pub name: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<Target>,
    /// What it's about, for people: "the Inline project", "the UI profile".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about_label: Option<String>,
    pub letter: bool,
    pub shared: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acked_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acked_at: Option<String>,
    /// "Private", "Shared with agents", "Letter, waiting" or "Letter, acknowledged by …".
    pub state: String,
    pub path: String,
}

/// A whole note for `inl note show`.
#[derive(Debug, Clone, Serialize)]
pub struct NoteView {
    #[serde(flatten)]
    pub summary: NoteSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    pub body: String,
    pub links: crate::LinkList,
}

/// Agents and the app and SEED.md write as these; everything else is an agent.
fn by_user(by: &str) -> bool {
    matches!(
        by.trim().to_ascii_lowercase().as_str(),
        "" | "cli" | "you" | "user" | "app" | "seed"
    )
}

/// `YYYY-MM-DD` with a real month and day.
fn check_date(s: &str) -> Result<String> {
    let s = s.trim();
    let b = s.as_bytes();
    let ok = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
    let month: u32 = s.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(0);
    let day: u32 = s.get(8..10).and_then(|d| d.parse().ok()).unwrap_or(0);
    let year: u32 = s.get(0..4).and_then(|y| y.parse().ok()).unwrap_or(0);
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    if ok && (1..=days).contains(&day) {
        Ok(s.to_string())
    } else {
        Err(Error::Invalid(format!(
            "\"{s}\" isn't a date. Use YYYY-MM-DD, such as 2026-12-20."
        )))
    }
}

/// Today's date in UTC, `YYYY-MM-DD`.
pub(crate) fn today() -> String {
    now_rfc3339()[..10].to_string()
}

/// `## 2026-12-12 14:03 UTC`, the heading of a quick-add entry.
fn entry_heading() -> String {
    let now = now_rfc3339();
    format!("## {} {} UTC", &now[..10], &now[11..16])
}

impl Vault {
    /// Every note, oldest first, and the files that couldn't be read.
    pub fn notes(&self) -> (Vec<Note>, Vec<String>) {
        let mut out = Vec::new();
        let mut problems = Vec::new();
        let Ok(entries) = fs::read_dir(self.path(NOTES_DIR)) else {
            return (out, problems);
        };
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().into_owned();
            let Some(stem) = fname.strip_suffix(".md") else {
                continue;
            };
            if stem.starts_with('.') || !entry.path().is_file() {
                continue;
            }
            let rel = format!("{NOTES_DIR}/{fname}");
            match fs::read_to_string(entry.path())
                .map_err(|e| e.to_string())
                .and_then(|t| Doc::parse(&t).map_err(|e| e.to_string()))
            {
                Ok(doc) => out.push(Note {
                    id: doc.get_str("id").unwrap_or_else(|| rel.clone()),
                    name: stem.to_string(),
                    rel,
                    doc,
                }),
                Err(e) => problems.push(format!("{rel}: {e}")),
            }
        }
        // Ids are ULIDs, so this is creation order, and stable.
        out.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.rel.cmp(&b.rel)));
        (out, problems)
    }

    /// A note by id, a 6+ character id prefix, or its file name.
    pub fn find_note(&self, spec: &str) -> Result<Note> {
        let s = spec.trim();
        let s = s.strip_prefix("id:").unwrap_or(s);
        let notes = self.notes().0;
        let low = s.to_ascii_lowercase();
        if let Some(n) = notes
            .iter()
            .find(|n| n.name.to_ascii_lowercase() == low || n.id.eq_ignore_ascii_case(s))
        {
            return Ok(n.clone());
        }
        let want = s.to_ascii_uppercase();
        let found: Vec<&Note> = if want.len() >= 6 {
            notes
                .iter()
                .filter(|n| n.id.to_ascii_uppercase().starts_with(&want))
                .collect()
        } else {
            Vec::new()
        };
        match found.len() {
            0 => Err(Error::NotFound(format!("No note has the id or name {s}."))),
            1 => Ok(found[0].clone()),
            n => Err(Error::Invalid(format!(
                "{n} notes start with {s}. Give more of the id."
            ))),
        }
    }

    /// Checks what a note is about, and gives an id its full form.
    fn check_about(&self, about: &str) -> Result<Target> {
        let s = about.trim();
        let t = if s.contains(':') {
            Target::parse(s)?
        } else {
            Target::Id(s.to_ascii_uppercase())
        };
        match t {
            Target::Id(_) | Target::Profile(_) | Target::Project(_) => self.check_target(t),
            _ => Err(Error::Invalid(
                "A note is about a project, a profile or an item: use project:<name>, profile:<name> or id:<id>. Link files and web addresses with inl link add.".into(),
            )),
        }
    }

    /// "the Inline project", "the UI profile", "Rule in ui: …".
    pub fn about_label(&self, t: &Target) -> String {
        match t {
            Target::Project(p) => match self.project(p) {
                Ok(p) => format!("the {} project", p.title()),
                Err(_) => format!("the {p} project"),
            },
            Target::Profile(p) => match self.load(p) {
                Ok(p) => format!("the {} profile", p.title()),
                Err(_) => format!("the {p} profile"),
            },
            Target::Id(id) => match self.find_any(id, true) {
                Ok(h) => h.label(),
                Err(_) => format!("item {id}"),
            },
            other => other.to_string(),
        }
    }

    /// Writes an image into `notes/<name>/` and returns the change and its file name.
    fn note_image(
        &self,
        names: &mut Names,
        note: &str,
        img: &ImageInput,
    ) -> Result<(Change, String)> {
        let (bytes, ext) = img.load()?;
        let now = now_rfc3339();
        let base = format!("{}-{}{}", &now[..10], &now[11..13], &now[14..16]);
        let stem = names.free(&format!("{NOTES_DIR}/{note}"), &base, &[ext]);
        let file = format!("{}.{ext}", stem.rsplit('/').next().unwrap_or(&stem));
        Ok((Change::write(format!("{stem}.{ext}"), bytes), file))
    }

    /// Creates a note, or a letter to agents.
    pub fn add_note(&self, input: NewNote) -> Result<Saved> {
        let body = input.body.trim().to_string();
        if body.is_empty() && input.image.is_none() {
            return Err(Error::Invalid("A note needs some text or an image.".into()));
        }
        let about = input
            .about
            .as_deref()
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .map(|a| self.check_about(a))
            .transpose()?;
        if input.letter && !matches!(about, Some(Target::Project(_) | Target::Profile(_))) {
            return Err(Error::Invalid(
                "A letter goes to agents in a project or a profile: give project:<name> or profile:<name> as what it's about.".into(),
            ));
        }
        let remind = input.remind.as_deref().map(check_date).transpose()?;
        let title = input
            .title
            .as_deref()
            .map(one_line)
            .filter(|t| !t.is_empty())
            .or_else(|| {
                body.lines()
                    .find(|l| !l.trim().is_empty())
                    .map(|l| truncate(l.trim_start_matches(['#', ' ']), 60))
            })
            .unwrap_or_else(|| "Image".to_string());

        let id = new_id();
        let mut names = Names::new(self);
        // A folder left by an older note of the same name would mix their images.
        let base = slug(&title);
        let mut n = 1;
        let stem = loop {
            let b = if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            };
            if !self.path(&format!("{NOTES_DIR}/{b}")).exists() {
                break names.free(NOTES_DIR, &b, &["md"]);
            }
            n += 1;
        };
        let name = stem.rsplit('/').next().unwrap_or(&stem).to_string();
        let mut changes = Vec::new();
        let mut text = body.clone();
        if let Some(img) = &input.image {
            let (change, file) = self.note_image(&mut names, &name, img)?;
            changes.push(change);
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(&format!("![]({name}/{file})"));
        }

        let mut doc = item_doc(&id);
        doc.set("title", title.clone());
        if let Some(a) = &about {
            doc.set("about", a.to_string());
        }
        // A letter an agent writes reaches every later agent, so it waits for the
        // user to send it, like a rule an agent thought up itself.
        let proposed = input.letter && !by_user(self.agent());
        if input.letter {
            doc.set("for", "agents");
        }
        if proposed {
            doc.set("status", "proposed");
        }
        if input.share {
            doc.set("share", "agents");
        }
        doc.set_opt("remind", remind.as_deref());
        doc.set("created", now_rfc3339());
        doc.set("by", self.agent().to_string());
        doc.body = format!("{text}\n");
        let rel = format!("{stem}.md");
        // The note goes last, so its image is in place before the note points to it.
        changes.push(Change::write(rel.clone(), doc.to_text()?));
        let profiles = match &about {
            Some(Target::Profile(p)) => vec![p.clone()],
            _ => Vec::new(),
        };
        let action = if input.letter {
            "add_letter"
        } else {
            "add_note"
        };
        let op = self.commit(action, profiles.clone(), vec![id.clone()], changes, None)?;
        let place = about.as_ref().map(|a| self.about_label(a));
        let message = match (input.letter, &place, input.share) {
            (true, Some(p), _) if proposed => {
                format!("Letter proposed for {p}. The user sends it on before agents see it.")
            }
            (true, Some(p), _) => format!(
                "Letter saved. Agents see it at every start in {p} until one acknowledges it."
            ),
            (false, Some(p), true) => format!("Note saved on {p}, shared with agents."),
            (false, Some(p), false) => format!("Note saved on {p}. It's private."),
            (false, None, true) => "Loose note saved, shared with agents.".to_string(),
            _ => "Loose note saved. It's private.".to_string(),
        };
        Ok(Saved {
            kind: if input.letter { "letter" } else { "note" }.into(),
            id,
            profile: profiles.into_iter().next().unwrap_or_default(),
            path: self.path(&rel).to_string_lossy().into_owned(),
            status: None,
            screenshot: None,
            op: Some(op),
            message,
        })
    }

    /// Quick-add: puts a dated `## <date time>` entry, with an optional image, at the
    /// end of a note. The rest of the file, frontmatter included, keeps its bytes.
    pub fn append_note(&self, spec: &str, text: &str, image: Option<ImageInput>) -> Result<Saved> {
        let note = self.find_note(spec)?;
        let text = text.trim();
        if text.is_empty() && image.is_none() {
            return Err(Error::Invalid(
                "Nothing to add: give some text or an image.".into(),
            ));
        }
        let path = self.path(&note.rel);
        let raw = fs::read_to_string(&path).map_err(|e| Error::io(path.display(), e))?;
        let mut names = Names::new(self);
        let mut changes = Vec::new();
        let mut entry = String::new();
        if !raw.ends_with('\n') {
            entry.push('\n');
        }
        if !note.body().trim().is_empty() {
            entry.push('\n');
        }
        entry.push_str(&entry_heading());
        entry.push('\n');
        if !text.is_empty() {
            entry.push_str(text);
            entry.push('\n');
        }
        if let Some(img) = &image {
            let (change, file) = self.note_image(&mut names, &note.name, img)?;
            changes.push(change);
            if !text.is_empty() {
                entry.push('\n');
            }
            entry.push_str(&format!("![]({}/{file})\n", note.name));
        }
        changes.push(Change::write(note.rel.clone(), format!("{raw}{entry}")));
        let op = self.commit(
            "append_note",
            Vec::new(),
            vec![note.id.clone()],
            changes,
            None,
        )?;
        Ok(Saved {
            kind: if note.is_letter() { "letter" } else { "note" }.into(),
            id: note.id.clone(),
            profile: String::new(),
            path: path.to_string_lossy().into_owned(),
            status: None,
            screenshot: None,
            op: Some(op),
            message: format!("Added to {}.", note.title()),
        })
    }

    fn summary(&self, n: &Note) -> NoteSummary {
        let about = n.about();
        let state = if n.is_letter() {
            match (n.acked_by(), n.acked_at()) {
                (Some(by), Some(at)) => format!("Letter, acknowledged by {by} at {at}"),
                (Some(by), None) => format!("Letter, acknowledged by {by}"),
                _ if n.is_proposed() => "Letter, waiting for you to send it".to_string(),
                _ => "Letter, waiting for an agent".to_string(),
            }
        } else if n.is_shared() {
            "Shared with agents".to_string()
        } else {
            "Private".to_string()
        };
        NoteSummary {
            id: n.id.clone(),
            name: n.name.clone(),
            title: n.title(),
            about_label: about.as_ref().map(|a| self.about_label(a)),
            about,
            letter: n.is_letter(),
            shared: n.is_shared(),
            remind: n.remind(),
            acked_by: n.acked_by(),
            acked_at: n.acked_at(),
            state,
            path: self.path(&n.rel).to_string_lossy().into_owned(),
        }
    }

    /// Notes for people, oldest first.
    pub fn note_list(&self, filter: NoteFilter) -> Vec<NoteSummary> {
        self.notes()
            .0
            .iter()
            .filter(|n| match filter {
                NoteFilter::All => true,
                NoteFilter::Loose => n.about().is_none(),
                NoteFilter::Letters => n.is_letter(),
                NoteFilter::Shared => n.is_shared(),
            })
            .map(|n| self.summary(n))
            .collect()
    }

    /// Notes about one project, profile or item, oldest first, for its page.
    pub fn notes_about(&self, target: &Target) -> Vec<Note> {
        self.notes()
            .0
            .into_iter()
            .filter(|n| n.about().as_ref() == Some(target))
            .collect()
    }

    /// Notes whose `remind` date has come (today in UTC, or earlier).
    pub fn notes_due(&self) -> Vec<NoteSummary> {
        let today = today();
        self.notes()
            .0
            .iter()
            .filter(|n| n.remind().is_some_and(|r| r.as_str() <= today.as_str()))
            .map(|n| self.summary(n))
            .collect()
    }

    /// A whole note, with its links checked and its backlinks.
    pub fn note_show(&self, spec: &str) -> Result<NoteView> {
        let n = self.find_note(spec)?;
        Ok(NoteView {
            summary: self.summary(&n),
            created: n.created(),
            by: n.by(),
            body: n.body().to_string(),
            links: self.link_list(&format!("id:{}", n.id))?,
        })
    }

    /// Letters no agent has acknowledged, about any of these targets, oldest first.
    pub fn letters_for(&self, targets: &[Target]) -> Vec<Note> {
        self.notes()
            .0
            .into_iter()
            .filter(|n| n.is_waiting() && n.about().is_some_and(|a| targets.contains(&a)))
            .collect()
    }

    /// The letters as agents receive them: after Main, the project and its account check.
    pub(crate) fn letters_text(&self, letters: &[Note]) -> String {
        let flag = match self.agent() {
            "" | "cli" | "mcp" => String::new(),
            a => format!(" --agent {a}"),
        };
        let mut out = String::new();
        for (i, n) in letters.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            let from = match n.by() {
                Some(b) if !by_user(&b) => b,
                _ => "the user".to_string(),
            };
            let (to, when) = match n.about() {
                Some(Target::Profile(p)) => (
                    format!("that load {}", self.about_label(&Target::Profile(p))),
                    "each time that profile loads",
                ),
                Some(t) => (
                    format!("working in {}", self.about_label(&t)),
                    "at every start there",
                ),
                None => (String::new(), ""),
            };
            out.push_str(&format!("# Letter: {}\n", n.title()));
            out.push_str(&format!(
                "From {from} to agents {to}. It shows {when} until an agent acknowledges it.\n\n"
            ));
            let body = self.agent_body(n);
            if !body.is_empty() {
                out.push_str(&body);
                out.push_str("\n\n");
            }
            out.push_str(&format!(
                "When you've read it and acted on it, acknowledge it: `inl ack {}{flag}`, or the MCP tool ack with id {}.\n",
                n.id, n.id
            ));
        }
        out
    }

    /// The note's body for agents: images point at their full path.
    fn agent_body(&self, n: &Note) -> String {
        let dir = self.path(&format!("{NOTES_DIR}/{}", n.name));
        n.body()
            .trim()
            .replace(&format!("]({}/", n.name), &format!("]({}\\", dir.display()))
    }

    /// A shared note or a letter, as `get` gives it to agents.
    pub(crate) fn note_agent_text(&self, n: &Note) -> String {
        let mut t = format!("# {}\n", n.title());
        let about = n.about().map(|a| self.about_label(&a));
        let line = if n.is_letter() {
            let state = match (n.acked_by(), n.acked_at()) {
                (Some(by), Some(at)) => format!("Acknowledged by {by} at {at}."),
                (Some(by), None) => format!("Acknowledged by {by}."),
                _ => format!("Waiting: acknowledge it with inl ack {}.", n.id),
            };
            format!(
                "A letter to agents about {}. {state}",
                about.unwrap_or_default()
            )
        } else {
            match about {
                Some(a) => format!("A note about {a}, shared with agents."),
                None => "A loose note, shared with agents.".into(),
            }
        };
        t.push_str(&line);
        t.push('\n');
        let body = self.agent_body(n);
        if !body.is_empty() {
            t.push('\n');
            t.push_str(&body);
            t.push('\n');
        }
        t.trim_end().to_string()
    }

    /// An agent says it has read a letter. It stops showing until the user re-sends it.
    pub fn ack(&self, id: &str) -> Result<Saved> {
        let mut n = self.find_note(id)?;
        if !n.agents_see() {
            // Agents call this: a note they can't see isn't there for them.
            return Err(Error::NotFound(format!(
                "No note has the id or name {}.",
                id.trim().trim_start_matches("id:")
            )));
        }
        if !n.is_letter() {
            return Err(Error::Invalid(format!(
                "{} is a note, not a letter, so there's nothing to acknowledge.",
                n.id
            )));
        }
        if let Some(by) = n.acked_by() {
            let at = n.acked_at().map(|a| format!(" at {a}")).unwrap_or_default();
            return Ok(self.note_saved(&n, None, format!("Already acknowledged by {by}{at}.")));
        }
        n.doc.set("acked_by", self.agent().to_string());
        n.doc.set("acked_at", now_rfc3339());
        let op = self.commit(
            "ack",
            Vec::new(),
            vec![n.id.clone()],
            vec![Change::write(n.rel.clone(), n.doc.to_text()?)],
            None,
        )?;
        Ok(self.note_saved(
            &n,
            Some(op),
            "Acknowledged. The letter won't show again unless the user re-sends it.".into(),
        ))
    }

    /// Shows an acknowledged letter again, or sends on a letter an agent proposed. It
    /// shows at every start until an agent acknowledges it.
    pub fn resend(&self, id: &str) -> Result<Saved> {
        let mut n = self.find_note(id)?;
        if !n.is_letter() {
            return Err(Error::Invalid(format!("{} isn't a letter.", n.id)));
        }
        let proposed = n.is_proposed();
        if n.acked_by().is_none() && !proposed {
            return Ok(self.note_saved(
                &n,
                None,
                "No agent has acknowledged it yet, so it's still showing.".into(),
            ));
        }
        n.doc.remove("status");
        n.doc.remove("acked_by");
        n.doc.remove("acked_at");
        let op = self.commit(
            "resend",
            Vec::new(),
            vec![n.id.clone()],
            vec![Change::write(n.rel.clone(), n.doc.to_text()?)],
            None,
        )?;
        Ok(self.note_saved(
            &n,
            Some(op),
            if proposed {
                "Sent. Agents see it until one acknowledges it."
            } else {
                "Re-sent. Agents see it again until one acknowledges it."
            }
            .into(),
        ))
    }

    /// Shares a note with agents, or makes it private again.
    pub fn set_note_share(&self, id: &str, share: bool) -> Result<Saved> {
        let mut n = self.find_note(id)?;
        if n.is_shared() == share {
            return Ok(self.note_saved(&n, None, "Nothing to change.".into()));
        }
        if share {
            n.doc.set("share", "agents");
        } else {
            n.doc.remove("share");
        }
        let op = self.commit(
            "share_note",
            Vec::new(),
            vec![n.id.clone()],
            vec![Change::write(n.rel.clone(), n.doc.to_text()?)],
            None,
        )?;
        let msg = match (share, n.is_letter()) {
            (true, _) => "Shared with agents.",
            (false, true) => "Not shared. Agents still see it while it's a letter.",
            (false, false) => "Private again.",
        };
        Ok(self.note_saved(&n, Some(op), msg.into()))
    }

    fn note_saved(&self, n: &Note, op: Option<String>, message: String) -> Saved {
        Saved {
            kind: if n.is_letter() { "letter" } else { "note" }.into(),
            id: n.id.clone(),
            profile: String::new(),
            path: self.path(&n.rel).to_string_lossy().into_owned(),
            status: None,
            screenshot: None,
            op,
            message,
        }
    }

    /// Notes agents may see in search, if they're about a profile visible here.
    pub(crate) fn agent_notes(&self) -> Vec<Note> {
        self.notes()
            .0
            .into_iter()
            .filter(|n| n.agents_see() && !self.note_hidden(n))
            .collect()
    }

    /// A note about a profile, or an item in a profile, locked to other folders.
    pub(crate) fn note_hidden(&self, n: &Note) -> bool {
        match n.about() {
            Some(Target::Profile(p)) => !self.visible(&p),
            Some(Target::Id(id)) => self.find_item(&id).is_ok_and(|i| !self.visible(&i.profile)),
            _ => false,
        }
    }
}
