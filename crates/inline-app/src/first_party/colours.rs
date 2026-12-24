//! Colours: click any colour on the screen to copy it. They're kept here, with a name and the
//! project they're for if you give them one (inline-core's `colours.rs`).

use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, ClipboardItem, Context, Entity, Global, IntoElement,
    ParentElement, ScrollHandle, SharedString, Styled, UniformListScrollHandle, WeakEntity, Window,
    div,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::{Colour, Vault, write_hex};
use inline_ui::plugin::{Plugin, PluginContext, PluginInfo, Top, background, contain, listener};

use super::clipboard_view::VaultGeneration;
use super::{Keys, allowed, say};
use crate::components::colours_page::{ColourEvent, ColourHandler, ColoursPage, title};
use crate::components::notes::Anchor;
use crate::components::shelves::{self, room_for};
use crate::components::{
    ActionMenu, Button, ButtonKind, FloatAlign, IndexHandler, MenuItem, dismiss_layer, float_at,
};
use crate::theme::{self, TextStyled};

pub const ID: &str = "colours";

/// The running plugin, for its hotkey.
struct Here(WeakEntity<ColoursPlugin>);

impl Global for Here {}

/// Its hotkey was pressed: the loupe goes over the screen.
pub fn hotkey(cx: &mut App) {
    let Some(here) = cx.try_global::<Here>().map(|h| h.0.clone()) else {
        return;
    };
    let _ = here.update(cx, |this, cx| {
        // From another app it isn't for the project that happens to be open here.
        let _ = contain(ID, || this.pick(None, cx));
    });
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Shelf {
    All,
    Project(String),
    /// For no project.
    Loose,
}

impl Shelf {
    fn holds(&self, c: &Colour) -> bool {
        match self {
            Shelf::All => true,
            Shelf::Project(p) => c.project.as_ref() == Some(p),
            Shelf::Loose => c.project.is_none(),
        }
    }
}

enum Menu {
    Shelf,
    Project,
}

pub struct ColoursPlugin {
    vault: Option<Vault>,
    all: Vec<Colour>,
    /// Projects by their folder's name, with their titles.
    projects: Rc<Vec<(String, String)>>,
    read_at: Option<u64>,
    ready: bool,
    trouble: Option<String>,
    shelf: Shelf,
    words: String,
    rows: Rc<Vec<Colour>>,
    open: Option<(String, Entity<InputState>)>,
    /// It was opened to fill the room beside the list, so it goes when there's none.
    by_itself: bool,
    menu: Option<Menu>,
    list: UniformListScrollHandle,
    sheet: ScrollHandle,
    shelf_at: Anchor,
    project_at: Anchor,
}

impl Plugin for ColoursPlugin {
    fn info() -> PluginInfo {
        PluginInfo {
            id: ID,
            name: "Colours",
            about: "Click any colour on your screen to copy it, and keep the good ones.",
        }
    }

    fn new(ctx: PluginContext, cx: &mut Context<Self>) -> Self {
        let here = cx.weak_entity();
        cx.set_global(Here(here));
        Self {
            vault: Vault::open(&ctx.vault).ok().map(|v| v.with_agent("app")),
            all: Vec::new(),
            projects: Rc::default(),
            read_at: None,
            ready: false,
            trouble: None,
            shelf: Shelf::All,
            words: String::new(),
            rows: Rc::default(),
            open: None,
            by_itself: false,
            menu: None,
            list: UniformListScrollHandle::new(),
            sheet: ScrollHandle::new(),
            shelf_at: Rc::default(),
            project_at: Rc::default(),
        }
    }

    fn wide() -> bool {
        true
    }

    fn fills() -> bool {
        true
    }

    fn top(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Top {
        let pal = theme::palette(cx);
        let key = cx.try_global::<Keys>().and_then(|k| k.colour.clone());
        let pick = Button::new("colour-pick", "Pick a colour", pal)
            .kind(ButtonKind::Main)
            .keyboard()
            .on_click(listener(cx, |this, _, _, cx| this.pick_here(cx)));
        let end = div()
            .flex()
            .items_center()
            .gap(theme::s16())
            .children(key.map(|k| {
                div()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(SharedString::from(format!("Or {k}, anywhere")))
            }))
            .child(pick);
        Top {
            beside: None,
            end: Some(end.into_any_element()),
        }
    }

    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.read_again(cx);
        let pal = theme::palette(cx);
        let says = match (&self.trouble, self.ready, self.all.is_empty()) {
            (Some(t), ..) => Some(t.clone()),
            (_, true, true) => Some(
                "None yet. Pick a colour, then click it anywhere on your screen: it's copied, and kept here.".into(),
            ),
            (_, false, _) => Some(String::new()),
            _ => None,
        };
        if let Some(says) = says {
            return div()
                .pl(theme::r(theme::PAGE_EDGE_PX))
                .pr(theme::r(theme::PAGE_EDGE_PX))
                .child(shelves::nothing(says, pal))
                .into_any_element();
        }
        let width = theme::layout_width(window) - theme::PAGE_EDGE_PX * 2.0;
        if self.open.is_none()
            && room_for(width).beside
            && let Some(first) = self.rows.first().map(|c| c.id.clone())
        {
            self.open(&first, window, cx);
            self.by_itself = true;
        } else if self.by_itself && !room_for(width).beside && self.renamed(cx).is_none() {
            self.open = None;
            self.by_itself = false;
        }
        let on: ColourHandler = Rc::new(listener(cx, |this, e: &ColourEvent, w, cx| {
            this.does(e, w, cx);
            cx.notify();
        }));
        let shelves = self.shelves();
        let open = self.open.as_ref().and_then(|(id, name)| {
            let c = self.all.iter().find(|c| c.id == *id)?;
            Some((c.clone(), name.clone()))
        });
        ColoursPage {
            palette: pal,
            now: shelves.iter().position(|s| *s == self.shelf).unwrap_or(0),
            groups: shelves
                .iter()
                .enumerate()
                .map(|(i, s)| shelves::Group {
                    title: self.title(s),
                    count: self.all.iter().filter(|c| s.holds(c)).count(),
                    apart: i == 1,
                })
                .collect(),
            rows: self.rows.clone(),
            projects: self.projects.clone(),
            open,
            list: self.list.clone(),
            sheet: self.sheet.clone(),
            shelf_at: self.shelf_at.clone(),
            project_at: self.project_at.clone(),
            width_px: width,
            on,
        }
        .into_any_element()
    }

    fn over(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pal = theme::palette(cx);
        let (at, items): (Anchor, Vec<MenuItem>) = match self.menu.as_ref()? {
            Menu::Shelf => (
                self.shelf_at.clone(),
                (self.shelves().iter())
                    .map(|s| self.title(s).into())
                    .collect(),
            ),
            Menu::Project => (
                self.project_at.clone(),
                std::iter::once("None".into())
                    .chain(self.projects.iter().map(|(_, t)| t.clone().into()))
                    .collect(),
            ),
        };
        let pick: IndexHandler = Rc::new(listener(cx, |this: &mut Self, i: &usize, _, cx| {
            match this.menu.take() {
                Some(Menu::Shelf) => this.show(*i),
                Some(Menu::Project) => this.move_to(*i, cx),
                None => {}
            }
            cx.notify();
        }));
        let menu = ActionMenu::new("colour-menu", pal, items).on_select(pick);
        let placed = float_at(
            "colour-menu-float",
            at.get(),
            FloatAlign::Left,
            menu.into_any_element(),
            window,
            cx,
        );
        Some(dismiss_layer(
            "colour-menu-layer",
            placed,
            listener(cx, |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                this.close_over(cx)
            }),
        ))
    }

    fn close_over(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
    }

    fn key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let now = self.open.as_ref().map(|(id, _)| id.clone());
        match (key, now) {
            ("escape", Some(_)) => {
                self.keep_name(cx);
                self.open = None;
            }
            ("delete", Some(id)) => self.remove(&id, cx),
            ("ctrl-c", Some(id)) => match self.all.iter().find(|c| c.id == id) {
                Some(c) => copy(c.hex.clone(), cx),
                None => return false,
            },
            _ => return false,
        }
        cx.notify();
        true
    }

    fn find(&mut self, words: &str, cx: &mut Context<Self>) -> Option<usize> {
        self.words = words.trim().to_lowercase();
        self.lay_out();
        cx.notify();
        Some(self.rows.len())
    }

    fn unsaved(&self, cx: &App) -> Option<String> {
        let (c, typed) = self.renamed(cx)?;
        Some(format!("{} isn't called {typed} yet.", c.hex))
    }
}

