//! PC Inspector's page: what starts with this PC, each with a switch, and what uses its
//! memory now. The first is made like the Skills page.

use std::rc::Rc;

use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, MouseButton, ParentElement, RenderOnce,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, UniformListScrollHandle,
    Window, div, prelude::FluentBuilder, svg, uniform_list,
};
use inline_core::{Running, StartItem, StartKind};

use crate::assets;
use crate::components::notes::Anchor;
use crate::components::shelves::{self, room_for};
use crate::components::{Button, ButtonKind, Toggle, anchored, tooltip_view};
use crate::theme::{self, Palette, TextStyled};

/// How many apps What's running names.
const NAMED: usize = 12;
/// Its column, and one line of it.
const COLUMN_PX: f32 = 760.0;
const USED_PX: f32 = 52.0;

/// What the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartShelf {
    /// Began to start since you last looked, or is on again.
    New,
    On,
    /// On, and Windows' own list doesn't show it.
    Hidden,
    Off,
    Microsoft,
}

impl StartShelf {
    pub fn title(self) -> &'static str {
        match self {
            StartShelf::New => "New",
            StartShelf::On => "Starts with the PC",
            StartShelf::Hidden => "Not in Windows' list",
            StartShelf::Off => "Switched off",
            StartShelf::Microsoft => "From Microsoft",
        }
    }

    /// Microsoft's own are kept apart: they're hardly ever what you came for.
    pub fn holds(self, i: &StartItem, fresh: bool) -> bool {
        match self {
            StartShelf::New => fresh,
            StartShelf::On => i.on && !i.from_microsoft(),
            StartShelf::Hidden => i.on && !i.in_windows && !i.from_microsoft(),
            StartShelf::Off => !i.on && !i.from_microsoft(),
            StartShelf::Microsoft => i.from_microsoft(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PcEvent {
    Show(StartShelf),
    ShelfMenu,
    Open(String),
    /// Back to the list, on a page too narrow for both.
    Close,
    /// Switches one the other way.
    Flip(String),
    ShowInFolder(String),
    /// You've seen what's new.
    Seen,
}

pub type PcHandler = Rc<dyn Fn(&PcEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct StartPage {
    pub palette: Palette,
    pub shelves: Vec<(StartShelf, usize)>,
    pub now: StartShelf,
    pub rows: Rc<Vec<StartItem>>,
    /// What's said in place of rows, when there are none.
    pub none: &'static str,
    pub open: Option<StartItem>,
    /// The one being switched, and which way.
    pub switching: Option<(String, bool)>,
    pub list: UniformListScrollHandle,
    pub sheet: ScrollHandle,
    pub shelf_at: Anchor,
    pub width_px: f32,
    pub on: PcHandler,
}

/// Its line under the name: who made it and how it starts, or what's wrong with it.
fn under(i: &StartItem) -> String {
    if i.gone {
        return "Its program isn't there any more".into();
    }
    let how = match i.kind {
        StartKind::App => "App",
        StartKind::Task => "Scheduled task",
        StartKind::Service => "Background service",
    };
    match i.maker.is_empty() {
        true => how.into(),
        false => format!("{how} \u{00B7} {}", i.maker),
    }
}

/// How it starts and what switching it off does, in sentences.
fn told(i: &StartItem) -> String {
    let mut out = match i.kind {
        StartKind::App => "Opens when you sign in.".to_string(),
        StartKind::Task => "A scheduled task that runs when you sign in or the PC starts.".into(),
        StartKind::Service => "Runs in the background from the moment the PC starts.".into(),
    };
    if !i.in_windows {
        out += " Windows' own list doesn't show it.";
    }
    if i.gone {
        out += " Its program isn't there any more, so this does nothing now.";
    }
    out
}

fn switch(i: &StartItem, switching: &Option<(String, bool)>, pal: Palette) -> AnyElement {
    if i.locked.is_some() {
        return svg()
            .path(assets::LOCK)
            .size(theme::icon_small())
            .text_color(pal.muted)
            .into_any_element();
    }
    let on = match switching {
        Some((id, to)) if *id == i.id => *to,
        _ => i.on,
    };
    Toggle::new(format!("pc-toggle-{}", i.id), on, pal).into_any_element()
}

impl StartPage {
    fn does(&self, e: PcEvent) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        let on = self.on.clone();
        move |_, w, cx| on(&e, w, cx)
    }

    fn list(&self, narrow: bool) -> AnyElement {
        let pal = self.palette;
        let body = if self.rows.is_empty() {
            shelves::nothing(self.none, pal)
        } else {
            let (rows, on) = (self.rows.clone(), self.on.clone());
            let words = shelves::words_px(self.width_px, self.open.is_some(), SWITCH_PX);
            let (switching, open) = (
                self.switching.clone(),
                self.open.as_ref().map(|o| o.id.clone()),
            );
            uniform_list("pc-list", rows.len(), move |range, window, cx| {
                range
                    .map(|n| {
                        let i = &rows[n];
                        let open = open.as_deref() == Some(i.id.as_str());
                        start_row(i, (open, words), &switching, pal, &on, window, cx)
                    })
                    .collect()
            })
            .size_full()
            .track_scroll(self.list.clone())
            .into_any_element()
        };
        let mut top = Vec::new();
        if narrow {
            top.push(anchored(
                self.shelf_at.clone(),
                Button::new("pc-shelf", self.now.title(), pal)
                    .icon(assets::CHEVRON_DOWN)
                    .keyboard()
                    .on_click(self.does(PcEvent::ShelfMenu)),
            ));
        }
        if self.now == StartShelf::New {
            top.push(
                Button::new("pc-seen", "I've seen these", pal)
                    .keyboard()
                    .on_click(self.does(PcEvent::Seen))
                    .into_any_element(),
            );
        }
        shelves::list(top, body, &self.list)
    }

    fn opened(&self, i: &StartItem, alone: bool, window: &Window) -> AnyElement {
        let pal = self.palette;
        let small = |t: SharedString| {
            div()
                .text_token(theme::SMALL)
                .text_color(pal.muted)
                .child(t)
        };
        let busy = matches!(&self.switching, Some((id, _)) if *id == i.id);
        let main = match (i.locked, i.from_store(), i.on) {
            (Some(_), ..) => None,
            (_, true, _) => Some("Open Windows' list"),
            _ if busy => Some("Switching\u{2026}"),
            (_, _, true) => Some("Switch off"),
            (_, _, false) => Some("Switch on"),
        };
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(theme::s8())
            .pt(theme::s16())
            .pb(theme::s16())
            .children(main.map(|says| {
                Button::new("pc-switch", says, pal)
                    .kind(ButtonKind::Main)
                    .keyboard()
                    .on_click(self.does(PcEvent::Flip(i.id.clone())))
            }))
            .when(i.file.is_some() && !i.gone, |el| {
                el.child(
                    Button::new("pc-folder", "Show in folder", pal)
                        .keyboard()
                        .on_click(self.does(PcEvent::ShowInFolder(i.id.clone()))),
                )
            });
        let note = match (i.locked, i.kind) {
            (Some(why), _) => Some(format!("{why} Inline leaves it on.")),
            (_, StartKind::Service) if i.on => {
                Some("Switched off, it only starts when an app asks for it. Windows asks you before it changes.".into())
            }
            (_, StartKind::Task) if i.on => {
                Some("Switched off, it stays in Windows' Task Scheduler and doesn't run.".into())
            }
            _ if i.from_store() => {
                Some("It's from the Microsoft Store. Windows only lets its own Settings switch those.".into())
            }
            _ => None,
        };
        let inside = div()
            .when(alone, |el| {
                el.child(
                    div().pb(theme::s8()).flex().child(
                        Button::new("pc-back", "Back to the list", pal)
                            .kind(ButtonKind::Quiet)
                            .icon(assets::CHEVRON_LEFT)
                            .flush(true)
                            .keyboard()
                            .on_click(self.does(PcEvent::Close)),
                    ),
                )
            })
            .child(
                div()
                    .text_token(theme::TITLE)
                    .text_color(pal.text)
                    .child(SharedString::from(i.name.clone())),
            )
            .child(
                div()
                    .pt(theme::s8())
                    .child(shelves::words(told(i), pal).text_color(pal.ink)),
            )
            .child(buttons)
            .children(note.map(|n| div().pb(theme::s16()).child(small(n.into()))))
            .when(!i.maker.is_empty(), |el| {
                el.child(shelves::fact(
                    "Made by",
                    shelves::words(i.maker.clone(), pal),
                    pal,
                ))
            })
            .when(!i.says.is_empty(), |el| {
                el.child(shelves::fact(
                    "Also called",
                    shelves::words(i.says.clone(), pal),
                    pal,
                ))
            })
            .when(!i.command.is_empty(), |el| {
                el.child(
                    shelves::fact(
                        "Runs",
                        div()
                            .pb(theme::s8())
                            .text_token(theme::SMALL)
                            .text_color(pal.ink)
                            .child(SharedString::from(breakable(&i.command))),
                        pal,
                    )
                    .items_start(),
                )
            });
        shelves::sheet("pc-open", inside, &self.sheet, pal, window)
    }
}

/// A long path has places to break it at, or it would run off the sheet.
fn breakable(command: &str) -> String {
    let short = inline_core::truncate(command, 400);
    short.replace('\\', "\\\u{200B}")
}

impl RenderOnce for StartPage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let room = room_for(self.width_px);
        let only_open = !room.beside && self.open.is_some();
        let groups = room.groups.then(|| {
            let all: Vec<shelves::Group> = (self.shelves.iter())
                .map(|(s, n)| shelves::Group {
                    title: s.title().into(),
                    count: *n,
                    apart: *s == StartShelf::Microsoft,
                })
                .collect();
            let names: Vec<StartShelf> = self.shelves.iter().map(|(s, _)| *s).collect();
            let now = names.iter().position(|s| *s == self.now);
            let on = shelves::by_index(&self.on, move |i| names.get(i).copied().map(PcEvent::Show));
            let now = now.unwrap_or(usize::MAX);
            shelves::groups("pc-groups", &all, now, self.palette, &on, window, cx)
        });
        let list = (!only_open).then(|| self.list(!room.groups));
        let open = (self.open.as_ref()).map(|i| self.opened(i, only_open, window));
        shelves::three(self.width_px, groups, list, open)
    }
}

/// The switch at the end of a line, with the room it is pressed in.
const SWITCH_PX: f32 = 58.0;

fn start_row(
    i: &StartItem,
    (open, words): (bool, f32),
    switching: &Option<(String, bool)>,
    pal: Palette,
    on: &PcHandler,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (go, flip) = (on.clone(), on.clone());
    let (e, f) = (PcEvent::Open(i.id.clone()), PcEvent::Flip(i.id.clone()));
    let tip = match (i.locked, i.on) {
        (Some(why), _) => why,
        (_, true) => "Switch it off",
        (_, false) => "Switch it on",
    };
    let locked = i.locked.is_some();
    let cut = |t: &str, style| SharedString::from(theme::cut_to(t, style, words, window));
    let (name, below) = (
        cut(&i.name, theme::BODY_STRONG),
        cut(&under(i), theme::SMALL),
    );
    let id = SharedString::from(format!("pc-{}", i.id));
    let row = shelves::line(id, open, pal, move |_, w, cx| go(&e, w, cx), window, cx)
        .flex()
        .items_center()
        .gap(theme::s12());
    shelves::line_room()
        .child(
            row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(theme::r(1.0))
                    .child(
                        div()
                            .truncate()
                            .text_token(theme::BODY_STRONG)
                            .text_color(pal.text)
                            .child(name),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_token(theme::SMALL)
                            .text_color(pal.muted)
                            .child(below),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("pc-flip-{}", i.id)))
                    .flex_none()
                    .p(theme::s8())
                    .tooltip(move |_, cx| tooltip_view(tip, None, pal, cx))
                    .when(!locked, |el| {
                        // The row under it isn't pressed too.
                        el.cursor_pointer()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, w, cx| {
                                cx.stop_propagation();
                                flip(&f, w, cx)
                            })
                    })
                    .child(switch(i, switching, pal)),
            ),
        )
        .into_any_element()
}

