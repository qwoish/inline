//! Ctrl+Z and Ctrl+Shift+Z outside text and boards: the last thing you did in Inline since it
//! started. The vault's log knows its own part. Recordings are files outside the vault, so what
//! was done to those is kept here beside it.

use std::path::PathBuf;

use gpui::{App, Context, Global, Window};
use inline_core::{Error, OwnChange, new_change_id};

use super::MainWindow;
use super::clips::clip_address;
use crate::first_party::recorder::ClipsMade;
use crate::window_keys::WindowKey;

/// Before a file step's id where a change's id goes.
const FILE: &str = "file:";

/// Something done to a recording that can be taken back.
#[derive(Clone)]
struct FileStep {
    /// When it was done last, in the order of the log's change ids.
    at: String,
    id: String,
    said: String,
    /// The file as it was, and as it is now. Undone, the other way round.
    from: PathBuf,
    to: PathBuf,
    removed: bool,
    undone: bool,
}

#[derive(Default)]
struct FileSteps(Vec<FileStep>);

impl Global for FileSteps {}

/// A recording was removed (moved aside) or renamed. Gives what a toast's Undo carries.
pub(crate) fn file_done(
    said: String,
    from: PathBuf,
    to: PathBuf,
    removed: bool,
    cx: &mut App,
) -> String {
    let id = new_change_id();
    let steps = &mut cx.default_global::<FileSteps>().0;
    // What was undone before it stays undone.
    steps.retain(|s| !s.undone);
    steps.push(FileStep {
        at: id.clone(),
        id: id.clone(),
        said,
        from,
        to,
        removed,
        undone: false,
    });
    format!("{FILE}{id}")
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_lowercase().chain(c).collect())
}

impl FileStep {
    /// Undoes it, or does it again.
    fn turn(&mut self) -> Result<(), String> {
        let done = match (self.removed, self.undone) {
            (true, false) => inline_core::restore_recording(&self.to),
            (true, true) => inline_core::remove_recording(&self.to, &inline_core::today()),
            (false, _) => {
                let name = self.from.file_stem().unwrap_or_default().to_string_lossy();
                inline_core::rename_recording(&self.to, &name)
            }
        }
        .map_err(|e| e.to_string())?;
        self.from = std::mem::replace(&mut self.to, done);
        self.undone = !self.undone;
        self.at = new_change_id();
        Ok(())
    }
}

impl MainWindow {
    /// Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y where nothing nearer has them.
    pub(super) fn undo_key(
        &mut self,
        key: Option<WindowKey>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let back = match key {
            Some(WindowKey::Undo) => true,
            Some(WindowKey::Redo) => false,
            _ => return false,
        };
        self.save_note_body(cx);
        let next = if back {
            self.next_undo(cx)
        } else {
            self.next_redo(cx)
        };
        // Hiding a row or removing a category is only in the settings, not in the log.
        if back
            && let Some(op) = self
                .shell
                .own
                .newer_step(next.as_ref().map(|n| n.op.as_str()))
        {
            self.toasts
                .retain(|t| t.undo_op.as_deref() != Some(op.as_str()));
            return self.unhide_picked(&op, cx) || self.unhide_box(&op, cx);
        }
        match next {
            Some(next) => self.take_back(&next.op, Some((next.said, back)), window, cx),
            None => {
                let what = if back {
                    "Nothing to undo since Inline started. History has the rest."
                } else {
                    "Nothing to redo."
                };
                self.push_toast(what.into(), None, None, cx);
            }
        }
        true
    }

    /// Puts a removed recording back, as the step it was removed with when that's from now.
    pub(super) fn put_clip_back(
        &mut self,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let step = cx
            .default_global::<FileSteps>()
            .0
            .iter()
            .find(|s| s.removed && !s.undone && s.to == path)
            .map(|s| (format!("{FILE}{}", s.id), s.said.clone()));
        if let Some((op, said)) = step {
            return self.take_back(&op, Some((said, true)), window, cx);
        }
        let said = match inline_core::restore_recording(path) {
            Ok(back) => format!(
                "Put back: {}",
                back.file_stem().unwrap_or_default().to_string_lossy()
            ),
            Err(e) => e.to_string(),
        };
        cx.default_global::<ClipsMade>().0 += 1;
        self.read_new_clips(cx);
        self.push_toast(said, None, None, cx);
    }

