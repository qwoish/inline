//! PC Inspector: everything that starts with this PC, also what Windows' own list leaves out,
//! and what uses its memory. What it knows is in inline-core's `startup.rs` and `running.rs`.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, ScrollHandle, SharedString, Styled,
    UniformListScrollHandle, Window, div,
};
use inline_core::{Running, StartItem, StartMemory, StartPlaces, Startup, Switch, Watcher};
use inline_ui::plugin::{Plugin, PluginContext, PluginInfo, Top, background, listener};

use super::{allowed, say};
use crate::components::notes::Anchor;
use crate::components::pc_page::{PcEvent, PcHandler, RunningPage, StartPage, StartShelf};
use crate::components::shelves::room_for;
use crate::components::{
    ActionMenu, FloatAlign, IndexHandler, MenuItem, Segmented, dismiss_layer, float_at,
};
use crate::platform;
use crate::theme::{self, TextStyled};

pub const ID: &str = "pc";

/// How often What's running looks again while it's showing.
const LOOK: Duration = Duration::from_secs(3);
/// What starts is read again when the page comes back after this long.
const OLD: Duration = Duration::from_secs(20);

/// From this wide there's room to say what's left out.
const ROOMY_PX: f32 = 960.0;

/// Only one at a time changes what's remembered: the page, or the look in the background.
static REMEMBERING: Mutex<()> = Mutex::new(());

fn memory_file(cache: &Path) -> PathBuf {
    cache.join("startup.json")
}

/// Changes what's remembered about what starts, and keeps it.
fn remember<R>(cache: &Path, f: impl FnOnce(&mut StartMemory) -> R) -> R {
    let _one = REMEMBERING.lock();
    let file = memory_file(cache);
    let was = StartMemory::read(&file);
    let mut now = was.clone();
    let out = f(&mut now);
    if now != was {
        // Nothing of yours is in it: without it, the next look learns it again.
        let _ = now.save(&file);
    }
    out
}

/// What began to start since the last look, and what's on again after you switched it off.
/// Takes a moment: call it in the background.
pub fn look(cache: &Path) -> (Vec<StartItem>, Vec<StartItem>) {
    read(cache).2
}

type News = (Vec<StartItem>, Vec<StartItem>);

fn read(cache: &Path) -> (Startup, StartMemory, News) {
    remember(cache, |m| {
        let all = StartPlaces::default().read(m);
        let news = m.look(&all.items);
        (all, m.clone(), news)
    })
}

/// How switching one went.
enum Went {
    Changed,
    /// You said no when Windows asked.
    No,
}

/// Switches one and makes sure it did.
fn switch(cache: &Path, item: &StartItem, on: bool) -> Result<Went, String> {
    let places = StartPlaces::default();
    if let Switch::Ask(program, told) = places.switch(item, on).map_err(|e| e.to_string())?
        && !platform::run_as_admin(&program, &told)?
    {
        return Ok(Went::No);
    }
    let now = remember(cache, |m| {
        let was = m.clone();
        m.switched(item, on);
        let there = places.read(m).items.into_iter().find(|i| i.id == item.id);
        let done = there.is_none_or(|i| i.on == on);
        if !done {
            *m = was;
        }
        done
    });
    match now {
        true => Ok(Went::Changed),
        false => Err(format!("Windows didn't change {}.", item.name)),
    }
}

pub struct PcPlugin {
    cache: PathBuf,
    all: Option<Startup>,
    memory: StartMemory,
    reading: bool,
    read_at: Option<Instant>,
    shelf: Option<StartShelf>,
    /// What was typed after Ctrl+F.
    words: String,
    open: Option<String>,
    rows: Rc<Vec<StartItem>>,
    /// The one being switched, and which way.
    switching: Option<(String, bool)>,
    /// What you switched, for Ctrl+Z and Ctrl+Shift+Z: its id and how it was.
    undo: Vec<(String, bool)>,
    redo: Vec<(String, bool)>,
    menu: bool,
    /// What's running is showing.
    running: bool,
    now: Option<Running>,
    watcher: Option<Watcher>,
    watching: bool,
    drawn: Option<Instant>,
    list: UniformListScrollHandle,
    sheet: ScrollHandle,
    column: ScrollHandle,
    shelf_at: Anchor,
}

