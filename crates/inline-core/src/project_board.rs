//! Every project comes with a board: the ground its references, designs, work in progress and
//! documents are laid out on for the user to look at. Its four frames are open, so any agent
//! may fill them, where on other boards an agent's things wait in To place.

use std::collections::HashSet;

use crate::boards::{BoardEdit, NewNode, What};
use crate::{Result, Vault};

/// The frames, two by two.
pub const PROJECT_FRAMES: [&str; 4] = ["References", "Designs and pieces", WORK_FRAME, "Documents"];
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
        if me
            .boards()
            .iter()
            .any(|b| b.about.as_deref() == Some(about.as_str()))
        {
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
