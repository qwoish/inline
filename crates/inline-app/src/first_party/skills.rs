//! Skills: every skill on this PC, whatever tool's folder it's in, sorted into groups and
//! linked to the profiles it belongs to. What it knows is in
//! inline-core's `skills.rs`; the skills' own folders are only read.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;

use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, Entity, IntoElement, ScrollHandle,
    SharedString, UniformListScrollHandle, Window,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::{
    SKILL_GROUPS, Skill, SkillEdit, SkillInside, SkillMemory, SkillNews, UNSORTED, Vault,
    find_skills,
};
use inline_ui::plugin::{Plugin, PluginContext, PluginInfo, Top, background, listener};

use super::clipboard_view::VaultGeneration;
use super::{allowed, open_place, say};
use crate::assets;
use crate::components::notes::Anchor;
use crate::components::shelves::room_for;
use crate::components::skill_shelf::{
    OpenSkill, Shelf, SkillEvent, SkillHandler, SkillRow, SkillShelf, skill_count, skill_find,
    skill_none,
};
use crate::components::{
    ActionMenu, FloatAlign, IndexHandler, MenuItem, dismiss_layer, float_at, name_panel,
};
use crate::theme;

pub const ID: &str = "skills";
/// How much of a skill's file the page shows; some are a book.
const BODY_CHARS: usize = 6000;

/// Only one at a time changes what's remembered: the page, or the look in the background.
static REMEMBERING: Mutex<()> = Mutex::new(());

/// Changes what's remembered about the skills, and keeps it.
fn remember<R>(cache: &Path, f: impl FnOnce(&mut SkillMemory) -> R) -> (R, SkillMemory) {
    let _one = REMEMBERING.lock();
    let file = cache.join("seen.json");
    let was = SkillMemory::read(&file);
    let mut now = was.clone();
    let out = f(&mut now);
    if now != was {
        // Nothing of yours is in it: without it, the next look learns them again.
        let _ = now.save(&file);
    }
    (out, now)
}

/// The names of skills that are new since the last look. Reads their files: call it in the
/// background.
pub fn look(vault: &Vault, cache: &Path) -> Vec<String> {
    match vault.skills() {
        Ok(all) => remember(cache, |m| m.look(&all)).0,
        Err(_) => Vec::new(),
    }
}

/// The menu that's open, with what each of its rows does.
enum Menu {
    Link(Vec<(String, String)>),
    Group(Vec<Move>),
    Shelf(Vec<Shelf>),
}

#[derive(Clone)]
enum Move {
    To(String),
    New,
    /// Back to where Inline would put it.
    Own,
}

struct Open {
    name: String,
    body: String,
    more: bool,
    note: Entity<InputState>,
}

pub struct SkillsPlugin {
    vault: Option<Vault>,
    cache: PathBuf,
    /// Which are new or changed.
    memory: SkillMemory,
    /// What's in the open one's folder, once it's counted.
    inside: Option<(String, SkillInside)>,
    all: Vec<Skill>,
    /// They were read at least once.
    ready: bool,
    reading: bool,
    trouble: Option<String>,
    read_at: Option<u64>,
    /// Profiles by name and title, in order.
    profiles: Vec<(String, String)>,
    shelf: Option<Shelf>,
    find: Option<Entity<InputState>>,
    words: String,
    /// What answers those words, best first, by place in `all`.
    found: Vec<usize>,
    open: Option<Open>,
    /// It was opened to fill the room beside the list, so it goes when there's none.
    by_itself: bool,
    menu: Option<Menu>,
    naming: Option<Entity<InputState>>,
    rows: Rc<Vec<SkillRow>>,
    list: UniformListScrollHandle,
    body: ScrollHandle,
    link_at: Anchor,
    group_at: Anchor,
    shelf_at: Anchor,
}

impl Plugin for SkillsPlugin {
    fn info() -> PluginInfo {
        PluginInfo {
            id: ID,
            name: "Skills",
            about: "Every skill your AI tools have, sorted, and linked to your profiles.",
        }
    }