/// Memory the way Windows counts it: `3.4 GB`, `460 MB`.
pub fn memory_words(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    match mb {
        m if m >= 1000.0 => format!("{:.1} GB", m / 1024.0),
        m => format!("{m:.0} MB"),
    }
}

/// What's running, the ones that use the most first.
#[derive(IntoElement)]
pub struct RunningPage {
    pub palette: Palette,
    pub running: Option<Running>,
    pub scroll: ScrollHandle,
}

impl RunningPage {
    fn lines(r: &Running) -> Vec<(String, String, u64)> {
        let mut out: Vec<(String, String, u64)> = (r.apps.iter().take(NAMED))
            .map(|a| {
                let by = (a.opened_by.as_ref()).map(|b| format!("Opened by {b}"));
                let many = (a.count > 1).then(|| format!("{} processes", a.count));
                let under: Vec<String> = by.into_iter().chain(many).collect();
                (a.name.clone(), under.join(" \u{00B7} "), a.bytes)
            })
            .collect();
        let rest: u64 = r.apps.iter().skip(NAMED).map(|a| a.bytes).sum();
        if rest > 0 {
            let n = r.apps.len() - NAMED;
            let many = match n {
                1 => "1 more app".to_string(),
                n => format!("{n} more apps"),
            };
            out.push(("Everything else".into(), many, rest));
        }
        out.push(("Windows itself".into(), String::new(), r.windows));
        out
    }
}