impl Plugin for PcPlugin {
    fn info() -> PluginInfo {
        PluginInfo {
            id: ID,
            name: "PC Inspector",
            about: "Everything that starts with your PC, also what Windows doesn't list.",
        }
    }

    fn new(ctx: PluginContext, _cx: &mut Context<Self>) -> Self {
        Self {
            cache: ctx.cache,
            all: None,
            memory: StartMemory::default(),
            reading: false,
            read_at: None,
            shelf: None,
            words: String::new(),
            open: None,
            rows: Rc::default(),
            switching: None,
            undo: Vec::new(),
            redo: Vec::new(),
            menu: false,
            running: false,
            now: None,
            watcher: Some(Watcher::default()),
            watching: false,
            drawn: None,
            list: UniformListScrollHandle::new(),
            sheet: ScrollHandle::new(),
            column: ScrollHandle::new(),
            shelf_at: Rc::default(),
        }
    }

    fn wide() -> bool {
        true
    }

    fn fills() -> bool {
        true
    }

    fn top(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Top {
        let pal = theme::palette(cx);
        let n = self.count(StartShelf::On);
        let rest = match theme::layout_width(window) >= ROOMY_PX {
            true => ". What your PC needs isn't listed.",
            false => "",
        };
        let says = (!self.running && self.all.is_some()).then(|| {
            div()
                .pt(theme::s4())
                .text_token(theme::BODY)
                .text_color(pal.muted)
                .child(SharedString::from(match n {
                    1 => format!("1 starts with your PC{rest}"),
                    n => format!("{n} start with your PC{rest}"),
                }))
                .into_any_element()
        });
        let pick = listener(cx, |this: &mut Self, i: &usize, _, cx| {
            this.running = *i == 1;
            this.menu = false;
            cx.notify();
        });
        let which = Segmented::new(
            "pc-which",
            vec!["What starts".into(), "What's running".into()],
            usize::from(self.running),
            pal,
        )
        .keyboard()
        .on_select(pick);
        Top {
            beside: says,
            end: Some(which.into_any_element()),
        }
    }

    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = theme::palette(cx);
        let away = self.drawn.is_none_or(|d| d.elapsed() > OLD);
        self.drawn = Some(Instant::now());
        if self.running {
            self.watch(cx);
            return RunningPage {
                palette: pal,
                running: self.now.clone(),
                scroll: self.column.clone(),
            }
            .into_any_element();
        }
        if self.read_at.is_none() || (away && self.read_at.is_some_and(|r| r.elapsed() > OLD)) {
            self.read(cx);
        }
        if self.all.is_none() {
            return div()
                .pl(theme::r(theme::PAGE_EDGE_PX))
                .pr(theme::r(theme::PAGE_EDGE_PX))
                .child(crate::components::shelves::nothing(
                    "Asking Windows what starts.",
                    pal,
                ))
                .into_any_element();
        }
        let width = theme::layout_width(window) - theme::PAGE_EDGE_PX * 2.0;
        if self.open.is_none() && room_for(width).beside {
            self.open = self.rows.first().map(|i| i.id.clone());
        }
        let open = self.open.as_ref();
        let open = open.and_then(|id| self.items().iter().find(|i| i.id == *id).cloned());
        let on: PcHandler = Rc::new(listener(cx, |this, e: &PcEvent, _, cx| {
            this.does(e, cx);
            cx.notify();
        }));
        StartPage {
            palette: pal,
            shelves: self.shelves(),
            now: self.shelf(),
            rows: self.rows.clone(),
            none: match (self.words.is_empty(), self.shelf()) {
                (false, _) => "Nothing here has those words.",
                (_, StartShelf::Off) => "You haven't switched anything off.",
                _ => "Nothing here.",
            },
            open,
            switching: self.switching.clone(),
            list: self.list.clone(),
            sheet: self.sheet.clone(),
            shelf_at: self.shelf_at.clone(),
            width_px: width,
            on,
        }
        .into_any_element()
    }

