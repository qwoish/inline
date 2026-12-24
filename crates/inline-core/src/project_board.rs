//! Every project comes with a board: the ground its references, designs, work in progress and
//! documents are laid out on for the user to look at. Its four frames are open, so any agent
//! may fill them, where on other boards an agent's things wait in To place.

use std::collections::HashSet;

use crate::boards::{BoardEdit, NewNode, What};
use crate::store::{Change, sha256_hex};
use crate::{Error, ImageInput, NewSaved, Result, Saved, SavedKind, Target, Vault};

/// The frames, two by two.
pub const PROJECT_FRAMES: [&str; 4] = ["References", "Designs and pieces", WORK_FRAME, "Documents"];
/// Where the pictures it should look like go.
const REFERENCES_FRAME: &str = PROJECT_FRAMES[0];
/// Where previews of an agent's work go.
pub(crate) const WORK_FRAME: &str = "Work in progress";

const FRAME: (f64, f64) = (960.0, 600.0);
const GAP: f64 = 60.0;

impl Vault {
    /// Makes a project's board when it has none. Says whether it did.
    pub fn give_project_board(&self, project: &str) -> Result<bool> {
        // The frames are the user's, whoever's agent set the project up, so none removes them.
        let me = self.clone().with_agent("app");
        let about = format!("project:{project}");
        if me.boards().iter().any(|b| b.is_place_board(&about)) {
            return Ok(false);
        }
        let title = format!("{} board", me.project(project)?.title());
        let board = me.new_board_as(crate::boards::PLACED, &title, Some(&about), None)?;
        let frames = PROJECT_FRAMES.iter().enumerate().map(|(i, name)| {
            let (col, row) = ((i % 2) as f64, (i / 2) as f64);
            BoardEdit::Add(
                NewNode::new(What::Frame((*name).into()))
                    .at(col * (FRAME.0 + GAP), row * (FRAME.1 + GAP))
                    .size(FRAME.0, FRAME.1)
                    .open(),
            )
        });
        me.edit_board_as(crate::boards::PLACED, &board.slug, frames.collect())?;
        Ok(true)
    }

    /// Keeps a picture as one of a project's references: agents see it, it stands for the
    /// project where a picture is shown, and it's laid in the References frame of its board.
    pub fn add_project_reference(
        &self,
        project: &str,
        title: &str,
        image: ImageInput,
    ) -> Result<Saved> {
        self.keep_for_project(
            project,
            NewSaved {
                title: Some(title.into()),
                image: Some(image),
                ..Default::default()
            },
        )
    }

    /// Where a picture can be kept as a reference: every project, then every profile. Each
    /// place that offers it offers all of these.
    pub fn reference_places(&self) -> Vec<(Target, String)> {
        let (projects, _) = self.projects();
        let mut projects: Vec<(Target, String)> = projects
            .into_iter()
            .map(|p| (p.title(), p))
            .map(|(title, p)| (Target::Project(p.name), title))
            .collect();
        projects.sort_by_key(|(_, title)| title.to_lowercase());
        let profiles = self.profile_list().unwrap_or_default().into_iter();
        projects.extend(profiles.map(|p| (Target::Profile(p.name), p.title)));
        projects
    }

    /// Keeps a picture as a reference of a project or a profile, with a line about it.
    pub fn keep_reference(
        &self,
        to: &Target,
        title: &str,
        words: Option<&str>,
        image: Option<ImageInput>,
    ) -> Result<Saved> {
        match to {
            Target::Profile(p) => self.save_reference(p, title, words, words, image, None),
            Target::Project(_) if image.is_none() => Err(Error::Invalid(
                "A project's references are pictures. Paste, snip or attach one first.".into(),
            )),
            Target::Project(p) => {
                let new = NewSaved {
                    title: Some(title.into()),
                    body: words.unwrap_or_default().into(),
                    image,
                    ..Default::default()
                };
                self.keep_for_project(p, new)
            }
            _ => Err(Error::Invalid(
                "A reference goes to project:<name> or profile:<name>.".into(),
            )),
        }
    }

