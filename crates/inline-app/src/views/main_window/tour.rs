//! The first-start tour, updates and copies
//! of the vault.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, ClipboardItem, Context, IntoElement, ParentElement, Styled, Window, canvas, div,
    prelude::FluentBuilder,
};
use inline_core::copies;
use inline_core::online::Download;
use inline_core::setup::{self, ClaudePaths, Tool};
use inline_core::updates::{self, Check, Release, Setup};

use super::{INSTALL_INL_FIRST, MainWindow, find_stable_inl_exe};
use crate::components::settings_page::{UPDATES_FROM, UpdateLine};
use crate::components::tour::{self, Area, ToolChoice, ToolChoices, TourCard};
use crate::components::{Button, ButtonKind, Segmented};
use crate::notices::{Notice, Teller};
use crate::settings::UpdateFrom;
use crate::tabs::Address;
use crate::theme::{self, ThemeMode};

/// This build's version.
pub(super) const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The day this version was put on this PC. Setup writes the program anew each time; a
/// portable copy carries the day it was zipped, so it says nothing.
pub(super) fn installed_on() -> Option<String> {
    if inline_core::portable_root().is_some() {
        return None;
    }
    let at = std::env::current_exe()
        .ok()?
        .metadata()
        .ok()?
        .modified()
        .ok()?;
    let secs = at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let on = crate::platform::local_time(secs)?;
    Some(crate::notes_model::day(on, crate::notes_model::local_now()))
}

/// Steps with a number: 1 to 6. 0 is the welcome and 7 the end.
const STEPS: usize = 6;
const END: usize = STEPS + 1;
const DAY_SECS: u64 = 24 * 60 * 60;

/// One row of the connect step: a tool Inline connects, or any other MCP tool (`None`).
#[derive(Clone)]
pub(super) struct Pick {
    tool: Option<Tool>,
    found: bool,
    on: bool,
}

#[derive(Default)]
pub(super) struct TourUi {
    /// The step showing, or `None` when the tour isn't.
    step: Option<usize>,
    picks: Vec<Pick>,
    /// The change connecting would make, shown when asked.
    change: Option<String>,
    connecting: bool,
    /// Said under the list: what went wrong.
    problem: Option<String>,
    /// Whether pictures you copy are kept, once the step that says so is past.
    keep_copied: bool,
    /// The tools connected during this tour, for the end.
    connected: Vec<&'static str>,
    /// Where the lit part was last drawn, in design px.
    lit: Rc<Cell<Option<Area>>>,
}

#[derive(Default)]
pub(super) struct UpdateUi {
    pub(super) line: Option<UpdateLine>,
    release: Option<Release>,
    /// The version already said in a toast, so it's said once.
    told: Option<String>,
    /// The setup being fetched, to say how far it is and to stop it.
    download: Option<Arc<Download>>,
    /// This version runs for the first time, and that wasn't said yet.
    new_version: bool,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn day_is_over(last: u64, now: u64) -> bool {
    // A clock that was set back doesn't put it off.
    now < last || now - last >= DAY_SECS
}

/// The weekly copy waits until the start is well over.
const COPY_AFTER_START: Duration = Duration::from_secs(60);
const WEEK_SECS: u64 = 7 * 24 * 60 * 60;
/// How many weekly copies are kept: about a month.
const KEEP_WEEKLY: usize = 4;
/// The weekly copies' own folder in the one you picked. Only what's in here is ever cleared,
/// so copies you put beside it stay.
const WEEKLY_DIR: &str = "Inline weekly copies";

/// The weekly copy, while Inline runs.
#[derive(Default)]
pub(super) struct Copies {
    making: bool,
    pub(super) problem: Option<String>,
}

/// Whether it's time for the next one. A clock that was set back counts as time.
fn week_is_over(last: u64, now: u64) -> bool {
    now < last || now - last >= WEEK_SECS
}

/// Whether it's time to say that no copy could be made: there was none for two weeks, and
/// nothing was said about it for two weeks.
fn copies_are_missed(last: u64, told: u64, now: u64) -> bool {
    now.saturating_sub(last.max(told)) >= 2 * WEEK_SECS
}

fn weekly_copy(vault: &std::path::Path, folder: &std::path::Path, now: u64) -> Result<(), String> {
    // Not made when it isn't there: the drive is out, or the folder was moved.
    if !folder.is_dir() {
        return Err(format!("{} isn't there now.", folder.display()));
    }
    copies::make_copy(vault, &folder.join(WEEKLY_DIR), now, KEEP_WEEKLY)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

impl MainWindow {
    // --- the tour ----------------------------------------------------------------------

    pub(super) fn tour_running(&self) -> bool {
        self.tour.step.is_some()
    }

    pub(super) fn start_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_settings(cx);
        self.close_floats();
        let home = inline_core::home();
        let mut picks: Vec<Pick> = Tool::ALL
            .iter()
            .map(|t| {
                let found = t.found(&home);
                Pick {
                    tool: Some(*t),
                    found,
                    on: found,
                }
            })
            .collect();
        picks.push(Pick {
            tool: None,
            found: false,
            on: false,
        });
        self.tour = TourUi {
            step: Some(0),
            picks,
            keep_copied: !self.settings.tour_seen || self.settings.keep_copied,
            ..TourUi::default()
        };
        tour::set_running(true);
        self.go_to(&Address::Home, crate::components::How::Here, window, cx);
        cx.notify();
    }

    pub(super) fn end_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let finished = self.tour.step == Some(END);
        self.tour.step = None;
        tour::set_running(false);
        if !self.settings.tour_seen {
            self.settings.tour_seen = true;
            self.persist_settings();
        }
        if finished {
            self.go_to(&Address::Home, crate::components::How::Here, window, cx);
        }
        self.tell_about_updates(cx);
        cx.notify();
    }