    fn new(ctx: PluginContext, _cx: &mut Context<Self>) -> Self {
        Self {
            vault: Vault::open(&ctx.vault).ok().map(|v| v.with_agent("app")),
            cache: ctx.cache,
            memory: SkillMemory::default(),
            inside: None,
            all: Vec::new(),
            ready: false,
            reading: false,
            trouble: None,
            read_at: None,
            profiles: Vec::new(),
            shelf: None,
            find: None,
            words: String::new(),
            found: Vec::new(),
            open: None,
            by_itself: false,
            menu: None,
            naming: None,
            rows: Rc::default(),
            list: UniformListScrollHandle::new(),
            body: ScrollHandle::new(),
            link_at: Rc::default(),
            group_at: Rc::default(),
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
        if self.find.is_none() {
            let made = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(SharedString::from("What do you need help with?"))
            });
            cx.subscribe_in(&made, window, |this, input, ev, window, cx| match ev {
                InputEvent::Change => {
                    let words = input.read(cx).value().trim().to_string();
                    this.look_for(words, cx);
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(first) = this.rows.first().map(|r| r.name.clone()) {
                        this.open(&first, window, cx);
                    }
                }
                _ => cx.notify(),
            })
            .detach();
            self.find = Some(made);
        }
        Top {
            beside: (!self.all.is_empty()).then(|| skill_count(self.all.len(), pal)),
            end: self.find.as_ref().map(|f| skill_find(f, pal, window)),
        }
    }

    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.read_again(cx);
        let pal = theme::palette(cx);
        if let Some(t) = &self.trouble {
            return skill_none(t.clone(), pal);
        }
        if !self.ready {
            return skill_none("Looking through your tools' folders.", pal);
        }
        if self.all.is_empty() {
            return skill_none(
                "No skills yet. They show up here once one of your AI tools has some, such as in .claude\\skills or .agents\\skills in your user folder.",
                pal,
            );
        }
        let width = theme::layout_width(window) - theme::PAGE_EDGE_PX * 2.0;
        if self.open.is_none()
            && room_for(width).beside
            && let Some(first) = self.rows.first().map(|r| r.name.clone())
        {
            self.open(&first, window, cx);
            self.by_itself = true;
        } else if self.by_itself && !room_for(width).beside && self.unsaved(cx).is_none() {
            self.open = None;
            self.by_itself = false;
            self.lay_out(cx);
        }
        let open = self.open.as_ref().and_then(|o| {
            let skill = self.all.iter().find(|s| s.name == o.name)?.clone();
            Some(OpenSkill {
                linked: skill
                    .profiles
                    .iter()
                    .map(|p| (p.clone(), self.profile_title(p)))
                    .collect(),
                news: self.memory.news(&skill.name).map(|n| match n {
                    SkillNews::New => "New since you last looked",
                    SkillNews::Changed => "Changed since you last looked",
                }),
                inside: (self.inside.as_ref())
                    .filter(|(name, _)| *name == skill.name)
                    .map(|(_, i)| (i.words(), i.unusual())),
                skill,
                body: o.body.clone(),
                more: o.more,
                note: o.note.clone(),
                link_at: self.link_at.clone(),
                group_at: self.group_at.clone(),
                scroll: self.body.clone(),
            })
        });
        let on: SkillHandler = Rc::new(listener(cx, |this, e: &SkillEvent, w, cx| {
            this.does(e, w, cx)
        }));
        SkillShelf {
            palette: pal,
            shelves: self.shelves(),
            now: self.shelf(),
            rows: self.rows.clone(),
            none: match (self.words.is_empty(), self.shelf()) {
                (false, _) => "No skill has those words. Try fewer.".into(),
                (_, Shelf::Linked) => {
                    "None yet. Open a skill and link it to a profile: every agent that loads the profile is told about it.".into()
                }
                _ => "Nothing here.".into(),
            },
            open,
            list: self.list.clone(),
            shelf_at: self.shelf_at.clone(),
            width_px: width,
            on,
        }
        .into_any_element()
    }

    fn over(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pal = theme::palette(cx);
        if let Some(input) = &self.naming {
            let shut = listener(cx, |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                this.close_over(cx)
            });
            return Some(name_panel(pal, input, shut, window));
        }
        let (at, items): (Anchor, Vec<MenuItem>) = match self.menu.as_ref()? {
            Menu::Link(all) => (
                self.link_at.clone(),
                all.iter()
                    .map(|(_, t)| MenuItem::new(assets::PROFILES, t.clone()))
                    .collect(),
            ),
            Menu::Group(all) => (
                self.group_at.clone(),
                all.iter()
                    .map(|m| match m {
                        Move::To(g) => g.clone().into(),
                        Move::New => MenuItem::new(assets::PLUS, "New group").apart(),
                        Move::Own => MenuItem::new(assets::BACK, "Let Inline sort it"),
                    })
                    .collect(),
            ),
            Menu::Shelf(all) => (
                self.shelf_at.clone(),
                all.iter().map(|s| s.title().into()).collect(),
            ),
        };
        let pick: IndexHandler =
            Rc::new(listener(cx, |this, i: &usize, w, cx| this.pick(*i, w, cx)));
        let menu = ActionMenu::new("skill-menu", pal, items).on_select(pick);
        let placed = float_at(
            "skill-menu-float",
            at.get(),
            FloatAlign::Left,
            menu.into_any_element(),
            window,
            cx,
        );
        Some(dismiss_layer(
            "skill-menu-layer",
            placed,
            listener(cx, |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                this.close_over(cx)
            }),
        ))
    }

    fn close_over(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        self.naming = None;
        cx.notify();
    }

    fn key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        // A narrow page goes back to its list.
        if key == "escape" && self.open.is_some() {
            self.open = None;
            self.lay_out(cx);
            return true;
        }
        false
    }

    fn unsaved(&self, cx: &gpui::App) -> Option<String> {
        let o = self.open.as_ref()?;
        let s = self.all.iter().find(|s| s.name == o.name)?;
        (o.note.read(cx).value().trim() != s.note)
            .then(|| format!("What you wrote about {} isn't saved.", o.name))
    }
}

