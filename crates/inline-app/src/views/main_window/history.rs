//! The History page: read in the background, and every line's button.

use std::rc::Rc;

use gpui::{AnyElement, AppContext, Context, IntoElement, Window};
use inline_core::{Declined, Error, HistoryEntry, HistoryKind, RemovedRecording};

use super::messages::clock;
use super::undo::undo_problem;
use super::{ActivePage, MainWindow};
use crate::assets;
use crate::components::history::{
    HistoryAction, HistoryActions, HistoryLine, history_declined, history_rows, history_wall,
};
use crate::components::{Button, ButtonKind, How, PageHeader, Segmented, empty_state, guide_width};
use crate::platform;
use crate::tabs::Address;

/// How many lines are read at first, and how many more with each `Show older`.
const PAGE: usize = 150;
/// What a toast's button carries when it opens a place.
const OPEN: &str = "open:";

#[derive(Default)]
pub(super) struct HistoryUi {
    /// Everything, Deleted or Declined.
    view: usize,
    most: usize,
    /// None until it was read once. Later readings replace it in place.
    read: Option<Read>,
    busy: bool,
    again: bool,
}

struct Read {
    all: Vec<HistoryEntry>,
    gone: Vec<Gone>,
    declined: Vec<Declined>,
}

#[derive(Clone)]
enum Gone {
    Thing(HistoryEntry),
    Clip(RemovedRecording),
}

fn icon(kind: HistoryKind) -> &'static str {
    match kind {
        HistoryKind::Note => assets::NOTES,
        HistoryKind::Picture => assets::SAVED,
        HistoryKind::Rule | HistoryKind::Profile => assets::PROFILES,
        HistoryKind::Board => assets::BOARDS,
        HistoryKind::Project => assets::PROJECTS,
        HistoryKind::Plugin => assets::TOOLS,
        HistoryKind::Account => assets::PERSON,
        HistoryKind::Other => assets::HISTORY,
    }
}

fn called(kind: HistoryKind) -> &'static str {
    match kind {
        HistoryKind::Note => "Note",
        HistoryKind::Picture => "Picture",
        HistoryKind::Rule => "Rule",
        HistoryKind::Board => "Board",
        HistoryKind::Profile => "Profile",
        HistoryKind::Project => "Project",
        HistoryKind::Plugin => "Plugin",
        HistoryKind::Account => "Account",
        HistoryKind::Other => "File",
    }
}

/// A log time as a heading and a time of day.
fn when(time: &str) -> (String, String) {
    crate::model::parse_rfc3339_secs(time).map_or_else(Default::default, |s| clock(s * 1000))
}