    pub(super) fn tour_go(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        if step == 6 && self.tour.step == Some(5) {
            self.keep_copied(self.tour.keep_copied);
            self.persist_settings();
        }
        if step == END {
            // The step before it said that Inline asks GitHub, with the switch beside it.
            self.updates_told();
        }
        self.tour.step = Some(step);
        self.tour.change = None;
        self.tour.problem = None;
        self.tour.lit.set(None);
        let to = match step {
            1 | 2 => Some(Address::Profile(
                "main".into(),
                crate::tabs::ProfileView::Guide,
            )),
            0 | 3 | 6 | END => Some(Address::Home),
            4 => Some(Address::Messages),
            5 => Some(Address::Tools),
            _ => None,
        };
        if let Some(to) = to {
            self.go_to(&to, crate::components::How::Here, window, cx);
        }
        cx.notify();
    }

    /// Pictures you copy are kept from now on, or not.
    pub(super) fn keep_copied(&mut self, on: bool) {
        self.settings.keep_copied = on;
        crate::first_party::clipboard_view::set_keeping(self.settings.keeps_copied());
    }

    /// Enter goes to the next step.
    pub(super) fn tour_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.tour.step {
            // Connecting writes in other tools' settings: that's for a click on its own button.
            Some(2) => {}
            Some(END) => self.end_tour(window, cx),
            Some(step) => self.tour_go(step + 1, window, cx),
            None => {}
        }
    }

    fn toggle_pick(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(p) = self.tour.picks.get_mut(i) {
            p.on = !p.on;
        }
        self.tour.change = None;
        self.tour.problem = None;
        cx.notify();
    }

    /// The plans for the ticked tools, or why there aren't any.
    fn tour_plans(&self) -> Result<Vec<(&'static str, setup::Plan)>, String> {
        let ticked: Vec<Tool> = self
            .tour
            .picks
            .iter()
            .filter(|p| p.on)
            .filter_map(|p| p.tool)
            .collect();
        if ticked.is_empty() {
            return Ok(Vec::new());
        }
        let exe = find_stable_inl_exe().ok_or_else(|| INSTALL_INL_FIRST.to_string())?;
        let home = inline_core::home();
        ticked
            .into_iter()
            .map(|t| {
                let plan = match t {
                    Tool::ClaudeCode => {
                        setup::claude_code(&ClaudePaths::default_paths(), &exe, true)
                    }
                    Tool::Codex => setup::codex(&home.join(".codex"), &exe),
                    Tool::Cursor => setup::cursor(&home.join(".cursor"), &exe),
                };
                plan.map(|p| (t.name(), p))
                    .map_err(|e| format!("{}: {e}", t.name()))
            })
            .collect()
    }

    fn tour_show_change(&mut self, cx: &mut Context<Self>) {
        if self.tour.change.is_some() {
            self.tour.change = None;
        } else {
            match self.tour_plans() {
                Ok(plans) if plans.is_empty() => {
                    self.tour.change = Some("Nothing is changed for the other tool: Inline copies what to paste into it.".into());
                }
                Ok(plans) => {
                    let text = plans
                        .iter()
                        .map(|(name, p)| format!("{name}\n{}", p.describe()))
                        .collect::<Vec<_>>()
                        .join("\n");
                    self.tour.change = Some(text);
                }
                Err(e) => self.tour.problem = Some(e),
            }
        }
        cx.notify();
    }

    fn tour_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let other = self.tour.picks.iter().any(|p| p.on && p.tool.is_none());
        if other && self.clipboard_allowed {
            let snippet = setup::mcp_snippet(&super::inl_exe_for_snippets());
            cx.write_to_clipboard(ClipboardItem::new_string(snippet));
            self.push_toast(
                "Copied what connects another tool. Paste it into its MCP settings.".into(),
                None,
                None,
                cx,
            );
        }
        let plans = match self.tour_plans() {
            Ok(p) => p,
            Err(e) => {
                self.tour.problem = Some(e);
                cx.notify();
                return;
            }
        };
        if plans.is_empty() {
            self.tour_go(3, window, cx);
            return;
        }
        self.tour.connecting = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move {
                    let mut ok = Vec::new();
                    let mut bad = Vec::new();
                    for (name, plan) in plans {
                        match plan.apply() {
                            Ok(_) => ok.push(name),
                            Err(e) => bad.push(format!("{name}: {e}")),
                        }
                    }
                    (ok, bad)
                })
                .await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.tour.connecting = false;
                let (ok, bad) = done;
                for name in ok {
                    if !view.tour.connected.contains(&name) {
                        view.tour.connected.push(name);
                    }
                }
                view.claude_connected = super::check_claude_connected();
                if bad.is_empty() {
                    view.tour_go(3, window, cx);
                } else {
                    view.tour.problem = Some(bad.join("\n"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn pick_update_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.file_picker_allowed {
            return;
        }
        let choice = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose the folder updates come from".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = choice.await;
            let _ = this.update_in(cx, |view, _, cx| {
                if let Ok(Ok(Some(mut folders))) = result
                    && let Some(folder) = folders.pop()
                {
                    view.settings.update_folder = Some(folder.to_string_lossy().into_owned());
                    view.look_there(UpdateFrom::Folder, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The tour over the window, if it's showing.
    pub(super) fn render_tour(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let step = self.tour.step?;
        let night = self.theme_mode == ThemeMode::Night;
        let key = match step {
            1 => Some("profiles"),
            3 => Some("capture"),
            4 => Some("page"),
            5 => Some("library"),
            _ => None,
        };
        // Where the lit part is: measured while this frame is laid out, used from the next.
        let lit = key.and_then(|_| self.tour.lit.get());
        let measure = key.map(|key| {
            let cell = self.tour.lit.clone();
            let me = cx.entity().entity_id();
            canvas(
                move |_, window, cx| {
                    let unit = f32::from(window.rem_size()) / theme::BASE_REM_PX;
                    let found = tour::take(key).map(|b| {
                        (
                            f32::from(b.origin.x) / unit,
                            f32::from(b.origin.y) / unit,
                            f32::from(b.size.width) / unit,
                            f32::from(b.size.height) / unit,
                        )
                    });
                    // A whole page is lit to its own edge: past it a strip of the window
                    // would stand around it like a line.
                    let pad = theme::TOUR_LIT_PAD_PX;
                    let found = found.map(|(x, y, w, h)| match key {
                        "page" => (x + pad, y + pad, w - 2.0 * pad, h - 2.0 * pad),
                        _ => (x, y, w, h),
                    });
                    if found != cell.get() {
                        cell.set(found);
                        cx.notify(me);
                        window.request_animation_frame();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_0()
        });

        let card = self.tour_card(step, window, cx);
        let wide = matches!(step, 0 | 2 | 6 | END);
        let card_w = TourCard::width_px(wide);
        let ww = theme::window_width(window);
        let wh = f32::from(window.viewport_size().height)
            / (f32::from(window.rem_size()) / theme::BASE_REM_PX);
        let gap = theme::TOUR_GAP_PX;
        let placed = match (step, lit) {
            // Knock's page is lit nearly whole: the card sits in its lower right corner.
            (4, Some(_)) => div()
                .absolute()
                .right(theme::r(gap * 2.0))
                .bottom(theme::r(gap * 2.0))
                .child(card),
            (_, Some((x, y, w, h))) => {
                let pad = theme::TOUR_LIT_PAD_PX;
                let beside = x + w + pad + gap + card_w <= ww - gap;
                let (left, top) = if beside {
                    (x + w + pad + gap, y.min((wh - 380.0).max(gap)))
                } else {
                    (x.min(ww - card_w - gap).max(gap), y + h + pad + gap)
                };
                div()
                    .absolute()
                    .left(theme::r(left))
                    .top(theme::r(top))
                    .child(card)
            }
            // Not measured yet (one frame), or a step over the whole window.
            _ => div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(card),
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .child(tour::shade(night, lit))
                .children(measure)
                .when(key.is_none() || lit.is_some(), |el| el.child(placed))
                .into_any_element(),
        )
    }

    fn tour_card(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) -> TourCard {
        let pal = self.theme_mode.palette();
        let skip = Button::new("tour-skip", "Skip the tour", pal)
            .kind(ButtonKind::Quiet)
            .flush(true)
            .on_click(cx.listener(|this, _, window, cx| this.end_tour(window, cx)));
        let back =
            Button::new("tour-back", "Back", pal).on_click(cx.listener(
                move |this, _, window, cx| this.tour_go(step.saturating_sub(1), window, cx),
            ));
        let next = |label: &'static str| {
            Button::new("tour-next", label, pal)
                .kind(ButtonKind::Main)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.tour_go(step + 1, window, cx)),
                )
        };
        let numbered = |card: TourCard| card.step(step, STEPS);
        match step {
            0 => TourCard::new(pal, "Welcome to Inline")
                .wide()
                .big_title()
                .line("One set of guidance that every AI tool you use follows, and a place beside it for your notes, pictures, boards and the agents working for you.")
                .line("Six short steps show you around. You can leave any time and see it again from Settings.")
                .left(skip)
                .right(next("Show me around")),
            1 => numbered(TourCard::new(pal, "Profiles hold your guidance"))
                .line("Main is what every AI tool reads first, every session. The others, like UI, load when the work is about them.")
                .line("When you tell an agent you like or dislike something, it saves that as a rule, in your words. It counts once you accept it.")
                .note("A few general rules are here already, and every tool you connect follows them. Change or remove any of them.")
                .left(skip)
                .right(back)
                .right(next("Next")),
            2 => {
                let rows = self
                    .tour
                    .picks
                    .iter()
                    .map(|p| ToolChoice {
                        name: p
                            .tool
                            .map_or("Another tool that takes MCP", Tool::name)
                            .into(),
                        note: match (p.tool, p.found) {
                            (None, _) => "copies what to paste",
                            (Some(t), _) if self.tour.connected.contains(&t.name()) => "connected",
                            (_, true) => "found on this PC",
                            (_, false) => "not found",
                        }
                        .into(),
                        on: p.on,
                    })
                    .collect();
                let list = ToolChoices::new(pal, rows)
                    .on_toggle(cx.listener(|this, i: &usize, _, cx| this.toggle_pick(*i, cx)));
                let any = self.tour.picks.iter().any(|p| p.on);
                let see = Button::new(
                    "tour-see-change",
                    if self.tour.change.is_some() {
                        "Hide the change"
                    } else {
                        "See the change"
                    },
                    pal,
                )
                .kind(ButtonKind::Quiet)
                .flush(true)
                .on_click(cx.listener(|this, _, _, cx| this.tour_show_change(cx)));
                let connect = Button::new(
                    "tour-connect",
                    if self.tour.connecting {
                        "Connecting…"
                    } else {
                        "Connect"
                    },
                    pal,
                )
                .kind(ButtonKind::Main)
                .on_click(cx.listener(|this, _, window, cx| {
                    if !this.tour.connecting {
                        this.tour_connect(window, cx)
                    }
                }));
                let not_now = Button::new("tour-not-now", "Not now", pal)
                    .on_click(cx.listener(|this, _, window, cx| this.tour_go(3, window, cx)));
                let mut card = numbered(TourCard::new(pal, "Connect your AI tool"))
                    .wide()
                    .line("So it reads your profiles at the start of each task. Pick the ones you use.")
                    .body(list);
                if let Some(text) = self.tour.change.clone() {
                    card = card.body(tour::change_text(pal, text, window));
                }
                if let Some(p) = self.tour.problem.clone() {
                    card = card.body(tour::problem(pal, p));
                }
                card = card
                    .note("Inline keeps a copy of each file it changes. You can do this later in Settings › Agents.")
                    .left(skip)
                    .right(see)
                    .right(back)
                    .right(not_now);
                if any { card.right(connect) } else { card }
            }
            3 =>                 numbered(TourCard::new(pal, "Catch things from anywhere"))
                .line("Write a note, paste a link or a picture here. From any other app, this brings Inline up:")
                .body(tour::keys(
                    pal,
                    &self.settings.hotkey.split('+').collect::<Vec<_>>(),
                    window,
                ))
                // A key another app has does nothing here, so it isn't taught as if it did.
                .body_opt(self.show_key_trouble().map(|e| tour::problem(pal, e)))
                .note("Snip part of the screen and mark it up from the same place. Both keys can be changed in Settings › Hotkeys.")
                .left(skip)
                .right(back)
                .right(next("Next")),
            4 => numbered(TourCard::new(pal, "Knock"))
                .line("Every agent that starts on this PC stands here as an animal, with what it's working on. When one asks you something, answer right here and it gets it straight away.")
                .note("The inbox at the top right counts what's waiting for you.")
                .left(skip)
                .right(back)
                .right(next("Next")),
            5 => {
                let keep = Segmented::new(
                    "tour-keep-copied",
                    vec!["Off".into(), "On".into()],
                    usize::from(self.tour.keep_copied),
                    pal,
                )
                .on_select(cx.listener(|this, i: &usize, _, cx| {
                    this.tour.keep_copied = *i == 1;
                    cx.notify();
                }))
                .into_any_element();
                numbered(TourCard::new(pal, "Your library"))
                .line("Notes to write in, Saved for links and pictures, Boards to lay things out, and Plugins for small jobs.")
                .body(tour::row(
                    pal,
                    false,
                    "Pictures you copy",
                    "Kept for 30 days on the Clipboard page. Copies a program marks as private are left out.",
                    vec![keep],
                    window,
                ))
                .left(skip)
                .right(back)
                .right(next("Next"))
            }
            6 => {
                let root = self.vault.root().to_path_buf();
                let copies_dir = copies::default_copies_dir(&root);
                let from = self.settings.updates_from();
                let at = UPDATES_FROM.iter().position(|(_, f)| *f == from);
                let choice = Segmented::new(
                    "tour-updates-from",
                    UPDATES_FROM.iter().map(|(l, _)| (*l).into()).collect(),
                    at.unwrap_or(0),
                    pal,
                )
                .on_select(cx.listener(|this, i: &usize, window, cx| {
                    if let Some((_, from)) = UPDATES_FROM.get(*i) {
                        this.set_updates_from(*from, window, cx);
                    }
                }));
                let folder = self.settings.update_folder.clone();
                let updates_body = match folder.filter(|_| from == UpdateFrom::Folder) {
                    None => choice.into_any_element(),
                    Some(folder) => tour::under(
                        choice.into_any_element(),
                        vec![
                            tour::path(pal, folder),
                            Button::new("tour-change-updates", "Change…", pal)
                                .kind(ButtonKind::Quiet)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.pick_update_folder(window, cx)
                                }))
                                .into_any_element(),
                        ],
                    ),
                };
                numbered(TourCard::new(pal, "Your files stay yours"))
                    .wide()
                    .body(tour::row(
                        pal,
                        true,
                        "Your vault",
                        "Plain files you can open, back up or sync like any other folder.",
                        vec![tour::path(pal, root.display().to_string())],
                        window,
                    ))
                    .body(tour::row(
                        pal,
                        false,
                        "Copies of the vault",
                        "Made before every update. The newest three are kept.",
                        vec![tour::path(pal, copies_dir.display().to_string())],
                        window,
                    ))
                    .body(tour::row(
                        pal,
                        false,
                        "Updates",
                        from.says(),
                        vec![updates_body],
                        window,
                    ))
                    .left(skip)
                    .right(back)
                    .right(next("Finish"))
            }
            _ => {
                let mut items: Vec<(bool, String)> = self
                    .tour
                    .connected
                    .iter()
                    .map(|n| (true, format!("{n} reads your profiles")))
                    .collect();
                if items.is_empty() {
                    items.push((false, "No AI tool connected yet: Settings › Agents".into()));
                }
                items.push(match self.show_key_trouble() {
                    None => (true, format!("{} brings Inline up", self.settings.hotkey)),
                    Some(e) => (false, e),
                });
                items.push(match (self.settings.updates_from(), &self.settings.update_folder) {
                    (UpdateFrom::Github, _) => {
                        (true, "Looks on GitHub for a newer version once a day".into())
                    }
                    (UpdateFrom::Folder, Some(f)) => (true, format!("Updates come from {f}")),
                    _ => (false, "Updates are off: Settings › About".into()),
                });
                TourCard::new(pal, "You're set")
                    .wide()
                    .big_title()
                    .body(tour::done_list(pal, items))
                    .note("See this tour again from Settings › General.")
                    .right(
                        Button::new("tour-done", "Start using Inline", pal)
                            .kind(ButtonKind::Main)
                            .on_click(cx.listener(|this, _, window, cx| this.end_tour(window, cx))),
                    )
            }
        }
    }

    // --- updates -----------------------------------------------------------------------

    /// Another place to look for newer versions, or none. A folder is asked for when there isn't
    /// one yet, and nothing changes until it's picked.
    pub(super) fn set_updates_from(
        &mut self,
        from: UpdateFrom,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if from == UpdateFrom::Folder && self.settings.update_folder.is_none() {
            self.pick_update_folder(window, cx);
        } else {
            self.look_there(from, cx);
        }
    }

    fn look_there(&mut self, from: UpdateFrom, cx: &mut Context<Self>) {
        if let Some(download) = self.updates.download.take() {
            download.stop();
        }
        self.updates.line = None;
        self.updates.release = None;
        self.settings.update_from = Some(from);
        self.settings.update_told |= from == UpdateFrom::Github;
        self.persist_settings();
        self.check_updates(false, cx);
        cx.notify();
    }

    /// Inline goes online for nothing else, so it says so once before the first time, with the way
    /// to turn it off beside it. That first time is a day later.
    pub(super) fn tell_about_updates(&mut self, cx: &mut Context<Self>) {
        if self.settings.updates_from() == UpdateFrom::Github
            && !self.settings.update_told
            && self.settings.tour_seen
            && self.tour.step.is_none()
        {
            self.updates_told();
            self.push_toast(
                "Once a day Inline asks GitHub if there's a newer version.".into(),
                Some("Settings".into()),
                Some(super::SHOW_ABOUT.into()),
                cx,
            );
        }
    }

    fn updates_told(&mut self) {
        if !self.settings.update_told {
            self.settings.update_told = true;
            self.settings.update_checked = now_secs();
            self.persist_settings();
        }
    }

    /// Looks for a newer version off the window's thread. `quiet` checks only say something when
    /// there is one, and only once per version.
    pub(super) fn check_updates(&mut self, quiet: bool, cx: &mut Context<Self>) {
        if matches!(
            self.updates.line,
            Some(UpdateLine::Updating | UpdateLine::Downloading(_))
        ) {
            return;
        }
        let from = self.settings.updates_from();
        let folder = match (from, &self.settings.update_folder) {
            (UpdateFrom::Github, _) => None,
            (UpdateFrom::Folder, Some(folder)) => Some(PathBuf::from(folder)),
            _ => {
                self.updates.line = None;
                return;
            }
        };
        self.updates.line = Some(UpdateLine::Looking);
        let before = std::mem::replace(&mut self.settings.update_checked, now_secs());
        self.persist_settings();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let asked = folder.clone();
            let found = cx
                .background_executor()
                .spawn(async move {
                    match folder {
                        Some(folder) => updates::check_folder(&folder, VERSION),
                        None => updates::check_github(VERSION),
                    }
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                // Another place was picked meanwhile, and that one is looked at now.
                let folder = view.settings.update_folder.as_ref().map(PathBuf::from);
                if view.settings.updates_from() != from || asked.is_some() && asked != folder {
                    return;
                }
                match found {
                    Ok(Check::UpToDate { .. }) => {
                        view.updates.release = None;
                        view.updates.line = Some(UpdateLine::UpToDate);
                    }
                    Ok(Check::Newer(r)) => {
                        let v = r.version.clone();
                        view.updates.line = Some(UpdateLine::Ready(v.clone()));
                        view.updates.release = Some(r);
                        if quiet && view.updates.told.as_deref() != Some(v.as_str()) {
                            view.updates.told = Some(v.clone());
                            view.push_toast(
                                format!("Inline {v} is ready to install."),
                                Some("Show".into()),
                                Some(super::SHOW_ABOUT.into()),
                                cx,
                            );
                        }
                    }
                    // Offline is nothing to report when you didn't ask; it's tried again in an hour.
                    Err(inline_core::Error::Io(_)) if quiet && from == UpdateFrom::Github => {
                        view.updates.line = view
                            .updates
                            .release
                            .as_ref()
                            .map(|r| UpdateLine::Ready(r.version.clone()));
                        view.settings.update_checked = before;
                        view.persist_settings();
                    }
                    Err(e) => {
                        view.updates.release = None;
                        view.updates.line = Some(UpdateLine::Problem(e.to_string()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// At start, then every hour: looks when a day has gone by since the last look. A folder is
    /// looked at on each start too.
    pub(super) fn watch_for_updates(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let mut start = true;
            loop {
                let Ok(()) = this.update(cx, |view, cx| {
                    let now = now_secs();
                    let due = match view.settings.updates_from() {
                        UpdateFrom::Off => false,
                        UpdateFrom::Github => {
                            view.settings.update_told
                                && day_is_over(view.settings.update_checked, now)
                        }
                        // A portable copy can't take a setup, so it isn't told about one on its
                        // own; a look from Settings still says what's there.
                        UpdateFrom::Folder => {
                            inline_core::portable_root().is_none()
                                && (start || day_is_over(view.settings.update_checked, now))
                        }
                    };
                    if due {
                        view.check_updates(true, cx);
                    }
                }) else {
                    break;
                };
                start = false;
                cx.background_executor()
                    .timer(Duration::from_secs(60 * 60))
                    .await;
            }
        })
        .detach();
    }

    /// The checked setup and a copy of the vault, then Inline hands over and quits.
    pub(super) fn update_now(&mut self, cx: &mut Context<Self>) {
        let Some(release) = self.updates.release.clone() else {
            return;
        };
        if inline_core::portable_root().is_some() {
            self.updates.line = Some(UpdateLine::Problem(
                "This is a portable copy: unzip the new portable zip over this folder instead."
                    .into(),
            ));
            cx.notify();
            return;
        }
        let download = Arc::new(Download::default());
        self.updates.download = Some(download.clone());
        self.updates.line = Some(match release.setup {
            Setup::Online(_) => UpdateLine::Downloading(None),
            Setup::File(_) => UpdateLine::Updating,
        });
        cx.notify();
        let vault = self.vault.root().to_path_buf();
        let copies_dir = copies::default_copies_dir(&vault);
        let cache = inline_core::cache_dir().join("updates");
        let shown = download.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let going = this.update(cx, |view, cx| {
                    let going = !shown.stopped()
                        && matches!(view.updates.line, Some(UpdateLine::Downloading(_)));
                    if going {
                        view.updates.line = Some(match shown.percent() {
                            Some(100) => UpdateLine::Updating,
                            so_far => UpdateLine::Downloading(so_far),
                        });
                        cx.notify();
                    }
                    going
                });
                if !matches!(going, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let fetched = download.clone();
            let ready = cx
                .background_executor()
                .spawn(async move {
                    updates::tidy_cache(&cache);
                    updates::prepare(&release, &cache, &vault, &copies_dir, now_secs(), &fetched)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                // Turned off, or another place picked, while it was busy.
                if download.stopped() {
                    return;
                }
                view.updates.download = None;
                match ready {
                    Ok((setup, _copy)) => {
                        let started = std::process::Command::new(&setup)
                            .args(updates::update_args(std::process::id()))
                            .spawn();
                        match started {
                            // Checked again when the window is asked: it says so if something
                            // you're writing can't be kept, and the setup waits meanwhile.
                            Ok(_) => {
                                view.updates.line = Some(UpdateLine::Updating);
                                let _ = view
                                    .event_tx
                                    .try_send(crate::hotkey_tray::AppEvent::TrayQuit);
                            }
                            Err(e) => {
                                view.updates.line = Some(UpdateLine::Problem(format!(
                                    "The setup didn't start: {e}."
                                )));
                            }
                        }
                    }
                    Err(e) => view.updates.line = Some(UpdateLine::Problem(e.to_string())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // --- what's new --------------------------------------------------------------------

    /// One line the first time a newer version opens.
    pub(super) fn say_what_s_new(&mut self) {
        let was = std::mem::replace(&mut self.settings.version_seen, VERSION.to_string());
        if was == VERSION {
            return;
        }
        self.persist_settings();
        // Only for the vault these settings are about, not one named for a single start.
        let usual = self
            .settings
            .vault
            .as_ref()
            .map_or_else(inline_core::Vault::default_root, PathBuf::from);
        if self.settings.tour_seen
            && inline_core::install::is_newer("0.27.0", &was)
            && inline_core::setup::same_folder(&usual, self.vault.root())
            && self.vault.plugins_kept_before().is_ok()
        {
            self.tools.plugins = self.vault.plugins();
        }
        // Someone new gets the tour instead. Before 0.19 nothing was kept to compare with.
        self.updates.new_version =
            self.settings.tour_seen && crate::whats_new::in_version(VERSION).is_some();
    }

    /// Said when the window comes to the front: Inline may have started in the tray.
    pub(super) fn say_new_version(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.updates.new_version) {
            self.push_toast(
                format!("Inline is now {VERSION}."),
                Some("What's new".into()),
                Some(super::SHOW_ABOUT.into()),
                cx,
            );
        }
        self.tell_about_updates(cx);
    }

    // --- copies of the vault -----------------------------------------------------------

    /// Soon after the start, then every hour: a copy when a week has gone by. A drive that's
    /// away is tried again the next hour.
    pub(super) fn watch_for_copies(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPY_AFTER_START).await;
            loop {
                if this.update(cx, |view, cx| view.copy_when_due(cx)).is_err() {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_secs(60 * 60))
                    .await;
            }
        })
        .detach();
    }

    pub(super) fn copy_when_due(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.settings.weekly_folder.clone().map(PathBuf::from) else {
            return;
        };
        let now = now_secs();
        if !self.settings.weekly_copy
            || self.copies.making
            || !week_is_over(self.settings.weekly_copied, now)
        {
            return;
        }
        self.copies.making = true;
        let vault = self.vault.root().to_path_buf();
        cx.spawn(async move |this, cx| {
            let made = cx
                .background_executor()
                .spawn(async move { weekly_copy(&vault, &folder, now) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.copies.making = false;
                match made {
                    Ok(()) => {
                        view.copies.problem = None;
                        view.settings.weekly_copied = now;
                        view.persist_settings();
                    }
                    Err(why) => {
                        let (last, told) = (view.settings.weekly_copied, view.settings.weekly_told);
                        if copies_are_missed(last, told, now) {
                            view.settings.weekly_told = now;
                            view.persist_settings();
                            view.say_no_copies(&why, cx);
                        }
                        view.copies.problem = Some(why);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Nobody looks in Settings every week, so Windows says it when copies keep failing.
    fn say_no_copies(&self, why: &str, cx: &mut Context<Self>) {
        if self.settings.notices
            && let Some(t) = cx.try_global::<Teller>()
        {
            t.show(Notice::going(
                "settings",
                "No copy of your folder for two weeks".into(),
                format!("{why} It's tried again every hour. Settings has the folder it goes to."),
            ));
        }
    }

    pub(super) fn pick_copy_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.file_picker_allowed {
            return;
        }
        let choice = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose the folder for the weekly copy".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = choice.await;
            let _ = this.update_in(cx, |view, _, cx| {
                if let Ok(Ok(Some(mut folders))) = result
                    && let Some(folder) = folders.pop()
                {
                    view.settings.weekly_folder = Some(folder.to_string_lossy().into_owned());
                    view.settings.weekly_copy = true;
                    // A new folder has none yet, so its first one is made now.
                    view.settings.weekly_copied = 0;
                    view.settings.weekly_told = now_secs();
                    view.copies.problem = None;
                    view.persist_settings();
                    view.copy_when_due(cx);
                } else if view.settings.weekly_folder.is_none() {
                    // No folder, no copy: it goes back to Off.
                    view.settings.weekly_copy = false;
                    view.persist_settings();
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// How the weekly copy is doing, for Settings.
    pub(super) fn weekly_said(&self) -> Option<String> {
        if !self.settings.weekly_copy || self.settings.weekly_folder.is_none() {
            return None;
        }
        if self.copies.making {
            return Some("Making a copy now.".into());
        }
        if let Some(why) = &self.copies.problem {
            return Some(format!("{why} It's tried again every hour."));
        }
        let at = crate::platform::local_time(self.settings.weekly_copied)?;
        (self.settings.weekly_copied > 0).then(|| {
            format!(
                "The last one is from {}.",
                crate::notes_model::day_and_time(at, crate::notes_model::local_now())
            )
        })
    }

    pub(super) fn make_copy_now(&mut self, cx: &mut Context<Self>) {
        let vault = self.vault.root().to_path_buf();
        let into = copies::default_copies_dir(&vault);
        cx.spawn(async move |this, cx| {
            let made =
                cx.background_executor()
                    .spawn(async move {
                        copies::make_copy(&vault, &into, now_secs(), copies::KEEP_COPIES)
                    })
                    .await;
            let _ = this.update(cx, |view, cx| {
                let said = match made {
                    Ok(c) => format!("Copied the vault to {}.", c.path.display()),
                    Err(e) => e.to_string(),
                };
                view.push_toast(said, None, None, cx);
            });
        })
        .detach();
    }

    pub(super) fn newest_copy(&self) -> Option<String> {
        let dir = copies::default_copies_dir(self.vault.root());
        copies::list_copies(&dir)
            .into_iter()
            .next()
            .map(|c| format!("{} UTC", c.made))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_goes_by_between_looks() {
        assert!(day_is_over(0, 1_766_327_405));
        assert!(!day_is_over(1_000_000, 1_000_000 + DAY_SECS - 1));
        assert!(day_is_over(1_000_000, 1_000_000 + DAY_SECS));
        assert!(day_is_over(2_000_000, 1_000_000), "the clock went back");
    }

    #[test]
    fn a_week_goes_by_between_copies() {
        assert!(week_is_over(0, 1_766_327_405));
        assert!(!week_is_over(1_000_000, 1_000_000 + WEEK_SECS - 1));
        assert!(week_is_over(1_000_000, 1_000_000 + WEEK_SECS));
        assert!(week_is_over(2_000_000, 1_000_000), "the clock went back");
        // Two weeks without one are said once, and again after two more.
        assert!(!copies_are_missed(0, WEEK_SECS, 2 * WEEK_SECS));
        assert!(copies_are_missed(WEEK_SECS, 0, 3 * WEEK_SECS));
        assert!(!copies_are_missed(WEEK_SECS, 3 * WEEK_SECS, 4 * WEEK_SECS));
    }

    #[test]
    fn a_folder_that_s_away_gets_nothing_and_copies_beside_the_weekly_ones_stay() {
        let tmp = tempfile::tempdir().unwrap();
        let (vault, folder) = (tmp.path().join("vault"), tmp.path().join("drive"));
        std::fs::create_dir(&vault).unwrap();
        std::fs::write(vault.join("a.md"), "a").unwrap();
        assert!(
            weekly_copy(&vault, &folder, 1)
                .unwrap_err()
                .contains("isn't there")
        );
        assert!(!folder.exists());
        std::fs::create_dir(&folder).unwrap();
        for s in 1..=6 {
            copies::make_copy(&vault, &folder, s, 10).unwrap();
        }
        for week in 1..=6 {
            weekly_copy(&vault, &folder, week * WEEK_SECS).unwrap();
        }
        assert_eq!(copies::list_copies(&folder).len(), 6);
        assert_eq!(
            copies::list_copies(&folder.join(WEEKLY_DIR)).len(),
            KEEP_WEEKLY
        );
    }
}