/// A `SKILL.md` as the page shows it: not all of a very long one.
fn as_shown(body: &str) -> (String, bool) {
    let Some((cut, _)) = body.char_indices().nth(BODY_CHARS) else {
        return (body.to_string(), false);
    };
    let end = body[..cut].rfind("\n\n").unwrap_or(cut);
    (body[..end].to_string(), true)
}

impl SkillsPlugin {
    /// Looks again when something in the vault changed. It takes a moment, so what's there
    /// stays until it's done.
    fn read_again(&mut self, cx: &mut Context<Self>) {
        let generation = cx
            .try_global::<VaultGeneration>()
            .copied()
            .unwrap_or_default()
            .0;
        if self.reading || self.read_at == Some(generation) {
            return;
        }
        let Some(vault) = self.vault.clone() else {
            self.trouble = Some("Inline couldn't open its folder.".into());
            return;
        };
        self.read_at = Some(generation);
        self.reading = true;
        let cache = self.cache.clone();
        let work = move || {
            let profiles = vault
                .profile_names()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|n| {
                    let p = vault.load(&n).ok()?;
                    Some((n, p.title()))
                })
                .collect();
            let all = vault.skills().map_err(|e| e.to_string());
            let memory = (all.as_ref().ok()).map(|all| remember(&cache, |m| m.look(all)).1);
            (all, profiles, memory)
        };
        background(cx, work, |this, (all, profiles, memory), cx| {
            this.reading = false;
            this.ready = true;
            this.profiles = profiles;
            this.memory = memory.unwrap_or_default();
            match all {
                Ok(all) => {
                    this.trouble = None;
                    this.all = all;
                    let there = |n: &str| this.all.iter().any(|s| s.name == n);
                    if this.open.as_ref().is_some_and(|o| !there(&o.name)) {
                        this.open = None;
                    }
                }
                Err(e) => this.trouble = Some(e),
            }
            this.lay_out(cx);
        });
    }

    fn profile_title(&self, name: &str) -> String {
        let found = self.profiles.iter().find(|(n, _)| n == name);
        found.map_or_else(|| name.to_string(), |(_, t)| t.clone())
    }

    /// The groups with something in them: Inline's in their order, then yours.
    fn groups(&self) -> Vec<String> {
        let has = |g: &str| self.all.iter().any(|s| s.group == g);
        let mut out: Vec<String> = SKILL_GROUPS
            .iter()
            .filter(|g| has(g))
            .map(|g| g.to_string())
            .collect();
        let mut yours: Vec<String> = Vec::new();
        for s in &self.all {
            if s.group != UNSORTED && !out.contains(&s.group) && !yours.contains(&s.group) {
                yours.push(s.group.clone());
            }
        }
        yours.sort_by_key(|g| g.to_lowercase());
        out.extend(yours);
        if has(UNSORTED) {
            out.push(UNSORTED.into());
        }
        out
    }

    /// What can be shown, each with how many it has of what's looked for.
    fn shelves(&self) -> Vec<(Shelf, usize)> {
        let mut out = vec![Shelf::Linked, Shelf::All];
        if self.memory.any_news() {
            out.insert(0, Shelf::News);
        }
        out.extend(self.groups().into_iter().map(Shelf::Group));
        out.into_iter()
            .map(|s| {
                let n = self
                    .found
                    .iter()
                    .filter(|i| self.on_shelf(&s, &self.all[**i]))
                    .count();
                (s, n)
            })
            .collect()
    }

    fn on_shelf(&self, shelf: &Shelf, s: &Skill) -> bool {
        match shelf {
            Shelf::News => self.memory.news(&s.name).is_some(),
            shelf => shelf.holds(s),
        }
    }

    /// What's showing: what you chose, else the ones you linked, else the first group.
    fn shelf(&self) -> Shelf {
        if let Some(s) = &self.shelf
            && (*s != Shelf::News || self.memory.any_news())
        {
            return s.clone();
        }
        if self.all.iter().any(|s| !s.profiles.is_empty()) {
            return Shelf::Linked;
        }
        self.groups()
            .into_iter()
            .next()
            .map_or(Shelf::All, Shelf::Group)
    }

    /// Makes the list again: the best answers first when something's looked for.
    fn lay_out(&mut self, cx: &mut Context<Self>) {
        let shelf = self.shelf();
        self.found = find_skills(&self.all, &self.words);
        let open = self.open.as_ref().map(|o| o.name.as_str());
        self.rows = Rc::new(
            self.found
                .iter()
                .map(|i| &self.all[*i])
                .filter(|s| self.on_shelf(&shelf, s))
                .map(|s| {
                    let titles: Vec<String> =
                        s.profiles.iter().map(|p| self.profile_title(p)).collect();
                    let says = match s.note.is_empty() {
                        true => inline_core::first_sentence(&s.says).unwrap_or_default(),
                        false => s.note.clone(),
                    };
                    SkillRow {
                        open: open == Some(s.name.as_str()),
                        name: s.name.clone(),
                        says,
                        linked: titles.join(", "),
                        news: self.memory.news(&s.name).map(|n| match n {
                            SkillNews::New => "New",
                            SkillNews::Changed => "Changed",
                        }),
                    }
                })
                .collect(),
        );
        cx.notify();
    }

    fn look_for(&mut self, words: String, cx: &mut Context<Self>) {
        if words == self.words {
            return;
        }
        // Something to look for is looked for everywhere, until you pick a group again.
        if self.words.is_empty() && !words.is_empty() {
            self.shelf = Some(Shelf::All);
        }
        self.keep_note(cx);
        // Beside the list, the best answer opens by itself.
        self.open = None;
        self.words = words;
        self.list.scroll_to_item(0, gpui::ScrollStrategy::Top);
        self.lay_out(cx);
    }

    fn open(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_note(cx);
        let Some(s) = self.all.iter().find(|s| s.name == name) else {
            return;
        };
        let (body, more) = match s.body() {
            Ok(b) => as_shown(&b),
            Err(e) => (e.to_string(), false),
        };
        let was = s.note.clone();
        let counted = s.clone();
        background(
            cx,
            move || (counted.name.clone(), counted.inside()),
            |this, inside, cx| {
                this.inside = Some(inside);
                cx.notify();
            },
        );
        let note = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(SharedString::from("In your words, for agents"))
                .default_value(was)
        });
        cx.subscribe_in(&note, window, |this, _, ev, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.keep_note(cx);
            }
        })
        .detach();
        self.open = Some(Open {
            name: name.to_string(),
            body,
            more,
            note,
        });
        self.body.set_offset(gpui::Point::default());
        self.lay_out(cx);
    }

    /// Saves what you wrote about the open one, when it's something new.
    fn keep_note(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let (name, typed) = (o.name.clone(), o.note.read(cx).value().trim().to_string());
        let was = self.all.iter().find(|s| s.name == name).map(|s| &s.note);
        if was.is_some_and(|w| *w != typed) {
            let edit = SkillEdit {
                note: Some(typed),
                ..SkillEdit::default()
            };
            self.change(&name, &edit, None, cx);
        }
    }

    fn change(
        &mut self,
        name: &str,
        edit: &SkillEdit,
        said: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(vault) = &self.vault else {
            return;
        };
        match vault.edit_skills(&[name.to_string()], edit) {
            Ok(op) => {
                // Only this one is read again: the rest is as it was.
                if let (Ok(now), Some(s)) = (
                    vault.skill(name),
                    self.all.iter_mut().find(|s| s.name == name),
                ) {
                    *s = now;
                }
                if let Some(said) = said {
                    say(said, Some(op), cx);
                }
            }
            Err(e) => say(e.to_string(), None, cx),
        }
        self.lay_out(cx);
    }

    fn does(&mut self, e: &SkillEvent, window: &mut Window, cx: &mut Context<Self>) {
        let now = self
            .open
            .as_ref()
            .and_then(|o| self.all.iter().find(|s| s.name == o.name))
            .cloned();
        match (e, now) {
            (SkillEvent::Show(s), _) => {
                self.show(s.clone(), cx);
            }
            (SkillEvent::Open(name), _) => {
                self.open(&name.clone(), window, cx);
                self.by_itself = false;
            }
            (SkillEvent::ShelfMenu, _) => {
                let all = self.shelves().into_iter().map(|(s, _)| s).collect();
                self.menu = Some(Menu::Shelf(all));
            }
            (SkillEvent::Seen(one), _) => {
                self.memory = remember(&self.cache, |m| m.seen(one.as_deref())).1;
                if one.is_none() {
                    self.shelf = None;
                    self.open = None;
                }
                self.lay_out(cx);
            }
            (_, None) => {}
            (SkillEvent::Close, _) => {
                self.keep_note(cx);
                self.open = None;
                self.lay_out(cx);
            }
            (SkillEvent::Copy, Some(s)) => {
                if allowed(cx).clipboard {
                    let words = format!("Use the skill {}: {}", s.name, s.file().display());
                    cx.write_to_clipboard(ClipboardItem::new_string(words));
                }
                say("Copied. Paste it to an agent.".into(), None, cx);
            }
            (SkillEvent::OpenFile, Some(s)) => {
                if allowed(cx).file_picker
                    && let Err(e) = crate::platform::open_in_external_editor(&s.file())
                {
                    say(e, None, cx);
                }
            }
            (SkillEvent::Profile(p), _) => open_place(format!("profile:{p}"), cx),
            (SkillEvent::Unlink(p), Some(s)) => {
                let edit = SkillEdit {
                    unlink: vec![p.clone()],
                    ..SkillEdit::default()
                };
                let said = format!("{} isn't in {} any more.", s.name, self.profile_title(p));
                self.change(&s.name, &edit, Some(said), cx);
            }
            (SkillEvent::LinkMenu, Some(s)) => {
                let left: Vec<_> = self
                    .profiles
                    .iter()
                    .filter(|(n, _)| !s.profiles.contains(n))
                    .cloned()
                    .collect();
                self.menu = (!left.is_empty()).then_some(Menu::Link(left));
            }
            (SkillEvent::GroupMenu, Some(s)) => {
                let mut all: Vec<Move> = self
                    .groups()
                    .into_iter()
                    .filter(|g| *g != s.group && g != UNSORTED)
                    .map(Move::To)
                    .collect();
                all.push(Move::New);
                if s.sorted {
                    all.push(Move::Own);
                }
                self.menu = Some(Menu::Group(all));
            }
        }
        cx.notify();
    }

    fn show(&mut self, shelf: Shelf, cx: &mut Context<Self>) {
        self.keep_note(cx);
        self.shelf = Some(shelf);
        self.list.scroll_to_item(0, gpui::ScrollStrategy::Top);
        // The first of what's shown opens by itself where there's room for it.
        self.open = None;
        self.lay_out(cx);
    }

    fn pick(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let menu = self.menu.take();
        let name = self.open.as_ref().map(|o| o.name.clone());
        match (menu, name) {
            (Some(Menu::Shelf(all)), _) => {
                if let Some(s) = all.get(i) {
                    self.show(s.clone(), cx);
                }
            }
            (Some(Menu::Link(all)), Some(name)) => {
                if let Some((p, title)) = all.get(i) {
                    let edit = SkillEdit {
                        link: vec![p.clone()],
                        ..SkillEdit::default()
                    };
                    let said = format!("Agents that load {title} are told about {name} now.");
                    self.change(&name, &edit, Some(said), cx);
                }
            }
            (Some(Menu::Group(all)), Some(name)) => match all.get(i) {
                Some(Move::To(g)) => self.move_to(&name, g.clone(), cx),
                Some(Move::Own) => self.move_to(&name, String::new(), cx),
                Some(Move::New) => self.name_group(window, cx),
                None => {}
            },
            _ => {}
        }
        cx.notify();
    }

    fn move_to(&mut self, name: &str, group: String, cx: &mut Context<Self>) {
        let edit = SkillEdit {
            group: Some(group),
            ..SkillEdit::default()
        };
        self.change(name, &edit, None, cx);
        // Said after, with the group it's in now: Inline's own choice may be any.
        if let Some(s) = self.all.iter().find(|s| s.name == name) {
            say(format!("{name} is in {} now.", s.group), None, cx);
        }
    }

    fn name_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            let s = InputState::new(window, cx).placeholder(SharedString::from("Name the group"));
            s.focus(window, cx);
            s
        });
        cx.subscribe_in(&input, window, |this, input, ev, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                let group = input.read(cx).value().trim().to_string();
                let name = this.open.as_ref().map(|o| o.name.clone());
                if let (false, Some(name)) = (group.is_empty(), name) {
                    this.move_to(&name, group, cx);
                }
                this.close_over(cx);
            }
        })
        .detach();
        self.naming = Some(input);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_file_is_shown_up_to_the_end_of_a_part() {
        assert_eq!(as_shown("Short."), ("Short.".into(), false));
        let long = format!("{}\n\n{}", "a".repeat(5000), "b".repeat(5000));
        let (shown, more) = as_shown(&long);
        assert!(more && shown.len() == 5000);
    }
}