impl RenderOnce for RunningPage {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let edge = div()
            .id("pc-running")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(theme::r(theme::PAGE_EDGE_PX))
            .pb(theme::s32());
        let Some(r) = self.running else {
            return edge.child(shelves::nothing("Looking.", pal));
        };
        let line = theme::hairline(window);
        let used = (r.used as f64 / r.total.max(1) as f64) as f32;
        let bar = div()
            .w_full()
            .h(theme::r(10.0))
            .rounded(theme::r(5.0))
            .bg(pal.well)
            .border(line)
            .border_color(pal.line_strong)
            .child(
                div()
                    .h_full()
                    .w(gpui::relative(used.clamp(0.0, 1.0)))
                    .rounded(theme::r(5.0))
                    .bg(pal.text),
            );
        let rows = Self::lines(&r).into_iter().map(|(name, under, bytes)| {
            div()
                .w_full()
                .min_h(theme::r(USED_PX))
                .py(theme::s8())
                .border_b(line)
                .border_color(pal.line)
                .flex()
                .items_center()
                .gap(theme::s12())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_token(theme::BODY_MEDIUM)
                                .text_color(pal.text)
                                .child(SharedString::from(name)),
                        )
                        .when(!under.is_empty(), |el| {
                            el.child(
                                div()
                                    .truncate()
                                    .text_token(theme::SMALL)
                                    .text_color(pal.muted)
                                    .child(SharedString::from(under)),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_none()
                        .text_token(theme::BODY)
                        .text_color(pal.ink)
                        .child(SharedString::from(memory_words(bytes))),
                )
        });
        edge.child(
            div()
                .w_full()
                .max_w(theme::r(COLUMN_PX))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(theme::s8())
                        .pb(theme::s12())
                        .child(
                            div()
                                .text_token(theme::DISPLAY)
                                .text_color(pal.text)
                                .child(SharedString::from(memory_words(r.used))),
                        )
                        .child(div().text_token(theme::BODY).text_color(pal.muted).child(
                            SharedString::from(format!(
                                "of {} memory in use",
                                memory_words(r.total)
                            )),
                        )),
                )
                .child(bar)
                .child(div().pt(theme::s12()).children(rows)),
        )
    }
}