    /// Makes a picture in Saved one of a project's references. One that belongs to nothing yet
    /// becomes it as it is; one that belongs somewhere else is kept there too, as a copy.
    pub fn saved_to_project(&self, id: &str, project: &str) -> Result<Saved> {
        let about = Target::Project(self.project(project)?.name);
        let note = self.find_note(&format!("id:{id}"))?;
        if note.saved_kind() != Some(SavedKind::Picture) {
            return Err(Error::Invalid(
                "Only a picture can be a project's reference.".into(),
            ));
        }
        if note.about().is_some_and(|a| a != about) {
            let (_, path) = self
                .note_first_image(&note)
                .ok_or_else(|| Error::NotFound("Its picture is gone.".into()))?;
            let new = NewSaved {
                title: Some(note.title()),
                body: note.saved_note(),
                image: Some(ImageInput::Path(path)),
                ..Default::default()
            };
            return self.keep_for_project(project, new);
        }
        let saved = self.share_saved_about(&note.id, &about)?;
        self.lay_in_references(&about.to_string(), &saved.id);
        Ok(saved)
    }

    fn share_saved_about(&self, id: &str, about: &Target) -> Result<Saved> {
        let lock = self.write_lock()?;
        let mut note = self.find_note(&format!("id:{id}"))?;
        let says = format!("Kept in {} as a reference.", self.about_label(about));
        if note.is_shared() && note.about().as_ref() == Some(about) {
            return Ok(self.note_saved(&note, None, says));
        }
        let raw = self.current_doc_bytes(&note.rel, &note.doc)?;
        note.doc.set("about", about.to_string());
        note.doc.set("share", "agents");
        let change = Change::write(note.rel.clone(), note.doc.to_text()?)
            .if_unchanged(Some(sha256_hex(raw.as_bytes())));
        let ids = vec![note.id.clone()];
        let op = self.commit_locked(&lock, "edit_saved", vec![], ids, vec![change], None)?;
        Ok(self.note_saved(&note, Some(op), says))
    }

    pub(crate) fn keep_for_project(&self, project: &str, new: NewSaved) -> Result<Saved> {
        let target = Target::Project(self.project(project)?.name);
        let about = target.to_string();
        let mut saved = self.save_item(NewSaved {
            about: Some(about.clone()),
            share: Some(true),
            ..new
        })?;
        saved.message = format!("Kept in {} as a reference.", self.about_label(&target));
        self.lay_in_references(&about, &saved.id);
        Ok(saved)
    }

    /// Puts a picture in the References frame of the place's own board.
    fn lay_in_references(&self, about: &str, id: &str) {
        // One without that frame finds it in To place, as any board does.
        let board = self
            .boards()
            .into_iter()
            .filter(|b| b.is_place_board(about))
            .min_by(|a, b| a.slug.cmp(&b.slug))
            .and_then(|b| self.find_board(&b.slug).ok());
        let framed = board
            .as_ref()
            .filter(|b| !b.item_ids().iter().any(|i| i.eq_ignore_ascii_case(id)));
        let framed = framed.and_then(|b| {
            let here = |n: &&crate::BoardNode| n.open && n.text == REFERENCES_FRAME;
            Some((b, b.nodes.iter().find(here)?.id.clone()))
        });
        if let Some((b, frame)) = framed {
            let mut seen = b.seen.clone();
            seen.push(id.to_string());
            let put = NewNode {
                frame: Some(frame),
                ..NewNode::new(What::Item(id.to_string()))
            };
            let edits = vec![BoardEdit::Add(put), BoardEdit::Seen { items: seen }];
            // It's kept either way: a board that can't be written now has it wait there.
            let _ = self.edit_board_as(crate::boards::PLACED, &b.slug, edits);
        }
    }

    /// A project was undone: its board goes too, unless something was put on it.
    pub(crate) fn drop_untouched_boards(&self) {
        let me = self.clone().with_agent("app");
        for b in me.boards() {
            let gone = b
                .about
                .as_deref()
                .and_then(|a| a.strip_prefix("project:"))
                .is_some_and(|p| me.project(p).is_err());
            if gone
                && me.find_board(&b.slug).is_ok_and(|b| {
                    b.edges.is_empty() && !b.nodes.is_empty() && b.nodes.iter().all(|n| n.open)
                })
            {
                let _ = me.remove_board(&b.slug);
            }
        }
    }

    /// Gives every project without a board one. Returns how many it made.
    pub fn give_projects_boards(&self) -> usize {
        let have: HashSet<String> = self.boards().into_iter().filter_map(|b| b.about).collect();
        self.projects()
            .0
            .iter()
            .filter(|p| !have.contains(&format!("project:{}", p.name)))
            .filter(|p| self.give_project_board(&p.name).unwrap_or_default())
            .count()
    }
}
