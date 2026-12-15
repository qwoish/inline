use std::fs;

use crate::ops::Names;
use crate::store::{Change, sha256_hex};
use crate::util::{new_id, one_line, slug};
use crate::{Doc, Error, Result, Saved, Vault};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileTextKind {
    Workflow,
    Prompt,
}

impl ProfileTextKind {
    fn directory(self) -> &'static str {
        match self {
            Self::Workflow => "workflows",
            Self::Prompt => "prompts",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProfileText {
    pub id: String,
    pub title: String,
    pub when: Option<String>,
    pub profile: String,
    pub kind: ProfileTextKind,
    pub body: String,
    relative: String,
    doc: Doc,
    builtin: bool,
}

impl ProfileText {
    pub fn user_said(&self) -> Option<String> {
        self.doc.get_str("user_said")
    }
}

impl Vault {
    pub fn profile_texts(&self, profile: &str, kind: ProfileTextKind) -> Result<Vec<ProfileText>> {
        self.profile_texts_with_problems(profile, kind)
            .map(|(items, _)| items)
    }

    /// Reads workflows or prompts for `profile`, skipping malformed `.md` files and returning
    /// any read/parse problems so a single corrupt file never breaks `start` or `load`.
    pub fn profile_texts_with_problems(
        &self,
        profile: &str,
        kind: ProfileTextKind,
    ) -> Result<(Vec<ProfileText>, Vec<String>)> {
        let profile = crate::vault::check_profile_name(profile)?;
        let relative = format!("{}/{}", Self::profile_rel(&profile), kind.directory());
        let entries = match fs::read_dir(self.path(&relative)) {
            Ok(entries) => Some(entries),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(Error::io(&relative, error)),
        };
        let mut result = Vec::new();
        let mut problems = Vec::new();
        for entry in entries.into_iter().flatten() {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    problems.push(format!("{relative}: {error}"));
                    continue;
                }
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "profile.md" {
                continue;
            }
            let Some(stem) = name
                .strip_suffix(".md")
                .filter(|stem| !stem.starts_with('.'))
            else {
                continue;
            };
            if !entry.file_type().is_ok_and(|file| file.is_file()) {
                continue;
            }
            let path = format!("{relative}/{name}");
            let text = match fs::read_to_string(entry.path()) {
                Ok(text) => text,
                Err(error) => {
                    problems.push(format!("{path}: {error}"));
                    continue;
                }
            };
            let doc = match Doc::parse(&text) {
                Ok(doc) => doc,
                Err(error) => {
                    problems.push(format!("{path}: {error}"));
                    continue;
                }
            };
            result.push(ProfileText {
                id: doc.get_str("id").unwrap_or_else(|| path.clone()),
                title: doc.get_str("title").unwrap_or_else(|| stem.to_owned()),
                when: doc.get_str("when"),
                profile: profile.clone(),
                kind,
                body: doc.body.clone(),
                relative: path,
                doc,
                builtin: false,
            });
        }
        if profile == "ui"
            && kind == ProfileTextKind::Workflow
            && self.profile_exists("ui")
            && !self
                .path(UI_WORKFLOW_REL)
                .try_exists()
                .map_err(|e| Error::io(UI_WORKFLOW_REL, e))?
            && !self
                .path(UI_WORKFLOW_REMOVED)
                .try_exists()
                .map_err(|e| Error::io(UI_WORKFLOW_REMOVED, e))?
        {
            let mut doc = Doc::default();
            doc.set("id", "ui-references-sketch-approval");
            doc.set("title", "References, sketch, approval");
            doc.set("when", "When designing a user interface.");
            doc.set("user_said", "When doing UI: first references, then a sketch, and never go fully into the full design without approval.");
            doc.body = UI_WORKFLOW.into();
            result.push(ProfileText {
                id: "ui-references-sketch-approval".into(),
                title: "References, sketch, approval".into(),
                when: Some("When designing a user interface.".into()),
                profile,
                kind,
                body: UI_WORKFLOW.into(),
                relative: UI_WORKFLOW_REL.into(),
                doc,
                builtin: true,
            });
        }
        result.sort_by(|a, b| {
            a.title
                .to_ascii_lowercase()
                .cmp(&b.title.to_ascii_lowercase())
                .then_with(|| a.relative.cmp(&b.relative))
        });
        Ok((result, problems))
    }

    pub fn save_profile_text(
        &self,
        profile: &str,
        kind: ProfileTextKind,
        existing: Option<&ProfileText>,
        title: &str,
        when: Option<&str>,
        body: &str,
    ) -> Result<Saved> {
        let profile = crate::vault::check_profile_name(profile)?;
        let title = one_line(title);
        if title.is_empty() || body.trim().is_empty() {
            return Err(Error::Invalid("Give the item a title and text.".into()));
        }
        let lock = self.write_lock()?;
        if !self.profile_exists(&profile) {
            return Err(Error::NotFound(format!(
                "Profile {profile} does not exist."
            )));
        }
        let (rel, mut doc, expected) = if let Some(original) = existing {
            if original.profile != profile || original.kind != kind {
                return Err(Error::Invalid(
                    "The item belongs to another collection.".into(),
                ));
            }
            let expected = if original.builtin {
                if self
                    .path(UI_WORKFLOW_REMOVED)
                    .try_exists()
                    .map_err(|e| Error::io(UI_WORKFLOW_REMOVED, e))?
                {
                    return Err(Error::Conflict("The default workflow was removed.".into()));
                }
                None
            } else {
                let raw = self.current_doc_bytes(&original.relative, &original.doc)?;
                Some(sha256_hex(raw.as_bytes()))
            };
            (original.relative.clone(), original.doc.clone(), expected)
        } else {
            let dir = format!("{}/{}", Self::profile_rel(&profile), kind.directory());
            let mut names = Names::new(self);
            // Never allocate the builtin UI workflow's reserved path for a brand-new user
            // workflow, so it neither shadows the virtual default nor collides with
            // `.default-removed` if the default was previously removed.
            if profile == "ui" && kind == ProfileTextKind::Workflow {
                names.reserve(UI_WORKFLOW_REL);
            }
            let stem = names.free(&dir, &slug(&title), &["md"]);
            let mut doc = Doc::default();
            doc.set("id", new_id());
            (format!("{stem}.md"), doc, None)
        };
        doc.set("title", title);
        let when = when.map(one_line).filter(|w| !w.is_empty());
        if let Some(when) = when {
            doc.set("when", when);
        } else {
            doc.remove("when");
        }
        doc.body = body.to_owned();
        let id = doc.get_str("id").unwrap_or_else(|| rel.clone());
        let op = self.commit_locked(
            &lock,
            "save_profile_text",
            vec![profile.clone()],
            vec![id.clone()],
            vec![Change::write(&rel, doc.to_text()?).if_unchanged(expected)],
            None,
        )?;
        Ok(Saved {
            kind: kind.directory().into(),
            id,
            profile,
            path: self.path(&rel).to_string_lossy().into_owned(),
            status: None,
            screenshot: None,
            op: Some(op),
            message: "Saved.".into(),
        })
    }

    pub fn remove_profile_text(&self, original: &ProfileText) -> Result<String> {
        let lock = self.write_lock()?;
        let mut changes = Vec::new();
        if original.builtin {
            if self
                .path(&original.relative)
                .try_exists()
                .map_err(|e| Error::io(&original.relative, e))?
            {
                return Err(Error::Conflict("The default workflow was edited.".into()));
            }
        } else {
            let raw = self.current_doc_bytes(&original.relative, &original.doc)?;
            changes.push(
                Change::delete(&original.relative).if_unchanged(Some(sha256_hex(raw.as_bytes()))),
            );
        }
        if original.relative == UI_WORKFLOW_REL
            && !self
                .path(UI_WORKFLOW_REMOVED)
                .try_exists()
                .map_err(|e| Error::io(UI_WORKFLOW_REMOVED, e))?
        {
            changes
                .push(Change::write(UI_WORKFLOW_REMOVED, b"removed\n".to_vec()).if_unchanged(None));
        }
        self.commit_locked(
            &lock,
            "remove_profile_text",
            vec![original.profile.clone()],
            vec![original.id.clone()],
            changes,
            None,
        )
    }
}

pub(crate) const UI_WORKFLOW_REL: &str = "profiles/ui/workflows/references-sketch-approval.md";
const UI_WORKFLOW_REMOVED: &str = "profiles/ui/workflows/.default-removed";
pub(crate) const UI_WORKFLOW: &str = "1. Collect relevant reference examples.\n2. Show the user a sketch.\n3. Wait for the user's approval before building the full design.\n";