    fn next_undo(&self, cx: &mut Context<Self>) -> Option<OwnChange> {
        let own = self.vault.own_change(&self.started_at).ok().flatten();
        let file = cx
            .default_global::<FileSteps>()
            .0
            .iter()
            .rev()
            .find(|s| !s.undone);
        match (own, file) {
            (Some(o), Some(f)) if o.op > f.id => Some(o),
            (_, Some(f)) => Some(f.own()),
            (o, None) => o,
        }
    }

    fn next_redo(&self, cx: &mut Context<Self>) -> Option<OwnChange> {
        let own = self.vault.own_undone(&self.started_at).ok().flatten();
        let last = self.vault.own_change(&self.started_at).ok().flatten();
        let steps = &cx.default_global::<FileSteps>().0;
        let newest = steps.iter().filter(|s| !s.undone).map(|s| &s.id).max();
        let own = own.filter(|o| newest.is_none_or(|n| *n < o.op));
        let file = steps
            .iter()
            .filter(|s| s.undone && last.as_ref().is_none_or(|l| l.op < s.at))
            .max_by(|a, b| a.at.cmp(&b.at));
        match (own, file) {
            (Some(o), Some(f)) if o.op > f.at => Some(o),
            (_, Some(f)) => Some(f.own()),
            (o, None) => o,
        }
    }

    /// Undoes the change with this id, or does it again when that was an undo. `said` has what
    /// it was, and whether it's being taken back.
    pub(super) fn take_back(
        &mut self,
        op: &str,
        said: Option<(String, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let done = match op.strip_prefix(FILE) {
            Some(id) => {
                let steps = &cx.default_global::<FileSteps>().0;
                let Some(mut step) = steps.iter().find(|s| s.id == id).cloned() else {
                    return;
                };
                // Its player has the file open, and Windows won't move it then.
                let playing = self
                    .player
                    .as_ref()
                    .is_some_and(|p| p.read(cx).path() == step.to);
                if playing {
                    self.player = None;
                }
                let back = !step.undone;
                let done = step.turn();
                let said = (step.said.clone(), back);
                if done.is_ok() && !step.removed {
                    let (from, to) = (clip_address(&step.from), clip_address(&step.to));
                    self.shell.tabs.moved(&from, &to);
                }
                if let Some(s) = cx
                    .default_global::<FileSteps>()
                    .0
                    .iter_mut()
                    .find(|s| s.id == id)
                {
                    *s = step;
                }
                if playing {
                    self.show_tab(window, cx);
                }
                cx.default_global::<ClipsMade>().0 += 1;
                self.read_new_clips(cx);
                self.read_history(cx);
                done.map(|()| (op.to_string(), Some(said)))
            }
            None => match self.vault.undo(Some(op)) {
                Ok(done) => {
                    self.reload_from_vault(cx);
                    Ok((done.op, said))
                }
                Err(e) => {
                    if matches!(e, Error::Conflict(_)) {
                        self.reload_from_vault(cx);
                    }
                    Err(undo_problem(&e))
                }
            },
        };
        match done {
            Ok((op, said)) => {
                let (words, next) = match said {
                    Some((what, true)) => (format!("Undone: {}", lower_first(&what)), "Redo"),
                    Some((what, false)) => (format!("Done again: {}", lower_first(&what)), "Undo"),
                    None => ("Undone".to_string(), "Redo"),
                };
                self.push_toast(words, Some(next.into()), Some(op), cx);
            }
            Err(e) => self.push_toast(e, None, None, cx),
        }
    }
}

impl FileStep {
    fn own(&self) -> OwnChange {
        OwnChange {
            op: format!("{FILE}{}", self.id),
            said: self.said.clone(),
        }
    }
}

/// Why something can't be undone, for people: the core's words are for agents, with ids.
pub(super) fn undo_problem(e: &Error) -> String {
    match e {
        Error::Conflict(_) => {
            "It was changed again since, so undoing it would lose that. Undo the newer change first."
                .into()
        }
        e => e.to_string(),
    }
}
