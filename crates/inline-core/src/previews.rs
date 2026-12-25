//! Previews: an agent shows the user work in progress, version by version, and
//! the user answers on it. Kept under `activity/` with messages, and like them every file
//! is written once:
//! - `activity/previews/<id>/v<n>.<ext>`: version `n`, a copy of the agent's file.
//! - `activity/previews/<id>/v<n>.md`: who made it, its title, caption, tags and state.
//! - `activity/previews/<id>/finished-v<n>.md`: the user said version `n` looks right.
//! - `activity/previews/<id>/kept.md`: the user kept a version as a saved picture.
//! - `activity/previews/<id>/feedback/<message>.json` and `.png`: the user's marks on a
//!   version, and the version with them drawn on, for the message with that id.
//!
//! A preview's id is its conversation's: every version is a message to the user in it, and
//! the user's feedback is a message back, so `inl msg wait` hears both.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::frontmatter::Doc;
use crate::markup::Mark;
use crate::messages::{Outgoing, PREVIEWS_DIR, Sent, YOU, who};
use crate::notes::NewSaved;
use crate::ops::ImageInput;
use crate::store::Change;
use crate::util::{new_id, now_rfc3339, one_line};
use crate::{Error, Result, Vault};

/// The largest file a preview takes.
pub const PREVIEW_BYTES: u64 = 40 * 1024 * 1024;

/// Where a preview stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreviewState {
    /// Still being worked on: it waits for nobody.
    Wip,
    /// Ready for the user to look at.
    #[default]
    Review,
    /// Finished.
    Done,
}

impl PreviewState {
    pub fn parse(s: &str) -> Result<PreviewState> {
        match s.trim().to_ascii_lowercase().as_str() {
            "wip" | "working" => Ok(PreviewState::Wip),
            "review" | "ready" => Ok(PreviewState::Review),
            "done" | "finished" => Ok(PreviewState::Done),
            other => Err(Error::Invalid(format!(
                "{other} isn't a state. Use wip, review or done."
            ))),
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            PreviewState::Wip => "wip",
            PreviewState::Review => "review",
            PreviewState::Done => "done",
        }
    }
}

/// One version of a preview.
#[derive(Debug, Clone, Serialize)]
pub struct PreviewVersion {
    pub n: u32,
    /// `activity/previews/<id>/v<n>.<ext>`.
    pub file: String,
    pub path: PathBuf,
    pub from: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub state: PreviewState,
    pub created: String,
    /// The message that brought it.
    pub message: String,
}

/// A preview and every version of it, oldest first.
#[derive(Debug, Clone, Serialize)]
pub struct Preview {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The agent that publishes it.
    pub from: String,
    pub versions: Vec<PreviewVersion>,
    /// The version the user said looks right.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished: Option<u32>,
    /// The saved picture the user kept it as.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
}

impl Preview {
    pub fn latest(&self) -> Option<&PreviewVersion> {
        self.versions.last()
    }

    pub fn version(&self, n: u32) -> Option<&PreviewVersion> {
        self.versions.iter().find(|v| v.n == n)
    }

    /// Finished once the user says the newest version looks right, else the newest
    /// version's own state.
    pub fn state(&self) -> PreviewState {
        let latest = self.latest().map_or(0, |v| v.n);
        if self.finished.is_some_and(|f| f >= latest) {
            PreviewState::Done
        } else {
            self.latest().map_or(PreviewState::Review, |v| v.state)
        }
    }

    /// The sentence under it: "Version 3 from claude-code, ready for you."
    pub fn sentence(&self) -> String {
        let n = self.latest().map_or(1, |v| v.n);
        match self.state() {
            PreviewState::Wip => {
                format!("Version {n} from {}, still working on it.", self.from)
            }
            PreviewState::Review => format!("Version {n} from {}, ready for you.", self.from),
            PreviewState::Done => format!("Finished. Version {n} from {}.", self.from),
        }
    }
}

/// What publishing a preview takes.
#[derive(Debug, Clone, Default)]
pub struct NewPreview {
    pub file: PathBuf,
    pub project: Option<String>,
    pub title: Option<String>,
    /// What this version is, or what changed: the message the user reads.
    pub caption: Option<String>,
    pub tags: Vec<String>,
    pub state: Option<PreviewState>,
    /// An earlier preview this is a new version of.
    pub of: Option<String>,
}