    fn over(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.menu {
            return None;
        }
        let pal = theme::palette(cx);
        let all = self.shelves();
        let items: Vec<MenuItem> = all.iter().map(|(s, _)| s.title().into()).collect();
        let pick: IndexHandler = Rc::new(listener(cx, move |this: &mut Self, i: &usize, _, cx| {
            this.menu = false;
            if let Some((s, _)) = all.get(*i) {
                this.show(*s);
            }
            cx.notify();
        }));
        let menu = ActionMenu::new("pc-menu", pal, items).on_select(pick);
        let placed = float_at(
            "pc-menu-float",
            self.shelf_at.get(),
            FloatAlign::Left,
            menu.into_any_element(),
            window,
            cx,
        );
        Some(dismiss_layer(
            "pc-menu-layer",
            placed,
            listener(cx, |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                this.close_over(cx)
            }),
        ))
    }

    fn close_over(&mut self, cx: &mut Context<Self>) {
        self.menu = false;
        cx.notify();
    }

    fn key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        match key {
            // A narrow page goes back to its list.
            "escape" if self.open.is_some() => {
                self.open = None;
                cx.notify();
                true
            }
            "ctrl-z" | "ctrl-shift-z" if self.switching.is_some() => true,
            "ctrl-z" | "ctrl-shift-z" => {
                let back = key == "ctrl-z";
                let from = if back { &mut self.undo } else { &mut self.redo };
                let Some((id, on)) = from.pop() else {
                    return false;
                };
                let to = if back { &mut self.redo } else { &mut self.undo };
                to.push((id.clone(), !on));
                self.switch(&id, on, false, cx);
                true
            }
            _ => false,
        }
    }

    fn find(&mut self, words: &str, cx: &mut Context<Self>) -> Option<usize> {
        if self.running {
            return None;
        }
        self.words = words.trim().to_lowercase();
        self.lay_out();
        cx.notify();
        Some(self.rows.len())
    }
}

impl PcPlugin {
    fn items(&self) -> &[StartItem] {
        self.all.as_ref().map_or(&[], |a| &a.items)
    }

    fn count(&self, shelf: StartShelf) -> usize {
        let fresh = |i: &StartItem| self.memory.fresh.contains(&i.id);
        self.items()
            .iter()
            .filter(|i| shelf.holds(i, fresh(i)))
            .count()
    }

    fn shelves(&self) -> Vec<(StartShelf, usize)> {
        use StartShelf::*;
        [New, On, Hidden, Off, Microsoft]
            .into_iter()
            .map(|s| (s, self.count(s)))
            .filter(|(s, n)| *s != New || *n > 0)
            .collect()
    }

    fn shelf(&self) -> StartShelf {
        match self.shelf {
            Some(StartShelf::New) if self.count(StartShelf::New) == 0 => StartShelf::On,
            Some(s) => s,
            None if self.count(StartShelf::New) > 0 => StartShelf::New,
            None => StartShelf::On,
        }
    }

    fn lay_out(&mut self) {
        let shelf = self.shelf();
        let has = |i: &StartItem| {
            let all = format!("{} {} {} {}", i.name, i.says, i.maker, i.command).to_lowercase();
            self.words.split_whitespace().all(|w| all.contains(w))
        };
        // Something looked for is looked for everywhere.
        let rows = (self.items().iter())
            .filter(|i| match self.words.is_empty() {
                true => shelf.holds(i, self.memory.fresh.contains(&i.id)),
                false => has(i),
            })
            .cloned()
            .collect();
        self.rows = Rc::new(rows);
    }

