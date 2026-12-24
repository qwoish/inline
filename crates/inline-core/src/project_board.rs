//! Every project comes with a board: the ground its references, designs, work in progress and
//! documents are laid out on for the user to look at. Its four frames are open, so any agent
//! may fill them, where on other boards an agent's things wait in To place.

use std::collections::HashSet;

use crate::boards::{BoardEdit, NewNode, What};
use crate::{ImageInput, NewSaved, Result, Saved, Vault};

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
        let about = format!("project:{}", self.project(project)?.name);
        let saved = self.save_item(NewSaved {
            title: Some(title.into()),
            about: Some(about.clone()),
            share: Some(true),
            image: Some(image),
            ..Default::default()
        })?;
        // One without that frame finds it in To place, as any board does.
        let board = self
            .boards()
            .into_iter()
            .filter(|b| b.is_place_board(&about))
            .min_by(|a, b| a.slug.cmp(&b.slug))
            .and_then(|b| self.find_board(&b.slug).ok());
        let framed = board.as_ref().and_then(|b| {
            let here = |n: &&crate::BoardNode| n.open && n.text == REFERENCES_FRAME;
            Some((b, b.nodes.iter().find(here)?.id.clone()))
        });
        if let Some((b, frame)) = framed {
            let mut seen = b.seen.clone();
            seen.push(saved.id.clone());
            let put = NewNode {
                frame: Some(frame),
                ..NewNode::new(What::Item(saved.id.clone()))
            };
            let edits = vec![BoardEdit::Add(put), BoardEdit::Seen { items: seen }];
            // It's kept either way: a board that can't be written now has it wait there.
            let _ = self.edit_board_as(crate::boards::PLACED, &b.slug, edits);
        }
        Ok(saved)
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