fn copy(words: String, cx: &mut App) {
    let said = format!("Copied {words}.");
    if allowed(cx).clipboard {
        cx.write_to_clipboard(ClipboardItem::new_string(words));
    }
    say(said, None, cx);
}

impl ColoursPlugin {
    fn read_again(&mut self, cx: &mut Context<Self>) {
        let generation = cx
            .try_global::<VaultGeneration>()
            .copied()
            .unwrap_or_default()
            .0;
        if self.read_at == Some(generation) {
            return;
        }
        let Some(vault) = self.vault.clone() else {
            self.trouble = Some("Inline couldn't open its folder.".into());
            return;
        };
        self.read_at = Some(generation);
        let work = move || {
            let projects: Vec<(String, String)> = (vault.projects().0.iter())
                .map(|p| (p.name.clone(), p.title()))
                .collect();
            (vault.colours().map_err(|e| e.to_string()), projects)
        };
        background(cx, work, |this, (all, projects), cx| {
            this.ready = true;
            this.projects = Rc::new(projects);
            match all {
                Ok(all) => {
                    this.trouble = None;
                    this.all = all;
                }
                Err(e) => this.trouble = Some(e),
            }
            this.lay_out();
            cx.notify();
        });
    }

    /// Reads them now, after a change of its own.
    fn read_now(&mut self) {
        if let Some(Ok(all)) = self.vault.as_ref().map(Vault::colours) {
            self.all = all;
        }
        self.lay_out();
    }

