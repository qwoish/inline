//! Ctrl+Z and Ctrl+Shift+Z outside text and boards: the last thing you did in Inline since it
//! started. The vault's log knows its own part. What it can't know is kept here beside it: what
//! was done to recordings, which are files outside the vault, and how you arranged the sidebar
//! and what you hid, which only the settings have.

use std::path::PathBuf;

use gpui::{App, Context, Global, Window};
use inline_core::{Error, OwnChange, new_change_id};

use super::MainWindow;
use super::clips::clip_address;
use crate::first_party::recorder::ClipsMade;
use crate::settings::Arranged;
use crate::window_keys::WindowKey;

/// Before a step's id where a change's id goes.
const STEP: &str = "step:";

/// Something done outside the vault that can be taken back.
#[derive(Clone)]
struct Step {
    /// When it was done last, in the order of the log's change ids.
    at: String,
    id: String,
    said: String,
    what: What,
    undone: bool,
}

#[derive(Clone)]
enum What {
    /// A recording, as it was and as it is now. Undone, the other way round.
    File {
        from: PathBuf,
        to: PathBuf,
        removed: bool,
    },
    /// The sidebar and what's hidden, before and after.
    Arranged {
        was: Box<Arranged>,
        now: Box<Arranged>,
    },
}

#[derive(Default)]
struct Steps(
    Vec<Step>,
    /// Changes in the vault that can't be undone any more, because what they changed was
    /// changed again. Ctrl+Z goes past them.
    Vec<String>,
);

impl Global for Steps {}

impl Steps {
    /// Gives what a toast's Undo carries.
    fn done(&mut self, said: String, what: What) -> String {
        let id = new_change_id();
        // What was undone before it stays undone.
        self.0.retain(|s| !s.undone);
        self.0.push(Step {
            at: id.clone(),
            id: id.clone(),
            said,
            what,
            undone: false,
        });
        format!("{STEP}{id}")
    }
}

/// A recording was removed (moved aside) or renamed. Gives what a toast's Undo carries.
pub(crate) fn file_done(
    said: String,
    from: PathBuf,
    to: PathBuf,
    removed: bool,
    cx: &mut App,
) -> String {
    cx.default_global::<Steps>()
        .done(said, What::File { from, to, removed })
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_lowercase().chain(c).collect())
}

/// Undoes what was done to a recording, or does it again.
fn turn_file(
    from: &mut PathBuf,
    to: &mut PathBuf,
    removed: bool,
    undone: bool,
) -> Result<(), String> {
    let done = match (removed, undone) {
        (true, false) => inline_core::restore_recording(to),
        (true, true) => inline_core::remove_recording(to, &inline_core::today()),
        (false, _) => {
            let name = from.file_stem().unwrap_or_default().to_string_lossy();
            inline_core::rename_recording(to, &name)
        }
    }
    .map_err(|e| e.to_string())?;
    *from = std::mem::replace(to, done);
    Ok(())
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

    /// The sidebar was arranged another way than it `was`, or something was hidden: keeps it,
    /// and gives what a toast's Undo carries. Nothing when it's as it was.
    pub(super) fn arranged(
        &mut self,
        was: Arranged,
        said: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.keep_tabs();
        cx.notify();
        let now = self.settings.arranged();
        (now != was).then(|| {
            let (was, now) = (Box::new(was), Box::new(now));
            cx.default_global::<Steps>()
                .done(said.into(), What::Arranged { was, now })
        })
    }

    /// The same, as part of what was arranged last: a category's name once it's made.
    pub(super) fn arranged_with_last(&mut self, said: String, cx: &mut Context<Self>) {
        self.keep_tabs();
        cx.notify();
        let after = self.settings.arranged();
        if let Some(Step {
            what: What::Arranged { now, .. },
            said: was_said,
            undone: false,
            ..
        }) = cx.default_global::<Steps>().0.last_mut()
        {
            (**now, *was_said) = (after, said);
        }
    }

    /// Puts a removed recording back, as the step it was removed with when that's from now.
    pub(super) fn put_clip_back(
        &mut self,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let step = cx
            .default_global::<Steps>()
            .0
            .iter()
            .filter(|s| !s.undone)
            .find(|s| matches!(&s.what, What::File { to, removed: true, .. } if to == path))
            .map(|s| (format!("{STEP}{}", s.id), s.said.clone()));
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
        let past = cx.default_global::<Steps>().1.clone();
        let own = self.vault.own_change(&self.started_at, &past);
        let own = own.ok().flatten();
        let file = cx
            .default_global::<Steps>()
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
        let past = cx.default_global::<Steps>().1.clone();
        let own = self.vault.own_undone(&self.started_at, &past);
        let own = own.ok().flatten();
        let last = self.vault.own_change(&self.started_at, &past);
        let last = last.ok().flatten();
        let steps = &cx.default_global::<Steps>().0;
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
        let done = match op.strip_prefix(STEP) {
            Some(id) => {
                let steps = &cx.default_global::<Steps>().0;
                let Some(mut step) = steps.iter().find(|s| s.id == id).cloned() else {
                    return;
                };
                let back = !step.undone;
                let done = self.turn(&mut step, window, cx);
                if done.is_ok() {
                    step.undone = back;
                    step.at = new_change_id();
                }
                let said = (step.said.clone(), back);
                let steps = &mut cx.default_global::<Steps>().0;
                if let Some(s) = steps.iter_mut().find(|s| s.id == id) {
                    *s = step;
                }
                done.map(|()| (op.to_string(), Some(said)))
            }
            None => match self.vault.undo(Some(op)) {
                Ok(done) => {
                    self.reload_from_vault(cx);
                    Ok((done.op, said))
                }
                Err(e) => {
                    let stuck = matches!(e, Error::Conflict(_));
                    if stuck {
                        self.reload_from_vault(cx);
                    }
                    match said {
                        // The next press goes on to what was done before it.
                        Some((what, true)) if stuck => {
                            cx.default_global::<Steps>().1.push(op.to_string());
                            Err(format!(
                                "This can't be undone, since it was changed again after: {}. \
                                 Ctrl+Z goes on to what you did before it.",
                                lower_first(&what)
                            ))
                        }
                        _ => Err(undo_problem(&e)),
                    }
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

    fn turn(
        &mut self,
        step: &mut Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        match &mut step.what {
            What::Arranged { was, now } => {
                self.settings.arrange(now, was);
                std::mem::swap(was, now);
                self.sidebar_changed(cx);
                Ok(())
            }
            What::File { from, to, removed } => {
                // Its player has the file open, and Windows won't move it then.
                let playing = self
                    .player
                    .as_ref()
                    .is_some_and(|p| p.read(cx).path() == to.as_path());
                if playing {
                    self.player = None;
                }
                let done = turn_file(from, to, *removed, step.undone);
                if done.is_ok() && !*removed {
                    self.shell
                        .tabs
                        .moved(&clip_address(from), &clip_address(to));
                }
                if playing {
                    self.show_tab(window, cx);
                }
                cx.default_global::<ClipsMade>().0 += 1;
                self.read_new_clips(cx);
                self.read_history(cx);
                done
            }
        }
    }
}

impl Step {
    fn own(&self) -> OwnChange {
        OwnChange {
            op: format!("{STEP}{}", self.id),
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