/// What publishing did.
#[derive(Debug, Clone, Serialize)]
pub struct Published {
    pub id: String,
    pub version: u32,
    /// The copy Inline keeps, to read back rather than send again.
    pub path: PathBuf,
    pub project: String,
    pub sent: Sent,
    pub message: String,
}

/// What the user said on a version, as an agent reads it.
#[derive(Debug, Clone, Serialize)]
pub struct Feedback {
    pub marks: Vec<Mark>,
    /// The version with the marks drawn on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<PathBuf>,
}

fn version_of(name: &str) -> Option<u32> {
    let stem = name.strip_prefix('v')?;
    let (n, _) = stem.split_once('.')?;
    n.parse().ok()
}

impl Vault {
    fn preview_dir(&self, id: &str) -> PathBuf {
        self.path(&format!("{PREVIEWS_DIR}/{id}"))
    }

    /// Every preview the caller may see, newest first: the user sees all of them, an agent
    /// only its own.
    pub fn previews(&self) -> Vec<Preview> {
        let me = self.me();
        let mut out: Vec<Preview> = match fs::read_dir(self.path(PREVIEWS_DIR)) {
            Ok(entries) => entries
                .flatten()
                .filter_map(|e| self.read_preview(&e.file_name().to_string_lossy()))
                .filter(|p| me == YOU || p.from.eq_ignore_ascii_case(&me))
                .collect(),
            Err(_) => Vec::new(),
        };
        out.sort_by(|a, b| b.id.cmp(&a.id));
        out
    }

    /// One preview by its id, or the first 6 or more characters of it.
    pub fn preview(&self, id: &str) -> Result<Preview> {
        let want = id.trim().to_ascii_uppercase();
        if want.len() < 6 {
            return Err(Error::Invalid(
                "Give a preview's id, or at least its first 6 characters.".into(),
            ));
        }
        let found: Vec<Preview> = self
            .previews()
            .into_iter()
            .filter(|p| p.id.starts_with(&want))
            .collect();
        match found.len() {
            1 => Ok(found
                .into_iter()
                .next()
                .ok_or_else(|| Error::NotFound(format!("There's no preview {}.", id.trim())))?),
            0 => Err(Error::NotFound(format!(
                "There's no preview {}.",
                id.trim()
            ))),
            n => Err(Error::Invalid(format!(
                "{n} previews start with {}. Give more of the id.",
                id.trim()
            ))),
        }
    }