    fn lay_out(&mut self) {
        if !self.shelves().contains(&self.shelf) {
            self.shelf = Shelf::All;
        }
        let has = |c: &Colour| {
            let project = c.project.as_deref().map(|p| title(&self.projects, p));
            let all = format!("{} {} {}", c.name, c.hex, project.unwrap_or_default());
            let all = all.to_lowercase();
            self.words.split_whitespace().all(|w| all.contains(w))
        };
        let rows = (self.all.iter())
            .filter(|c| match self.words.is_empty() {
                true => self.shelf.holds(c),
                false => has(c),
            })
            .cloned()
            .collect();
        self.rows = Rc::new(rows);
        let there = |id: &str| self.all.iter().any(|c| c.id == id);
        if self.open.as_ref().is_some_and(|(id, _)| !there(id)) {
            self.open = None;
        }
    }

    /// All of them, then each project that has some, then those that are for none.
    fn shelves(&self) -> Vec<Shelf> {
        let mut out = vec![Shelf::All];
        let mut names: Vec<&String> = self.all.iter().filter_map(|c| c.project.as_ref()).collect();
        names.sort();
        names.dedup();
        if names.is_empty() {
            return out;
        }
        out.extend(names.into_iter().cloned().map(Shelf::Project));
        if self.all.iter().any(|c| c.project.is_none()) {
            out.push(Shelf::Loose);
        }
        out
    }

    fn title(&self, s: &Shelf) -> String {
        match s {
            Shelf::All => "All".into(),
            Shelf::Project(p) => title(&self.projects, p),
            Shelf::Loose => "No project".into(),
        }
    }

    fn show(&mut self, i: usize) {
        if let Some(s) = self.shelves().into_iter().nth(i) {
            self.shelf = s;
            self.open = None;
            self.list.scroll_to_item(0, gpui::ScrollStrategy::Top);
            self.lay_out();
        }
    }

    fn does(&mut self, e: &ColourEvent, window: &mut Window, cx: &mut Context<Self>) {
        match e {
            ColourEvent::Show(i) => {
                self.keep_name(cx);
                self.show(*i);
            }
            ColourEvent::ShelfMenu => self.menu = Some(Menu::Shelf),
            ColourEvent::Open(id) => {
                self.open(&id.clone(), window, cx);
                self.by_itself = false;
            }
            ColourEvent::Close => {
                self.keep_name(cx);
                self.open = None;
            }
            ColourEvent::Copy(words) => copy(words.clone(), cx),
            ColourEvent::ProjectMenu => {
                self.keep_name(cx);
                self.menu = Some(Menu::Project);
            }
            ColourEvent::Remove(id) => self.remove(&id.clone(), cx),
        }
    }