    fn show(&mut self, shelf: StartShelf) {
        self.shelf = Some(shelf);
        self.open = None;
        self.list.scroll_to_item(0, gpui::ScrollStrategy::Top);
        self.lay_out();
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.reading, true) {
            return;
        }
        let cache = self.cache.clone();
        background(
            cx,
            move || read(&cache),
            |this, (all, memory, _), cx| {
                this.reading = false;
                this.read_at = Some(Instant::now());
                this.all = Some(all);
                this.memory = memory;
                this.lay_out();
                cx.notify();
            },
        );
    }

    /// Looks at what's running again and again, for as long as the page shows it.
    fn watch(&mut self, cx: &mut Context<Self>) {
        if self.watching {
            return;
        }
        let Some(mut watcher) = self.watcher.take() else {
            return;
        };
        self.watching = true;
        let work = move || {
            let now = watcher.look();
            (watcher, now)
        };
        background(cx, work, |this, (watcher, now), cx| {
            this.watcher = Some(watcher);
            this.now = Some(now);
            cx.notify();
            cx.spawn(async move |this, cx| {
                let since = Instant::now();
                cx.background_executor().timer(LOOK).await;
                let _ = this.update(cx, |this, cx| {
                    this.watching = false;
                    // Not drawn since the last look, it isn't showing.
                    if this.running && this.drawn.is_some_and(|d| d >= since) {
                        this.watch(cx);
                    }
                });
            })
            .detach();
        });
    }

    fn does(&mut self, e: &PcEvent, cx: &mut Context<Self>) {
        match e {
            PcEvent::Show(s) => self.show(*s),
            PcEvent::ShelfMenu => self.menu = true,
            PcEvent::Open(id) => {
                self.open = Some(id.clone());
                self.sheet.set_offset(gpui::Point::default());
            }
            PcEvent::Close => self.open = None,
            PcEvent::Flip(id) => {
                if let Some(on) = self.items().iter().find(|i| i.id == *id).map(|i| i.on) {
                    self.switch(id, !on, true, cx);
                }
            }
            PcEvent::ShowInFolder(id) => {
                let file = (self.items().iter().find(|i| i.id == *id)).and_then(|i| i.file.clone());
                if let Some(f) = file
                    && allowed(cx).file_picker
                    && let Err(e) = platform::select_in_explorer(&f)
                {
                    say(e, None, cx);
                }
            }
            PcEvent::Seen => {
                self.memory.fresh.clear();
                let cache = self.cache.clone();
                remember(&cache, |m| m.fresh.clear());
                self.shelf = None;
                self.open = None;
                self.lay_out();
            }
        }
    }

    /// Switches one in the background: Windows may ask you first. `yours`: it's a new change,
    /// for Ctrl+Z to take back.
    fn switch(&mut self, id: &str, on: bool, yours: bool, cx: &mut Context<Self>) {
        let Some(item) = self.items().iter().find(|i| i.id == id).cloned() else {
            return;
        };
        // A test run changes nothing on the PC it runs on.
        if self.switching.is_some() || !allowed(cx).screen {
            return;
        }
        if item.from_store() {
            if let Err(e) = platform::open_startup_settings() {
                say(e, None, cx);
            }
            return;
        }
        self.switching = Some((id.to_string(), on));
        cx.notify();
        let cache = self.cache.clone();
        let was = item.on;
        let work = {
            let item = item.clone();
            move || {
                let went = switch(&cache, &item, on);
                (went, read(&cache))
            }
        };
        background(cx, work, move |this, (went, (all, memory, _)), cx| {
            this.switching = None;
            this.read_at = Some(Instant::now());
            this.all = Some(all);
            this.memory = memory;
            this.lay_out();
            let words = match went {
                Ok(Went::Changed) => {
                    if yours {
                        this.undo.push((item.id.clone(), was));
                        this.redo.clear();
                    }
                    match on {
                        true => format!("{} starts with your PC again.", item.name),
                        false => format!(
                            "{} won't start with your PC any more. Ctrl+Z switches it back on.",
                            item.name
                        ),
                    }
                }
                Ok(Went::No) => format!("{} is as it was.", item.name),
                Err(e) => e,
            };
            say(words, None, cx);
            cx.notify();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_remembered_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        remember(dir.path(), |m| m.fresh.insert("app:x".into()));
        assert!(remember(dir.path(), |m| m.fresh.contains("app:x")));
        assert!(memory_file(dir.path()).is_file());
    }
}