/// `2026-12-20` as the heading that day has.
fn day_of(date: &str) -> String {
    when(&format!("{date}T12:00:00Z")).0
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

impl MainWindow {
    /// Reads the page again when it's the one showing. What was there stays until then.
    pub(super) fn read_history(&mut self, cx: &mut Context<Self>) {
        if self.active_page != ActivePage::History {
            return;
        }
        if self.history.busy {
            self.history.again = true;
            return;
        }
        self.history.busy = true;
        self.history.most = self.history.most.max(PAGE);
        let (vault, most) = (self.vault.clone(), self.history.most);
        let task = cx.background_spawn(async move {
            let things = vault.history(true, most).unwrap_or_default();
            let mut gone: Vec<(String, Gone)> = things
                .into_iter()
                .map(|e| (e.time.clone(), Gone::Thing(e)))
                .collect();
            gone.extend(
                inline_core::removed_recordings(&platform::recordings_folder())
                    .into_iter()
                    .map(|r| (r.day.clone(), Gone::Clip(r))),
            );
            // A removed recording knows its day only, so it comes after that day's others.
            gone.sort_by(|a, b| b.0.cmp(&a.0));
            let mut declined = vault.declined();
            declined.reverse();
            Read {
                all: vault.history(false, most).unwrap_or_default(),
                gone: gone.into_iter().map(|(_, g)| g).collect(),
                declined,
            }
        });
        cx.spawn(async move |this, cx| {
            let read = task.await;
            let _ = this.update(cx, |this, cx| {
                this.history.read = Some(read);
                this.history.busy = false;
                if std::mem::take(&mut this.history.again) {
                    this.read_history(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_history(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let pal = self.theme_mode.palette();
        let view = self.history.view;
        let modes = Segmented::new(
            "history-modes",
            vec!["Everything".into(), "Deleted".into(), "Declined".into()],
            view,
            pal,
        )
        .keyboard()
        .on_select(cx.listener(|this, i: &usize, _, cx| {
            this.history.view = *i;
            this.scroll_handle.set_offset(gpui::Point::default());
            cx.notify();
        }));
        let mut out = vec![
            PageHeader::new(pal, "History")
                .trailing(modes)
                .into_any_element(),
        ];
        let Some(read) = &self.history.read else {
            return out;
        };
        let me = cx.entity().downgrade();
        let on: HistoryActions = Rc::new(move |a: &HistoryAction, w, cx| {
            let _ = me.update(cx, |this, cx| this.history_act(*a, w, cx));
        });
        let keyboard = self.keyboard_focus;
        let mut more = false;
        let parts = match view {
            0 => {
                more = read.all.len() >= self.history.most;
                let lines = read.all.iter().enumerate().map(everything_line).collect();
                history_rows(lines, keyboard, &on, pal, window, cx)
            }
            1 => {
                more = read.gone.len() >= self.history.most;
                let lines = read.gone.iter().enumerate().map(gone_line).collect();
                history_wall(lines, guide_width(window), keyboard, &on, pal, window, cx)
            }
            _ => {
                let lines = read
                    .declined
                    .iter()
                    .enumerate()
                    .map(|(at, d)| {
                        let (day, _) = when(&d.when);
                        let place = Address::Profile(d.profile.clone(), Default::default());
                        HistoryLine {
                            at,
                            key: format!("declined-{at}").into(),
                            day: day.into(),
                            time: "".into(),
                            icon: assets::PROFILES,
                            picture: None,
                            said: d.text.clone().into(),
                            who: format!("For {}", self.title_of(&place)).into(),
                            words: "".into(),
                            button: Some("Let agents save it again"),
                            opens: false,
                        }
                    })
                    .collect();
                history_declined(lines, &on, pal, window)
            }
        };
        if parts.is_empty() {
            out.push(
                empty_state(
                    match view {
                        0 => "Nothing has changed yet. What you and your agents do shows up here.",
                        1 => "Nothing is deleted. What you delete waits here, so you can put it back.",
                        _ => "You haven't declined anything an agent wanted to save.",
                    },
                    pal,
                )
                .into_any_element(),
            );
        }
        out.extend(parts);
        if more {
            out.push(
                Button::new("history-older", "Show older", pal)
                    .kind(ButtonKind::Quiet)
                    .keyboard()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.history.most += PAGE;
                        this.read_history(cx);
                    }))
                    .into_any_element(),
            );
        }
        out
    }

    fn history_act(&mut self, a: HistoryAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(read) = &self.history.read else {
            return;
        };
        let (view, at) = (
            self.history.view,
            match a {
                HistoryAction::Open(at) | HistoryAction::Does(at) => at,
            },
        );
        let entry = match view {
            0 => read.all.get(at).cloned(),
            1 => match read.gone.get(at).cloned() {
                Some(Gone::Thing(e)) => Some(e),
                Some(Gone::Clip(r)) => {
                    self.put_clip_back(&r.clip.path, window, cx);
                    self.read_history(cx);
                    return;
                }
                None => None,
            },
            _ => {
                if let Some(d) = read.declined.get(at).cloned() {
                    let said = match self.vault.allow_again(&d) {
                        Ok(()) => "Agents can save that again.".to_string(),
                        Err(e) => e.to_string(),
                    };
                    self.push_toast(said, None, None, cx);
                    self.read_history(cx);
                }
                return;
            }
        };
        let Some(e) = entry else {
            return;
        };
        if matches!(a, HistoryAction::Open(_)) {
            if let Some(to) = e.at.as_deref().and_then(Address::parse) {
                self.go_to(&to, How::Here, window, cx);
            }
            return;
        }
        // The note that's open saves first, so its newest words aren't lost to an undo.
        self.save_note_body(cx);
        let again = !e.undone.is_empty();
        // Done again in the order it was done: the last thing undone comes back first.
        let ops: Vec<String> = if again {
            e.undone.iter().rev().cloned().collect()
        } else {
            e.ops.clone()
        };
        let done = self.vault.undo_all(&ops);
        self.reload_from_vault(cx);
        match done {
            Ok(done) => {
                let what = if again {
                    "Done again"
                } else if e.gone {
                    "Put back"
                } else {
                    "Undone"
                };
                let said = if e.gone {
                    format!("{what}: {}", e.title)
                } else {
                    format!("{what}: {} {}", e.did.to_lowercase(), e.title)
                };
                // One step takes one change back; a line of several has its own button here.
                let one = e.ops.len() == 1;
                self.push_toast(
                    said,
                    one.then(|| if again { "Undo" } else { "Redo" }.into()),
                    one.then_some(done.op),
                    cx,
                );
            }
            Err(err) => {
                let open =
                    e.at.as_ref()
                        .filter(|_| matches!(err, Error::Conflict(_)))
                        .map(|at| format!("{OPEN}{at}"));
                self.push_toast(
                    undo_problem(&err),
                    open.is_some().then(|| "Open it".into()),
                    open,
                    cx,
                );
            }
        }
    }

    /// Whether a toast's button opens a place, and opens it.
    pub(super) fn open_picked(
        &mut self,
        op: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(at) = op.strip_prefix(OPEN) else {
            return false;
        };
        if let Some(to) = Address::parse(at) {
            self.go_to(&to, How::Here, window, cx);
        }
        true
    }
}

fn everything_line((at, e): (usize, &HistoryEntry)) -> HistoryLine {
    let (day, time) = when(&e.time);
    let undone = !e.undone.is_empty();
    let who = if e.yours {
        "You".to_string()
    } else {
        e.agent.clone()
    };
    HistoryLine {
        at,
        key: e.ops.first().cloned().unwrap_or_default().into(),
        day: day.into(),
        time: time.into(),
        icon: icon(e.kind),
        picture: e.picture.clone(),
        said: format!("{} {}", e.did, e.title).into(),
        who: if undone {
            format!("{who}, undone")
        } else {
            who
        }
        .into(),
        words: "".into(),
        button: Some(match (undone, e.gone) {
            (true, _) => "Do it again",
            (_, true) => "Put back",
            _ => "Undo",
        }),
        opens: e.at.is_some(),
    }
}

fn gone_line((at, g): (usize, &Gone)) -> HistoryLine {
    match g {
        Gone::Thing(e) => {
            let (day, time) = when(&e.time);
            let rule = e.kind == HistoryKind::Rule;
            HistoryLine {
                at,
                key: format!("gone-{}", e.ops.first().cloned().unwrap_or_default()).into(),
                day: day.into(),
                time: time.into(),
                icon: icon(e.kind),
                picture: e.picture.clone(),
                // A rule is its own words: it has no name besides them.
                said: if rule {
                    "".into()
                } else {
                    capital(&e.title).into()
                },
                who: called(e.kind).into(),
                words: if rule {
                    e.title.clone()
                } else {
                    e.words.clone()
                }
                .into(),
                button: Some("Put back"),
                opens: false,
            }
        }
        Gone::Clip(r) => HistoryLine {
            at,
            key: format!("clip-{}", r.clip.path.display()).into(),
            day: day_of(&r.day).into(),
            time: "Recording".into(),
            icon: assets::PLAY,
            picture: Some(r.clip.path.clone()),
            said: r
                .clip
                .path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
                .into(),
            who: "Recording".into(),
            words: "".into(),
            button: Some("Put back"),
            opens: false,
        },
    }
}