    fn open(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_name(cx);
        let Some(c) = self.all.iter().find(|c| c.id == id) else {
            return;
        };
        let was = c.name.clone();
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(SharedString::from("What you call it"))
                .default_value(was)
        });
        cx.subscribe_in(&name, window, |this, _, ev, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.keep_name(cx);
            }
        })
        .detach();
        self.sheet.set_offset(gpui::Point::default());
        self.open = Some((id.to_string(), name));
    }

    /// The open one, with the name you typed when it's another than it has.
    fn renamed(&self, cx: &App) -> Option<(Colour, String)> {
        let (id, name) = self.open.as_ref()?;
        let typed = name.read(cx).value().trim().to_string();
        let c = self.all.iter().find(|c| c.id == *id)?;
        (c.name != typed).then(|| (c.clone(), typed))
    }

    fn keep_name(&mut self, cx: &mut Context<Self>) {
        if let Some((mut c, typed)) = self.renamed(cx) {
            c.name = typed;
            self.change(&c, None, cx);
        }
    }

    fn change(&mut self, c: &Colour, said: Option<String>, cx: &mut Context<Self>) {
        let Some(vault) = &self.vault else { return };
        match vault.change_colour(c) {
            Ok(op) => {
                if let Some(said) = said {
                    say(said, Some(op), cx);
                }
            }
            Err(e) => say(e.to_string(), None, cx),
        }
        self.read_now();
        cx.notify();
    }

    fn move_to(&mut self, i: usize, cx: &mut Context<Self>) {
        let now = self.open.as_ref().map(|(id, _)| id.clone());
        let Some(mut c) = now.and_then(|id| self.all.iter().find(|c| c.id == id).cloned()) else {
            return;
        };
        let to = i.checked_sub(1).and_then(|i| self.projects.get(i)).cloned();
        let said = match &to {
            Some((_, t)) => format!("Agents in {t} are told about {} now.", c.hex),
            None => format!("{} isn't for a project any more.", c.hex),
        };
        c.project = to.map(|(name, _)| name);
        self.change(&c, Some(said), cx);
    }

    fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(vault) = &self.vault else { return };
        let hex = self.all.iter().find(|c| c.id == id).map(|c| c.hex.clone());
        match vault.remove_colour(id) {
            Ok(op) => {
                self.open = None;
                say(
                    format!("Removed {}.", hex.unwrap_or_default()),
                    Some(op),
                    cx,
                );
            }
            Err(e) => say(e.to_string(), None, cx),
        }
        self.read_now();
    }

    /// From the page, it's for the project the page shows.
    fn pick_here(&mut self, cx: &mut Context<Self>) {
        let project = match &self.shelf {
            Shelf::Project(p) => Some(p.clone()),
            _ => None,
        };
        self.pick(project, cx);
    }

    fn pick(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        if !allowed(cx).screen && !crate::snip::has_test_screen() {
            return;
        }
        let (tx, rx) = async_channel::bounded(1);
        if !crate::snip::open_loupe(move |c| {
            let _ = tx.try_send(c);
        }) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let Ok(Some(rgb)) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let _ = contain(ID, || this.picked(rgb, project, cx));
            });
        })
        .detach();
    }

    fn picked(&mut self, rgb: [u8; 3], project: Option<String>, cx: &mut Context<Self>) {
        let hex = write_hex(rgb);
        if allowed(cx).clipboard {
            cx.write_to_clipboard(ClipboardItem::new_string(hex));
        }
        let Some(vault) = &self.vault else { return };
        match vault.keep_colour(rgb, project.as_deref()) {
            Ok(_) => {
                // The new one is first, and opens by itself where there's room.
                self.keep_name(cx);
                self.open = None;
                self.list.scroll_to_item(0, gpui::ScrollStrategy::Top);
            }
            Err(e) => say(e.to_string(), None, cx),
        }
        self.read_now();
        cx.notify();
    }
}