    pub(crate) fn read_preview(&self, id: &str) -> Option<Preview> {
        let dir = self.preview_dir(id);
        let mut versions = Vec::new();
        let mut title: Option<(u32, String)> = None;
        let mut project = None;
        let mut finished = None;
        for e in fs::read_dir(&dir).ok()?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(stem) = name.strip_suffix(".md") else {
                continue;
            };
            if let Some(n) = stem
                .strip_prefix("finished-v")
                .and_then(|n| n.parse::<u32>().ok())
            {
                finished = finished.max(Some(n));
                continue;
            }
            let Some(n) = version_of(&format!("{stem}.md")) else {
                continue;
            };
            let Ok(text) = fs::read_to_string(e.path()) else {
                continue;
            };
            let Ok(doc) = Doc::parse(&text) else { continue };
            let Some(file) = doc.get_str("file") else {
                continue;
            };
            // The newest version's title is the preview's: a version may rename it.
            if let Some(t) = doc.get_str("title")
                && title.as_ref().is_none_or(|(at, _)| n > *at)
            {
                title = Some((n, t));
            }
            if project.is_none() {
                project = doc.get_str("project");
            }
            versions.push(PreviewVersion {
                n,
                path: dir.join(&file),
                file: format!("{PREVIEWS_DIR}/{id}/{file}"),
                from: doc.get_str("from").unwrap_or_else(|| "an agent".into()),
                caption: doc.get_str("caption"),
                tags: doc.get_list("tags"),
                state: doc
                    .get_str("state")
                    .and_then(|s| PreviewState::parse(&s).ok())
                    .unwrap_or_default(),
                created: doc.get_str("created").unwrap_or_default(),
                message: doc.get_str("message").unwrap_or_default(),
            });
        }
        if versions.is_empty() {
            return None;
        }
        versions.sort_by_key(|v| v.n);
        let read = |f: &str, k: &str| {
            fs::read_to_string(dir.join(f))
                .ok()
                .and_then(|t| Doc::parse(&t).ok())
                .and_then(|d| d.get_str(k))
        };
        Some(Preview {
            id: id.to_string(),
            title: title.map_or_else(|| "A preview".into(), |(_, t)| t),
            project,
            from: versions[0].from.clone(),
            finished,
            kept: read("kept.md", "item"),
            versions,
        })
    }

    /// Publishes a picture as a preview, or as a new version of one with `of`. The file is
    /// copied in; the agent gets its path back, not its bytes. It shows on the project's
    /// board, and a message tells the user, unless it's still being worked on.
    pub fn publish_preview(&self, new: NewPreview) -> Result<Published> {
        let me = self.me();
        if me == YOU {
            return Err(Error::Invalid(
                "Previews are how agents show you their work. Run this as an agent, with --agent."
                    .into(),
            ));
        }
        let meta = fs::metadata(&new.file)
            .map_err(|_| Error::NotFound(format!("There's no file at {}.", new.file.display())))?;
        if !meta.is_file() {
            return Err(Error::NotFound(format!(
                "There's no file at {}.",
                new.file.display()
            )));
        }
        if meta.len() > PREVIEW_BYTES {
            return Err(Error::Invalid(format!(
                "That file is over {} MB. Make a smaller picture to preview.",
                PREVIEW_BYTES / 1024 / 1024
            )));
        }
        let bytes = fs::read(&new.file).map_err(|e| Error::io(new.file.display(), e))?;
        let Some((ext, _)) = crate::util::image_ext(&bytes) else {
            return Err(Error::Invalid(
                "A preview is a picture: PNG, JPEG, WebP or GIF.".into(),
            ));
        };
        let earlier = match new.of.as_deref() {
            Some(of) => {
                let p = self.preview(of)?;
                // Agents only see their own previews, so this guards a change to that.
                if !p.from.eq_ignore_ascii_case(&me) {
                    return Err(Error::Invalid(format!(
                        "{} is {}'s preview. Publish your own.",
                        p.id, p.from
                    )));
                }
                Some(p)
            }
            None => None,
        };
        let project = match (&earlier, new.project.as_deref().map(str::trim)) {
            (Some(p), _) if p.project.is_some() => p.project.clone(),
            (_, Some(name)) if !name.is_empty() => Some(self.project(name)?.name),
            _ => self.match_project(self.cwd()).map(|m| m.project.name),
        };
        let Some(project) = project else {
            return Err(Error::Invalid(
                "Say which project it's for with --project. A preview goes on a project's board."
                    .into(),
            ));
        };
        let title = match (&earlier, new.title.as_deref().map(one_line)) {
            (_, Some(t)) if !t.is_empty() => t,
            (Some(p), _) => p.title.clone(),
            _ => new
                .file
                .file_stem()
                .map(|s| s.to_string_lossy().replace(['-', '_'], " "))
                .unwrap_or_else(|| "A preview".into()),
        };
        let state = new.state.unwrap_or_default();
        let id = earlier.as_ref().map_or_else(new_id, |p| p.id.clone());
        let n = earlier
            .as_ref()
            .and_then(|p| p.latest())
            .map_or(1, |v| v.n + 1);
        let file = format!("v{n}.{ext}");
        let message_id = if earlier.is_none() {
            id.clone()
        } else {
            new_id()
        };
        let caption = new
            .caption
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty());

        let mut doc = Doc::default();
        doc.set("preview", id.clone());
        doc.set("version", n as u64);
        doc.set("title", title.clone());
        doc.set("from", me.clone());
        doc.set("project", project.clone());
        doc.set("file", file.clone());
        doc.set("state", state.word());
        doc.set_opt("caption", caption);
        let tags: Vec<String> = new
            .tags
            .iter()
            .map(|t| one_line(t))
            .filter(|t| !t.is_empty())
            .collect();
        if !tags.is_empty() {
            doc.set(
                "tags",
                yaml_serde::Value::Sequence(
                    tags.into_iter().map(yaml_serde::Value::from).collect(),
                ),
            );
        }
        doc.set("message", message_id.clone());
        doc.set("created", now_rfc3339());
        let dir = format!("{PREVIEWS_DIR}/{id}");
        let changes = vec![
            Change::write(format!("{dir}/{file}"), bytes).if_unchanged(None),
            Change::write(format!("{dir}/v{n}.md"), doc.to_text()?).if_unchanged(None),
        ];

        let text = match (state, caption) {
            (_, Some(c)) => c.to_string(),
            (PreviewState::Wip, None) => {
                format!("Version {n} of “{title}”, still working on it.")
            }
            (PreviewState::Done, None) => format!("Version {n} of “{title}” is finished."),
            (PreviewState::Review, None) => {
                format!("Version {n} of “{title}” is ready for you.")
            }
        };
        // A new version answers what the user said on the last one.
        let answering = earlier.as_ref().and_then(|p| {
            self.conversation(&p.id)
                .ok()?
                .messages
                .into_iter()
                .rev()
                .find(|m| m.from == YOU)
                .map(|m| m.id)
        });
        let sent = self.write_message(Outgoing {
            id: &message_id,
            thread: &id,
            reply_to: answering.as_deref(),
            from: &me,
            to: YOU,
            project: Some(&project),
            text: &text,
            preview: Some(&id),
            version: Some(n),
            board: None,
            changes,
            answered_now: state != PreviewState::Review,
            action: Some("publish_preview"),
        })?;
        let path = self.path(&format!("{dir}/{file}"));
        let message = format!(
            "Published version {n} of “{title}” as {id} on {project}'s board. Inline keeps its own copy at {}. \
             The user's feedback {}; publish the next version with --of {id}.",
            path.display(),
            self.how_it_comes_back()
        );
        Ok(Published {
            id,
            version: n,
            path,
            project,
            sent,
            message,
        })
    }

    /// The user's feedback on one version: words, marks, or both. It goes to the agent that
    /// published it, answering its newest message. The version itself never changes: marks
    /// are kept beside it, with a copy drawn on for the agent.
    pub fn preview_feedback(
        &self,
        id: &str,
        version: Option<u32>,
        text: &str,
        marks: &[Mark],
    ) -> Result<Sent> {
        let p = self.user_preview(id)?;
        let v = self.pick_version(&p, version)?;
        let text = match text.trim() {
            "" if marks.is_empty() => {
                return Err(Error::Invalid("Say something, or draw on it.".into()));
            }
            "" => "See my marks.".to_string(),
            t => t.to_string(),
        };
        let message_id = new_id();
        let mut changes = Vec::new();
        if !marks.is_empty() {
            crate::markup::check_marks(marks)?;
            let json = serde_json::to_string_pretty(marks)
                .map_err(|e| Error::Invalid(format!("can't write the marks: {e}")))?;
            let dir = format!("{PREVIEWS_DIR}/{}/feedback", p.id);
            changes
                .push(Change::write(format!("{dir}/{message_id}.json"), json).if_unchanged(None));
            let png = crate::markup::flatten_to_png(&v.path, marks, &self.marks_work_dir()?)?;
            changes.push(Change::write(format!("{dir}/{message_id}.png"), png).if_unchanged(None));
        }
        let parent = self.newest_from_agent(&p)?;
        self.write_message(Outgoing {
            id: &message_id,
            thread: &p.id,
            reply_to: parent.as_deref(),
            from: YOU,
            to: &p.from,
            project: p.project.as_deref(),
            text: &text,
            preview: Some(&p.id),
            version: Some(v.n),
            board: None,
            changes,
            answered_now: false,
            action: Some("preview_feedback"),
        })
    }

    /// The user says a version looks right (the newest when none is named): the agent is
    /// told, and the preview is finished while no newer version comes.
    pub fn finish_preview(&self, id: &str, version: Option<u32>) -> Result<Sent> {
        let p = self.user_preview(id)?;
        let v = self.pick_version(&p, version)?;
        let mut doc = Doc::default();
        doc.set("preview", p.id.clone());
        doc.set("version", v.n as u64);
        doc.set("by", YOU);
        doc.set("at", now_rfc3339());
        let rel = format!("{PREVIEWS_DIR}/{}/finished-v{}.md", p.id, v.n);
        if p.finished.is_some_and(|f| f >= v.n) {
            return Err(Error::Invalid(format!(
                "Version {} of {} is already finished.",
                v.n, p.title
            )));
        }
        let parent = self.newest_from_agent(&p)?;
        self.write_message(Outgoing {
            id: &new_id(),
            thread: &p.id,
            reply_to: parent.as_deref(),
            from: YOU,
            to: &p.from,
            project: p.project.as_deref(),
            text: &format!("Looks right: version {} of “{}” is finished.", v.n, p.title),
            preview: Some(&p.id),
            version: Some(v.n),
            board: None,
            changes: vec![Change::write(rel, doc.to_text()?).if_unchanged(None)],
            answered_now: false,
            action: Some("finish_preview"),
        })
    }

    /// Keeps a version as a saved picture of the project, for good. Returns the saved id.
    /// A kept preview isn't cleared with old conversations.
    pub fn keep_preview(&self, id: &str, version: Option<u32>) -> Result<String> {
        let p = self.user_preview(id)?;
        if let Some(item) = &p.kept {
            return Ok(item.clone());
        }
        let v = self.pick_version(&p, version)?;
        let new = NewSaved {
            title: Some(p.title.clone()),
            image: Some(ImageInput::Path(v.path.clone())),
            body: v.caption.clone().unwrap_or_default(),
            ..Default::default()
        };
        let saved = match &p.project {
            Some(name) => self.keep_for_project(name, new)?,
            None => self.save_item(new)?,
        };
        let mut doc = Doc::default();
        doc.set("preview", p.id.clone());
        doc.set("version", v.n as u64);
        doc.set("item", saved.id.clone());
        doc.set("at", now_rfc3339());
        let lock = self.write_lock()?;
        let kept = self.commit_locked(
            &lock,
            "keep_preview",
            Vec::new(),
            vec![p.id.clone(), saved.id.clone()],
            vec![
                Change::write(format!("{PREVIEWS_DIR}/{}/kept.md", p.id), doc.to_text()?)
                    .if_unchanged(None),
            ],
            None,
        );
        drop(lock);
        match kept {
            Ok(_) => Ok(saved.id),
            // Kept at the same moment from elsewhere: that one stands, and this copy goes.
            Err(e) => {
                let _ = self.remove_item(&saved.id);
                match self.read_preview(&p.id).and_then(|p| p.kept) {
                    Some(item) => Ok(item),
                    None => Err(e),
                }
            }
        }
    }

    /// The marks the user sent with a message, and the picture with them drawn on.
    pub fn feedback_of(&self, preview: &str, message: &str) -> Option<Feedback> {
        let dir = self.path(&format!("{PREVIEWS_DIR}/{preview}/feedback"));
        let marks: Vec<Mark> =
            serde_json::from_slice(&fs::read(dir.join(format!("{message}.json"))).ok()?).ok()?;
        let png = dir.join(format!("{message}.png"));
        Some(Feedback {
            marks,
            picture: png.is_file().then_some(png),
        })
    }

    fn user_preview(&self, id: &str) -> Result<Preview> {
        if self.me() != YOU {
            return Err(Error::Invalid(
                "Only the user answers on a preview this way. Agents reply to its messages.".into(),
            ));
        }
        self.preview(id)
    }

    fn pick_version<'a>(&self, p: &'a Preview, n: Option<u32>) -> Result<&'a PreviewVersion> {
        match n {
            Some(n) => p
                .version(n)
                .ok_or_else(|| Error::NotFound(format!("{} has no version {n}.", p.title))),
            None => p
                .latest()
                .ok_or_else(|| Error::NotFound(format!("{} has no versions.", p.id))),
        }
    }

    /// The newest message from the preview's agent in its conversation.
    fn newest_from_agent(&self, p: &Preview) -> Result<Option<String>> {
        Ok(self
            .conversation(&p.id)?
            .messages
            .into_iter()
            .rev()
            .find(|m| who(&m.from).eq_ignore_ascii_case(&p.from))
            .map(|m| m.id))
    }

    fn marks_work_dir(&self) -> Result<PathBuf> {
        let dir = self.plugin_cache_dir("snip").join("work");
        fs::create_dir_all(&dir).map_err(|e| Error::io(dir.display(), e))?;
        Ok(dir)
    }

    /// Files of previews whose conversation is cleared, unless kept. For the clearing.
    pub(crate) fn preview_files(&self, id: &str) -> Option<Vec<String>> {
        let dir = self.preview_dir(id);
        if !dir.is_dir() || dir.join("kept.md").exists() {
            return None;
        }
        let mut out = Vec::new();
        collect_files(&dir, &format!("{PREVIEWS_DIR}/{id}"), &mut out);
        Some(out)
    }

    /// A preview is kept, so its conversation stays too.
    pub(crate) fn preview_kept(&self, id: &str) -> bool {
        self.preview_dir(id).join("kept.md").exists()
    }
}

fn collect_files(dir: &Path, rel: &str, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let p = e.path();
        if p.is_dir() {
            collect_files(&p, &format!("{rel}/{name}"), out);
        } else {
            out.push(format!("{rel}/{name}"));
        }
    }
}