#[cfg(test)]
mod tests {
    use inline_core::RunningApp;

    use super::*;

    fn item(kind: StartKind, maker: &str, on: bool) -> StartItem {
        StartItem::made_up(kind, "Thing", "", maker, on)
    }

    #[test]
    fn microsofts_own_are_only_with_microsoft() {
        let ms = item(StartKind::Service, "Microsoft Corporation", true);
        let razer = item(StartKind::Service, "Razer Inc.", true);
        let steam = item(StartKind::App, "Valve", false);
        use StartShelf::*;
        let holds = |i: &StartItem| {
            [On, Hidden, Off, Microsoft]
                .into_iter()
                .filter(|s| s.holds(i, false))
                .collect::<Vec<_>>()
        };
        assert_eq!(holds(&ms), [Microsoft]);
        assert_eq!(holds(&razer), [On, Hidden]);
        assert_eq!(holds(&steam), [Off]);
        assert!(New.holds(&steam, true) && !New.holds(&steam, false));
    }

    #[test]
    fn memory_is_said_as_windows_says_it() {
        assert_eq!(memory_words(3_650_000_000), "3.4 GB");
        assert_eq!(memory_words(482_344_960), "460 MB");
        let app = |i: usize| RunningApp {
            name: format!("App {i}"),
            bytes: 100,
            count: 1 + i,
            opened_by: (i == 1).then(|| "Claude".into()),
        };
        let r = Running {
            used: 1,
            total: 2,
            apps: (0..14).map(app).collect(),
            windows: 5,
        };
        let lines = RunningPage::lines(&r);
        assert_eq!(lines.len(), NAMED + 2);
        assert_eq!(lines[1].1, "Opened by Claude \u{00B7} 2 processes");
        assert_eq!(lines[NAMED].1, "2 more apps");
    }
}
