//! The shell: tabs, the sidebar, Go to anything, and getting from one place
//! to another.
//!
//! Pages still open themselves by setting `active_page`. Before each frame `sync_tabs` reads
//! where the window is and records it, so every link, button and list keeps tabs and Back
//! right without knowing about them.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, Pixels, Point, ScrollHandle, Styled,
    Window, point,
};
use inline_core::{NoteFilter, Target};

use super::actions::{Act, acts_for};
use super::places::Named;
use super::{ActivePage, MainWindow};
use crate::assets;
use crate::components::page_list::{ListGroup, ListRow, PageList};
use crate::components::side_motion::Landing;
use crate::components::sidebar;
use crate::components::{
    ActionMenu, GoHandler, GoMenuHandler, GoPanel, GoPanelRow, Head, How, Lead, Make, MenuItem,
    MenuTitle, SideGroup, SideRow, Sidebar, TitleBar, TitleBarTab, dismiss_layer, menu_at,
};
use crate::settings::AppSettings;
use crate::side;
use crate::tabs::{Address, Kind, ProfileView, Tabs};
use crate::theme;
use crate::window_keys::{self, WindowKey};

/// How many rows Go to anything shows.
const FOUND: usize = 40;
/// How many notes the list beside the page shows before it points at all of them.
const LISTED: usize = 60;

pub(super) struct ShellUi {
    pub tabs: Tabs,
    /// Where each kind was last, so its sidebar button goes back there.
    last: HashMap<Kind, Address>,
    menu: Option<(MenuFor, Point<Pixels>)>,
    /// The notes beside the page, kept until a note changes.
    notes: Option<Vec<ListGroup>>,
    /// What Go to anything picks opens in a new tab (`+` and Ctrl+T).
    new_tab: bool,
    found: Vec<Found>,
    found_scroll: ScrollHandle,
    /// What's being moved in the sidebar, and what's still sliding.
    pub side: sidebar::SideMoves,
    /// The sidebar shows what's hidden, faint, until Done.
    finding_hidden: bool,
    /// The categories you made.
    pub own: super::categories::Categories,
}

/// The library: what belongs to no one place.
pub(super) const LIBRARY: [Address; 7] = [
    Address::Messages,
    Address::Notes,
    Address::Saved,
    Address::Boards,
    Address::Spellbook,
    Address::Tools,
    Address::History,
];

impl ShellUi {
    pub fn new(settings: &AppSettings) -> Self {
        Self {
            tabs: Tabs::restore(&settings.tabs, settings.tab),
            last: HashMap::new(),
            menu: None,
            notes: None,
            new_tab: false,
            found: Vec::new(),
            found_scroll: ScrollHandle::new(),
            side: Default::default(),
            finding_hidden: false,
            own: Default::default(),
        }
    }

    /// Where this kind was last.
    pub fn last(&self, kind: Kind) -> Option<&Address> {
        self.last.get(&kind)
    }

    /// A note changed, so the list beside the page is read again when it's next drawn.
    pub fn notes_changed(&mut self) {
        self.notes = None;
        self.own.notes_changed();
    }
}

#[derive(Debug, Clone)]
pub(super) enum MenuFor {
    Tab(usize),
    Place(Address),
    /// A row or a heading of the sidebar, by its key, or the sidebar's empty part.
    Side(Option<String>),
    /// A saved thing or a reference, by its id.
    Item(String),
    /// Which board to put this item on.
    Boards(String),
    /// Which of your categories to put this place in.
    Categories(Address),
    /// What to add to one of your categories, by its key.
    AddTo(String),
    /// What this place is tied to: a project's profiles, a profile's projects, or where a
    /// board belongs.
    Links(Address),
    /// The profiles of the project being made or edited, which are kept when it's saved.
    EditorProfiles,
    /// A word in the Spellbook, by its id.
    Spell(String),
    /// One of the open word's pictures, by its place among them.
    SpellPicture(usize),
}

/// What a right-click offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuPick {
    OpenInTab,
    Pin(bool),
    Close,
    CloseOthers,
    OnBoard,
    /// The board at this place in the list of boards.
    Board(usize),
    NewBoard,
    Rename,
    /// Share a board with agents (true) or make it private.
    Share(bool),
    Remove,
    Delete,
    /// Bookmark a place (true) or take its bookmark off.
    Bookmark(bool),
    /// Take a row or a group out of the sidebar.
    Hide,
    ShowHidden,
    /// Show the sidebar's names (true) or hide them.
    Names(bool),
    /// Put the sidebar back in the order it came in.
    FirstOrder,
    CopyPicture,
    /// Open a picture on the board Drawings with the pen ready.
    DrawOn,
    /// Change a word in the Spellbook.
    Edit,
    /// A word with what it does.
    CopyWhole,
    /// Start a new word in the Spellbook with this picture.
    InSpellbook,
    /// Make this the picture a word is shown by.
    ShowFirst,
    ShowInFolder,
    /// Put it in a category of your own.
    PutInCategory,
    /// The category at this place in the list of them.
    Category(usize),
    NewCategory,
    /// Choose what it's tied to.
    Links,
    /// The one at this place in the list of what it can be tied to.
    Link(usize),
    Make(Make),
    /// Something that's in Inline already.
    Find,
}

/// How many boards "Put on a board" lists, most recently changed first.
const MENU_BOARDS: usize = 8;

/// Something Go to anything found.
#[derive(Debug, Clone)]
struct Found {
    row: GoPanelRow,
    to: GoTo,
}

#[derive(Debug, Clone)]
enum GoTo {
    Place(Address),
    /// Make a new one, with this name if one was typed.
    Make(Make, String),
    /// A rule, reference or memory, on its profile's page.
    Item(String, String),
    /// A saved website or picture.
    Saved(String),
    /// Something to do, or a setting.
    Do(Act),
}

/// What's typed, split into where to look and what for.
fn look_in(query: &str) -> (Option<Kind>, &str) {
    let q = query.trim();
    for (keys, kind) in [
        ("!p", Kind::Profiles),
        ("!b", Kind::Boards),
        ("!n", Kind::Notes),
        ("!s", Kind::Saved),
        ("!t", Kind::Tools),
    ] {
        if let Some(rest) = q.strip_prefix(keys)
            && (rest.is_empty() || rest.starts_with(' '))
        {
            return (Some(kind), rest.trim());
        }
    }
    (None, q)
}

/// How well a name answers what's typed: 0 starts with it, 1 has a word that does, 2 has it
/// somewhere, None not at all.
pub(super) fn name_match(name: &str, query: &str) -> Option<u8> {
    let (name, query) = (name.to_lowercase(), query.to_lowercase());
    if name.starts_with(&query) {
        Some(0)
    } else if name.split_whitespace().any(|w| w.starts_with(&query)) {
        Some(1)
    } else {
        // A letter or two is inside almost every name, so that says nothing.
        (query.len() > 2 && query.split_whitespace().all(|w| name.contains(w))).then_some(2)
    }
}

/// A sidebar key, with where it goes, its name and its picture. A heading has only its key.
pub(super) type SidePlace = (String, Option<(Address, String, Lead)>);

impl MainWindow {
    // ---- Where the window is -------------------------------------------------------------

    /// The page showing, as an address. None for one that's not a place, such as a project
    /// being added.
    pub(super) fn address(&self) -> Option<Address> {
        let profile = |v| Address::Profile(self.page.profile_name.clone(), v);
        Some(match &self.active_page {
            ActivePage::Home => Address::Home,
            ActivePage::Profile => profile(ProfileView::Guide),
            ActivePage::Gallery => profile(ProfileView::References),
            ActivePage::Workflows => profile(ProfileView::Workflows),
            ActivePage::ProfileBoards => profile(ProfileView::Boards),
            ActivePage::AgentView => profile(ProfileView::Agent),
            ActivePage::Plugin(id) => Address::Plugin(id.clone()),
            ActivePage::Tool => Address::Tool(self.tools.open.clone()?),
            ActivePage::Tools => Address::Tools,
            ActivePage::History => Address::History,
            ActivePage::Spellbook => Address::Spellbook,
            // One you're adding isn't a place yet.
            ActivePage::Spell(id) if id.is_empty() => return None,
            ActivePage::Spell(id) => Address::Spell(id.clone()),
            ActivePage::Projects => Address::Projects,
            ActivePage::Profiles => Address::Profiles,
            ActivePage::Project(n) => Address::Project(n.clone(), false),
            ActivePage::ProjectAgent(n) => Address::Project(n.clone(), true),
            ActivePage::Request(id) => Address::Request(id.clone()),
            ActivePage::Notes => Address::Notes,
            ActivePage::Messages(Some(a)) => Address::Agent(a.clone()),
            ActivePage::Messages(None) => Address::Messages,
            ActivePage::Note(id) => Address::Note(id.clone()),
            ActivePage::Saved => Address::Saved,
            ActivePage::Recording(name) => Address::Recording(name.clone()),
            ActivePage::Boards => Address::Boards,
            ActivePage::Board(slug) => Address::Board(slug.clone()),
            ActivePage::NewProject => return None,
        })
    }

    /// The kind of thing showing, for the sidebar and the list.
    pub(super) fn kind(&self) -> Kind {
        self.address().map_or(Kind::Projects, |a| a.kind())
    }

    /// What the page showing is called.
    pub(super) fn page_name(&self) -> String {
        self.address()
            .map(|a| self.title_of(&a))
            .unwrap_or_default()
    }

    /// What a tab at this address is called.
    pub(super) fn title_of(&self, address: &Address) -> String {
        let found = match address {
            Address::Note(id) => self
                .notes
                .page
                .as_ref()
                .filter(|p| p.id == *id)
                .map(|p| p.title.clone())
                .or_else(|| {
                    self.vault
                        .find_note(&format!("id:{id}"))
                        .ok()
                        .map(|n| n.title())
                }),
            Address::Profile(name, _) => self
                .page
                .switcher
                .iter()
                .find(|e| e.name == *name)
                .map(|e| e.title.clone()),
            Address::Project(name, _) => self
                .projects_cache
                .iter()
                .find(|p| p.name == *name)
                .map(|p| p.title()),
            Address::Request(id) => self
                .request
                .as_ref()
                .filter(|r| r.id == *id)
                .map(|r| r.title.clone()),
            Address::Tool(_) | Address::Plugin(_) => self
                .tool_places()
                .into_iter()
                .find(|(a, _)| a == address)
                .map(|(_, name)| name),
            Address::Board(slug) => self
                .boards
                .list
                .iter()
                .find(|b| b.slug == *slug)
                .map(|b| b.title.clone()),
            Address::Conversation(t) => Some(self.conversation_title(t)),
            Address::Agent(a) => Some(a.clone()),
            Address::Recording(name) => Some(name.clone()),
            Address::Spell(id) => self.spell_word(id),
            _ => None,
        };
        found
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| match address {
                Address::Note(_) => "Note".into(),
                Address::Request(_) => "Request".into(),
                Address::Profile(n, _) | Address::Project(n, _) => n.clone(),
                Address::Tool(n) | Address::Plugin(n) => n.clone(),
                Address::Board(_) => "Board".into(),
                a => a.kind().label().into(),
            })
    }

    /// Every tool that can be opened: kept ones, then Inline's own with a page.
    pub(super) fn tool_places(&self) -> Vec<(Address, String)> {
        let mut out: Vec<(Address, String)> = self
            .tools
            .tools()
            .into_iter()
            .map(|p| (Address::Tool(p.id.clone()), p.name.clone()))
            .collect();
        out.extend(
            self.tier2
                .iter()
                .map(|r| r.info())
                .filter(|i| {
                    !self.settings.plugins_off.iter().any(|o| o == i.id)
                        && !crate::tier2::NO_PAGE.contains(&i.id)
                        // Knock has a place of its own.
                        && i.id != crate::first_party::knock_tab::ID
                })
                .map(|i| (Address::Plugin(i.id.into()), i.name.to_string())),
        );
        out.extend(
            self.home
                .plugins
                .iter()
                .filter(|p| !self.tier2.iter().any(|r| r.info().id == p.id))
                .filter_map(|p| {
                    p.tab.as_ref()?;
                    Some((Address::Plugin(p.id.clone()), p.name.clone()))
                }),
        );
        out
    }

    /// Records where the window is in the open tab, and keeps the tabs for next time.
    pub(super) fn sync_tabs(&mut self) {
        let Some(here) = self.address() else {
            return;
        };
        let title = self.title_of(&here);
        let moved = self.shell.tabs.visit(here.clone());
        self.shell.last.insert(here.kind(), here);
        if self.shell.tabs.set_title(title) || moved {
            self.keep_tabs();
        }
    }

    pub(super) fn keep_tabs(&mut self) {
        self.settings.tabs = self.shell.tabs.keep();
        self.settings.tab = self.shell.tabs.current();
        // Only the shell's own lines: what a launch flag changed stays out of the file.
        if let Err(e) = self.settings.save_shell(&self.settings_path) {
            eprintln!("Inline couldn't keep the open tabs: {e}");
        }
    }

    // ---- Going somewhere -----------------------------------------------------------------

    /// Whether this page can be left. An open edit is saved first, and one that can't be
    /// saved, or a form with no safe default, keeps you here and says so.
    pub(super) fn ready_to_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.block_for_project_editor(cx) {
            return false;
        }
        // A note's writing saves itself; leaving saves what's still waiting.
        // What can't be saved stays in front of you, with the reason.
        self.save_note_body(cx);
        if self.note_body_waiting() {
            if let Some(b) = &self.notes.body {
                b.input.update(cx, |s, cx| s.focus(window, cx));
            }
            return false;
        }
        if !self.keep_changed_word(cx) {
            return false;
        }
        if self.edit_target.is_some() {
            self.save_edit(window, cx);
            if self.edit_target.is_some() {
                // Never a click that does nothing: say what's in the way.
                let said = self.edit_error.clone().unwrap_or_else(|| {
                    "What you're editing changed somewhere else. Save or cancel it first.".into()
                });
                self.push_toast(said, None, None, cx);
                return false;
            }
        }
        let unsaved = if self.gallery.add_image.is_some() {
            Some("Save or cancel the photo first.")
        } else if self.workflows.has_draft() {
            Some("Save or cancel the workflow first.")
        } else {
            None
        };
        if let Some(said) = unsaved {
            self.push_toast(said.into(), None, None, cx);
        }
        unsaved.is_none()
    }

    /// A hotkey that brings Inline up on one of its pages.
    pub fn hotkey_page(
        &mut self,
        slot: crate::hotkey_tray::HotkeySlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::hotkey_tray::HotkeySlot;
        match slot {
            HotkeySlot::Find => self.open_go("", false, window, cx),
            HotkeySlot::Knock => self.go_to(&Address::Messages, How::Here, window, cx),
            HotkeySlot::Clipboard => {
                let at = Address::Plugin(crate::first_party::clipboard_view::ID.into());
                self.go_to(&at, How::Here, window, cx);
            }
            HotkeySlot::Ghost => {
                let at = Address::Plugin(crate::first_party::ghost::ID.into());
                self.go_to(&at, How::Here, window, cx);
            }
            HotkeySlot::Inbox => {
                self.close_floats();
                self.inbox_open = true;
                cx.notify();
            }
            _ => {}
        }
    }

    pub(super) fn go_to(
        &mut self,
        address: &Address,
        how: How,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keyboard_focus = false;
        self.close_floats();
        if *address == Address::Settings {
            self.open_settings(cx);
            return;
        }
        self.close_settings(cx);
        self.sync_tabs();
        if how == How::Behind {
            let title = self.title_of(address);
            self.shell.tabs.open(address.clone(), &title, false);
            self.keep_tabs();
            cx.notify();
            return;
        }
        if self.address().as_ref() == Some(address) {
            // Picked again: Delete means it, not something in it.
            if let Address::Board(slug) = address {
                self.pick_board_again(slug, cx);
            }
            self.focus_handle.focus(window);
            cx.notify();
            return;
        }
        if !self.ready_to_leave(window, cx) {
            return;
        }
        if how == How::NewTab {
            let title = self.title_of(address);
            self.shell.tabs.open(address.clone(), &title, true);
            self.show_tab(window, cx);
        } else {
            self.open_address(address, window, cx);
        }
        self.focus_handle.focus(window);
    }

    /// Something dragged from the sidebar onto the tabs opens in one of its own there.
    fn place_in_tab(&mut self, key: &str, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(address) = crate::components::sidebar::place_of(key) else {
            return;
        };
        self.keyboard_focus = false;
        self.close_floats();
        self.close_settings(cx);
        self.sync_tabs();
        if !self.ready_to_leave(window, cx) {
            return;
        }
        let title = self.title_of(&address);
        self.shell.tabs.open_at(address, &title, at);
        self.show_tab(window, cx);
        self.focus_handle.focus(window);
    }

    /// Loads the tab in front. One whose place is gone goes back to where it was before.
    pub(super) fn show_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Pages that are gone leave their tabs with one message for all of them, instead
        // of one in each page's own words (a gone note used to say nothing).
        let mut gone = 0;
        loop {
            let here = self.shell.tabs.here().clone();
            let toasts = self.toasts.len();
            if self.address().as_ref() == Some(&here) || self.open_address(&here, window, cx) {
                break;
            }
            self.toasts.truncate(toasts);
            self.shell.tabs.forget(&here);
            gone += 1;
        }
        if gone > 0 {
            let what = if gone == 1 {
                "A page you had open isn't there any more.".to_string()
            } else {
                format!("{gone} pages you had open aren't there any more.")
            };
            self.push_toast(what, None, None, cx);
        }
        self.keep_tabs();
        cx.notify();
    }

    /// Opens a page, and says whether it's there to open.
    pub(super) fn open_address(
        &mut self,
        address: &Address,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match address {
            Address::Home => self.go_home(cx),
            Address::Notes => self.open_notes_tab(None, cx),
            Address::Messages => self.open_messages(None, window, cx),
            Address::Conversation(t) => {
                if self.messages.convs.is_empty() {
                    self.refresh_activity(cx);
                }
                let agent = self.agent_of_thread(t);
                self.open_messages(agent, window, cx)
            }
            Address::Agent(a) => self.open_messages(Some(a.clone()), window, cx),
            Address::Note(id) => {
                self.open_note(id, window, cx);
                return self.active_page == ActivePage::Note(id.clone());
            }
            Address::Saved => {
                self.open_saved_tab(None, cx);
                self.scroll_handle.set_offset(Point::default());
            }
            Address::Recording(name) => return self.open_recording(name, window, cx),
            Address::Boards => {
                self.leave_page_state();
                self.refresh_board_list();
                // With the list beside it, Boards opens the board you were last on; the
                // list is how you get to the others.
                if Self::page_list_fits(window)
                    && let Some(slug) = self.last_board()
                {
                    return self.open_board(&slug, window, cx);
                }
                self.active_page = ActivePage::Boards;
                cx.notify();
            }
            Address::Board(slug) => return self.open_board(slug, window, cx),
            Address::Profile(name, view) => {
                if name != "main" && !self.profiles_cache.iter().any(|p| p.name == *name) {
                    self.push_toast("That profile isn't there any more.".into(), None, None, cx);
                    return false;
                }
                if self.page.profile_name != *name || self.kind() != Kind::Profiles {
                    self.navigate_to(name, cx);
                }
                match view {
                    ProfileView::Guide => self.active_page = ActivePage::Profile,
                    ProfileView::References => self.open_gallery(cx),
                    ProfileView::Workflows => self.open_workflows(cx),
                    ProfileView::Boards => self.open_profile_boards(cx),
                    ProfileView::Agent => self.active_page = ActivePage::AgentView,
                }
                self.scroll_handle.set_offset(Point::default());
                cx.notify();
            }
            Address::Projects => {
                self.leave_page_state();
                self.active_page = ActivePage::Projects;
                cx.notify();
            }
            Address::Profiles => {
                self.leave_page_state();
                self.active_page = ActivePage::Profiles;
                cx.notify();
            }
            Address::Project(name, agent) => {
                self.open_project(name, cx);
                if self.active_page != ActivePage::Project(name.clone()) {
                    return false;
                }
                if *agent {
                    self.active_page = ActivePage::ProjectAgent(name.clone());
                }
            }
            Address::Request(id) => {
                self.open_request(id, window, cx);
                return self.active_page == ActivePage::Request(id.clone());
            }
            Address::Tools => {
                self.leave_page_state();
                self.active_page = ActivePage::Tools;
                cx.notify();
            }
            Address::Spellbook => {
                self.leave_page_state();
                self.open_spellbook(window, cx);
            }
            Address::Spell(id) => {
                self.leave_page_state();
                return self.open_spell(id, cx);
            }
            Address::History => {
                self.leave_page_state();
                self.active_page = ActivePage::History;
                self.read_history(cx);
                self.scroll_handle.set_offset(Point::default());
                cx.notify();
            }
            // Knock's old tab: what Knock's bar knows is on the Knock page now.
            Address::Plugin(id) if id == crate::first_party::knock_tab::ID => {
                self.open_messages(None, window, cx)
            }
            Address::Tool(_) | Address::Plugin(_) => {
                if matches!(address, Address::Tool(_)) && self.tools.plugins.is_empty() {
                    self.tools.plugins = self.vault.plugins();
                }
                if !self.tool_places().iter().any(|(a, _)| a == address) {
                    self.push_toast("That plugin isn't on any more.".into(), None, None, cx);
                    return false;
                }
                match address {
                    Address::Tool(id) => self.open_tool(id, window, cx),
                    Address::Plugin(id) => self.open_plugin(id, cx),
                    _ => {}
                }
            }
            Address::Settings => self.open_settings(cx),
        }
        true
    }

    /// Back in this tab.
    pub(super) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project_editor.is_some()
            && matches!(
                self.active_page,
                ActivePage::NewProject | ActivePage::Project(_)
            )
        {
            self.cancel_project_edit(cx);
            return;
        }
        self.close_floats();
        self.sync_tabs();
        if !self.shell.tabs.can_go_back() || !self.ready_to_leave(window, cx) {
            return;
        }
        self.shell.tabs.back();
        self.show_tab(window, cx);
    }

    /// Forward again in this tab, after going back.
    pub(super) fn go_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project_editor.is_some() {
            return;
        }
        self.close_floats();
        self.sync_tabs();
        if !self.shell.tabs.can_go_forward() || !self.ready_to_leave(window, cx) {
            return;
        }
        self.shell.tabs.forward();
        self.show_tab(window, cx);
    }

    fn select_tab(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.keyboard_focus = false;
        self.close_floats();
        self.sync_tabs();
        if i == self.shell.tabs.current() || !self.ready_to_leave(window, cx) {
            return;
        }
        self.shell.tabs.select(i);
        self.show_tab(window, cx);
        self.focus_handle.focus(window);
    }

    fn close_tab(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.close_floats();
        self.sync_tabs();
        if i == self.shell.tabs.current() && !self.ready_to_leave(window, cx) {
            return;
        }
        self.shell.tabs.close(i);
        self.show_tab(window, cx);
    }

    /// Closes every menu and panel over the page.
    pub(super) fn close_floats(&mut self) {
        self.make.open = false;
        self.shell.menu = None;
        self.search_open = false;
        self.inbox_open = false;
        self.profile_add_open = false;
        self.notes.menu_open = false;
        self.notes.link_open = false;
        self.lead.close();
    }

    fn pick_settings(&mut self, cx: &mut Context<Self>) {
        if self.settings_open {
            self.close_settings(cx);
        } else {
            self.open_settings(cx);
        }
    }

    /// Whether the sidebar shows its names: as you left it, and never in a narrow window,
    /// where the page needs the room.
    pub(super) fn sidebar_names(&self, window: &Window) -> bool {
        self.settings.sidebar_names && theme::window_width(window) >= theme::LIST_FLOATS_PX
    }

    /// How wide the sidebar is now, in design px.
    pub(super) fn sidebar_px(&self, window: &Window) -> f32 {
        sidebar::width_px(self.sidebar_names(window), self.settings.list_px)
    }

    /// Hides a row or a group, or shows it again. Gives what a toast's Undo carries.
    pub(super) fn set_side_hidden(
        &mut self,
        key: &str,
        on: bool,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let was = self.settings.arranged();
        self.settings.set_hidden(key, on);
        self.sidebar_changed(cx);
        let done = if on { "Hid" } else { "Showed" };
        let said = format!("{done} {} in the sidebar", self.side_name(key));
        self.arranged(was, said, cx)
    }

    /// With nothing hidden any more there's nothing left to bring back.
    pub(super) fn sidebar_changed(&mut self, cx: &mut Context<Self>) {
        self.shell.finding_hidden &= !self.settings.sidebar_hidden.is_empty();
        self.keep_tabs();
        cx.notify();
    }

    /// Says whether what's hidden was showing.
    pub(super) fn stop_finding_hidden(&mut self, cx: &mut Context<Self>) -> bool {
        if self.shell.finding_hidden {
            cx.notify();
        }
        std::mem::take(&mut self.shell.finding_hidden)
    }

    /// What a row or a heading of the sidebar is called.
    fn side_name(&self, key: &str) -> String {
        self.head_of(key)
            .map(|h| h.label().to_string())
            .or_else(|| Address::parse(key).map(|a| self.title_of(&a)))
            .unwrap_or_default()
    }

    /// Hides the sidebar's names, or shows them again.
    pub(super) fn toggle_names(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.sidebar_px(window);
        self.settings.sidebar_names = !self.settings.sidebar_names;
        // The board beside the sidebar keeps what it shows where it is on screen.
        let unit = f32::from(window.rem_size()) / theme::BASE_REM_PX;
        let dx = (self.sidebar_px(window) - was) * unit;
        if dx != 0.0
            && let Some(b) = self.front_board()
        {
            b.update(cx, |b, cx| b.left_moves(dx, cx));
        }
        self.keep_tabs();
        cx.notify();
    }

    /// The shell's own keys, which work wherever you are. Says whether it took one.
    pub(super) fn shell_key(
        &mut self,
        ev: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = ev.keystroke.key.as_str();
        if key == "escape" && self.tour_running() {
            self.end_tour(window, cx);
            return true;
        }
        if key == "enter" && self.tour_running() && !ev.keystroke.modifiers.modified() {
            self.tour_enter(window, cx);
            return true;
        }
        if key == "escape" && self.make.open {
            self.make.open = false;
            cx.notify();
            return true;
        }
        if key == "escape" && self.settings_open && self.recording.is_none() {
            // A search is cleared first, then Settings goes.
            if self.settings_search.read(cx).value().trim().is_empty() {
                self.close_settings(cx);
            } else {
                self.settings_search
                    .update(cx, |s, cx| s.set_value("", window, cx));
                cx.notify();
            }
            return true;
        }
        if key == "escape" && self.shell.menu.is_some() {
            self.shell.menu = None;
            cx.notify();
            return true;
        }
        match window_keys::pressed(&ev.keystroke) {
            Some(WindowKey::NewTab) => self.open_go("", true, window, cx),
            Some(WindowKey::Go) => self.open_go("", false, window, cx),
            Some(WindowKey::GoProfile) => self.open_go("!p ", false, window, cx),
            Some(WindowKey::Find) => self.open_find(window, cx),
            Some(WindowKey::CloseTab) => self.close_tab(self.shell.tabs.current(), window, cx),
            Some(WindowKey::ReopenTab) => {
                self.close_floats();
                self.sync_tabs();
                if self.ready_to_leave(window, cx) {
                    if self.shell.tabs.reopen() {
                        self.show_tab(window, cx);
                    } else {
                        self.push_toast(
                            "No tab was closed since Inline started.".into(),
                            None,
                            None,
                            cx,
                        );
                    }
                }
            }
            Some(does @ (WindowKey::NextTab | WindowKey::TabBefore)) => {
                self.close_floats();
                self.sync_tabs();
                if self.shell.tabs.all().len() > 1 && self.ready_to_leave(window, cx) {
                    self.shell.tabs.step(does == WindowKey::NextTab);
                    self.show_tab(window, cx);
                }
            }
            Some(WindowKey::Names) => self.toggle_names(window, cx),
            _ => return false,
        }
        cx.stop_propagation();
        true
    }

    // ---- The list beside the page ----------------------------------------------------------

    /// Whether the list shows beside the page: in Notes and Boards, when the window has the
    /// room.
    pub(super) fn page_list_shown(&self, window: &Window) -> bool {
        matches!(
            self.active_page,
            ActivePage::Notes | ActivePage::Note(_) | ActivePage::Boards | ActivePage::Board(_)
        ) && Self::page_list_fits(window)
    }

    pub(super) fn page_list_fits(window: &Window) -> bool {
        theme::window_width(window) >= theme::LIST_FLOATS_PX
    }

    /// Everything beside the page, in design px: the sidebar, and the list when it shows.
    pub(super) fn beside_the_page_px(&self, window: &Window) -> f32 {
        self.sidebar_px(window)
            + if self.page_list_shown(window) {
                theme::LIST_PX
            } else {
                0.0
            }
    }

    fn note_groups(&mut self) -> Vec<ListGroup> {
        if let Some(groups) = &self.shell.notes {
            return groups.clone();
        }
        let mut all = self.vault.note_list(NoteFilter::All);
        all.reverse(); // newest first
        let row = |s: &inline_core::NoteSummary| ListRow {
            address: Address::Note(s.id.clone()),
            title: s.title.clone(),
        };
        let group = |heading: &str, rows: Vec<ListRow>| ListGroup {
            heading: heading.into(),
            rows,
        };
        let notes = || all.iter().filter(|s| !s.letter);
        let letters: Vec<_> = all.iter().filter(|s| s.letter).collect();
        let pinned: Vec<ListRow> = notes().filter(|s| s.pinned).map(row).collect();
        let mut recent: Vec<ListRow> = notes()
            .filter(|s| !s.pinned)
            .take(LISTED)
            .map(row)
            .collect();
        if recent.len() == LISTED || letters.len() > LISTED {
            recent.push(ListRow {
                address: Address::Notes,
                title: "All notes and letters".into(),
            });
        }
        let groups = vec![
            group("Pinned", pinned),
            group("Recent", recent),
            group(
                "Letters",
                letters.into_iter().take(LISTED).map(row).collect(),
            ),
        ];
        self.shell.notes = Some(groups.clone());
        groups
    }

    /// Your own boards, then the ones that belong to a profile or project.
    fn board_groups(&self) -> Vec<ListGroup> {
        let rows = |placed: bool| -> Vec<ListRow> {
            self.boards
                .list
                .iter()
                .filter(|b| b.about.is_some() == placed)
                .map(|b| ListRow {
                    address: Address::Board(b.slug.clone()),
                    title: b.title.clone(),
                })
                .collect()
        };
        vec![
            ListGroup {
                heading: "Your own".into(),
                rows: rows(false),
            },
            ListGroup {
                heading: "For a profile or project".into(),
                rows: rows(true),
            },
        ]
    }

    pub(super) fn render_page_list(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<PageList> {
        if !self.page_list_shown(window) {
            return None;
        }
        let pal = self.theme_mode.palette();
        let here = self.shell.tabs.here().clone();
        let list = if matches!(self.active_page, ActivePage::Boards | ActivePage::Board(_)) {
            PageList::new(
                pal,
                "Boards",
                "Boards you make land here.",
                self.board_groups(),
                here,
            )
            .on_add(
                Box::new(cx.listener(|this, _, window, cx| {
                    this.keyboard_focus = false;
                    this.new_board(window, cx)
                })),
                "New board",
            )
        } else {
            let groups = self.note_groups();
            PageList::new(pal, "Notes", "Notes you write land here.", groups, here).on_add(
                Box::new(cx.listener(|this, _, window, cx| {
                    this.keyboard_focus = false;
                    this.new_note(None, window, cx)
                })),
                "New note",
            )
        };
        Some(
            list.on_go(self.go_handler(cx))
                .on_menu(self.go_menu_handler(cx)),
        )
    }

    // ---- The sidebar's places --------------------------------------------------------------

    /// Every place the sidebar can hold, in the order it starts in, headings among them.
    pub(super) fn side_places(&self) -> Vec<SidePlace> {
        self.side_places_and(None)
    }

    /// The same, with one more plugin: the one whose card is held.
    fn side_places_and(&self, held: Option<&str>) -> Vec<SidePlace> {
        let picture = |t: Target| match self.place_cover(&t) {
            Some(c) => Lead::Cover(c),
            None => Lead::Letter,
        };
        let place = |a: Address, title: String, lead: Lead| {
            a.place_key().map(|k| (k, Some((a, title, lead))))
        };
        let heading = |h: Head| (h.key().to_string(), None);
        let mut out: Vec<_> = place(Address::Home, "Home".into(), Lead::Icon(assets::HOME))
            .into_iter()
            .collect();

        out.push(heading(Head::Projects));
        let mut projects: Vec<_> = self.projects_cache.iter().collect();
        projects.sort_by_key(|p| p.title().to_lowercase());
        out.extend(projects.into_iter().filter_map(|p| {
            place(
                Address::Project(p.name.clone(), false),
                p.title(),
                picture(Target::Project(p.name.clone())),
            )
        }));

        out.push(heading(Head::Profiles));
        out.extend(self.page.switcher.iter().filter_map(|e| {
            place(
                Address::Profile(e.name.clone(), ProfileView::Guide),
                e.title.clone(),
                picture(Target::Profile(e.name.clone())),
            )
        }));

        out.push(heading(Head::Library));
        out.extend(LIBRARY.into_iter().filter_map(|a| {
            let kind = a.kind();
            place(
                a,
                kind.label().into(),
                Lead::Icon(crate::components::title_bar::kind_icon(kind)),
            )
        }));
        // A plugin or a board joins once it's bookmarked or in a category of yours, and a note
        // once it's in one.
        let boards = self
            .boards
            .list
            .iter()
            .map(|b| (Address::Board(b.slug.clone()), b.title.clone()));
        out.extend(
            self.tool_places()
                .into_iter()
                .chain(boards)
                .filter(|(a, _)| {
                    let key = a.to_string();
                    self.settings.in_sidebar(&key) || held == Some(key.as_str())
                })
                .chain(self.side_notes())
                .filter_map(|(a, title)| {
                    let icon = place_icon(&a);
                    place(a, title, Lead::Icon(icon))
                }),
        );
        let own = self.settings.sidebar_own.iter();
        out.extend(own.map(|h| (h.key.clone(), None)));
        out
    }

    /// The sidebar's order: as you left it, with what's new since then.
    pub(super) fn side_order(&self, places: &[SidePlace]) -> Vec<String> {
        let natural: Vec<String> = places.iter().map(|(k, _)| k.clone()).collect();
        side::arrange(&natural, &self.settings.sidebar_order)
    }

    /// The sidebar as it's drawn: while something's held, as it would be if you let go now.
    fn side_groups(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<SideGroup> {
        let held = self.shell.side.borrow().held().map(str::to_string);
        let Some(held) = held else {
            let places = self.side_places();
            return self.side_groups_in(self.side_order(&places), places, None);
        };
        let places = self.side_places_and(Some(&held));
        let order = self.side_order(&places);
        let base = self.side_groups_in(order.clone(), places.clone(), Some(&held));
        let names = self.sidebar_names(window);
        let folded = &self.settings.sidebar_folded;
        let tiles = crate::components::sidebar::tiles_in(
            self.sidebar_px(window),
            self.settings.library_keys,
        );
        let landing = self
            .shell
            .side
            .borrow_mut()
            .land(&base, folded, names, &tiles, window, cx);
        match landing {
            Some(l) => {
                let order = side::moved(&order, &held, &l.target, l.after);
                self.side_groups_in(order, places, Some(&held))
            }
            // A card that isn't over the sidebar has no place in it.
            None if !self.has_a_row(&held) => {
                let places = self.side_places();
                self.side_groups_in(self.side_order(&places), places, None)
            }
            None => base,
        }
    }

    /// Whether it stands in the sidebar now. Only a plugin's card can be held without.
    fn has_a_row(&self, key: &str) -> bool {
        let known = !matches!(
            Address::parse(key),
            Some(Address::Plugin(_) | Address::Tool(_))
        );
        (known || self.settings.in_sidebar(key)) && !self.settings.hidden(key)
    }

    /// `held`: this one shows, hidden or not.
    fn side_groups_in(
        &self,
        mut order: Vec<String>,
        places: Vec<SidePlace>,
        held: Option<&str>,
    ) -> Vec<SideGroup> {
        let is_hidden = |k: &str| self.settings.hidden(k) && held != Some(k);
        let finding = self.shell.finding_hidden;
        // Before the rows are read, so one inside a hidden one doesn't step in under another.
        // Headings stay: their rows would join the group above.
        order.retain(|k| finding || k.starts_with('#') || !is_hidden(k));
        let mut found: HashMap<String, (Address, String, Lead)> = places
            .into_iter()
            .filter_map(|(k, p)| p.map(|p| (k, p)))
            .collect();
        let here = self.shell.tabs.here();
        // A bookmarked plugin you're in lights its own row, not Plugins as well.
        let own_row = here.place_key().filter(|k| found.contains_key(k));
        side::groups(&order, |k| self.settings.bookmarked(k))
            .into_iter()
            .filter_map(|(head, rows)| {
                let hidden = head.as_deref().is_some_and(|k| self.settings.hidden(k));
                if hidden && !finding {
                    return None;
                }
                let rows = rows
                    .into_iter()
                    .filter_map(|row| {
                        let hidden = is_hidden(&row.key);
                        let (address, title, lead) = found.remove(&row.key)?;
                        let on = match &own_row {
                            Some(k) => *k == row.key,
                            None => match &address {
                                // One place alone: it's lit only when you're in it.
                                Address::Profile(..)
                                | Address::Project(..)
                                | Address::Board(_)
                                | Address::Note(_)
                                | Address::Plugin(_)
                                | Address::Tool(_) => false,
                                a => a.kind() == here.kind(),
                            },
                        };
                        // A board or a note has its kind's icon before its name already.
                        let (kind, group) = match &address {
                            Address::Profile(..) => (Some(assets::PROFILES), side::PROFILES),
                            Address::Project(..) => (Some(assets::PROJECTS), side::PROJECTS),
                            _ => (None, ""),
                        };
                        Some(SideRow {
                            kind,
                            away: head.as_deref() != Some(group),
                            bookmarked: self.settings.bookmarked(&row.key),
                            key: row.key,
                            address,
                            title,
                            lead,
                            depth: row.depth,
                            on,
                            hidden,
                        })
                    })
                    .collect();
                Some(SideGroup {
                    head: head.as_deref().and_then(|k| self.head_of(k)),
                    hidden,
                    rows,
                })
            })
            .collect()
    }

    /// Lets go of a held row: it stays in the gap that opened for it.
    fn side_drop(&mut self, key: &str, at: &Landing, cx: &mut Context<Self>) {
        let order = self.side_order(&self.side_places_and(Some(key)));
        let new = side::moved(&order, key, &at.target, at.after);
        let from_a_card = !self.has_a_row(key);
        if new != order || from_a_card {
            let was = self.settings.arranged();
            if from_a_card {
                if !self.settings.in_sidebar(key) {
                    self.settings.sidebar_added.push(key.to_string());
                }
                self.settings.set_hidden(key, false);
            }
            // Into a folded group: it opens, or what you just put there would be gone.
            let group = new
                .iter()
                .take_while(|k| *k != key)
                .filter_map(|k| self.head_of(k))
                .last();
            if let Some(h) = group.filter(|_| !side::is_heading(key)) {
                self.settings.sidebar_folded.retain(|f| f != h.fold_key());
            }
            self.settings.sidebar_order = new;
            let how = if from_a_card { "Put" } else { "Moved" };
            let said = format!("{how} {} in the sidebar", self.side_name(key));
            self.arranged(was, said, cx);
        }
        cx.notify();
    }

    /// Bookmarks a place, or takes its bookmark off, and keeps that.
    pub(super) fn set_bookmark(&mut self, a: &Address, on: bool, cx: &mut Context<Self>) {
        if let Some(key) = a.place_key() {
            let was = self.settings.arranged();
            self.settings.set_bookmark(&key, on);
            let title = self.title_of(a);
            let said = if on {
                format!("Bookmarked {title}")
            } else {
                format!("Took the bookmark off {title}")
            };
            self.arranged(was, said, cx);
        }
    }

    pub(super) fn open_menu_at(&mut self, of: MenuFor, at: Point<Pixels>) {
        self.shell.menu = Some((of, at));
    }

    /// What a click on somewhere to go does, for the sidebar and for pages.
    pub(super) fn go_handler(&self, cx: &mut Context<Self>) -> GoHandler {
        let view = cx.entity().downgrade();
        Rc::new(move |address, how, window, cx| {
            let _ = view.update(cx, |this, cx| this.go_to(address, how, window, cx));
        })
    }

    /// What a right-click on somewhere to go does.
    /// A right-click on a saved thing or a reference, which has no page of its own.
    pub(super) fn item_menu_handler(
        &self,
        cx: &mut Context<Self>,
    ) -> crate::components::TileMenuHandler {
        let view = cx.entity().downgrade();
        Rc::new(move |id, ev, _, cx| {
            let _ = view.update(cx, |this, cx| {
                this.shell.menu = Some((MenuFor::Item(id.to_string()), ev.position));
                cx.notify();
            });
        })
    }

    fn menu_item(&self, pick: MenuPick) -> MenuItem {
        let item = MenuItem::new;
        match pick {
            MenuPick::OpenInTab => item(assets::NEW_TAB, "Open in a new tab").hint("Ctrl+click"),
            MenuPick::Pin(true) => item(assets::PIN, "Pin"),
            MenuPick::Pin(false) => item(assets::PIN, "Unpin"),
            MenuPick::Close => item(assets::CLOSE, "Close").hint("Ctrl+W"),
            MenuPick::CloseOthers => item(assets::CLOSE, "Close the others"),
            MenuPick::OnBoard => item(assets::BOARDS, "Put on a board"),
            MenuPick::Board(i) => {
                let board = self.boards.list.get(i);
                item(assets::BOARDS, board.map_or("", |b| b.title.as_str()))
            }
            MenuPick::NewBoard => item(assets::PLUS, "New board").apart(),
            MenuPick::Rename => item(assets::RENAME, "Rename"),
            MenuPick::Share(true) => item(assets::AGENTS, "Share with agents"),
            MenuPick::Share(false) => item(assets::LOCK, "Make private"),
            MenuPick::Remove => item(assets::TRASH, "Remove").danger().apart(),
            MenuPick::Delete => item(assets::TRASH, "Delete").danger().apart(),
            MenuPick::Bookmark(true) => item(assets::BOOKMARK, "Bookmark"),
            MenuPick::Bookmark(false) => item(assets::BOOKMARK_FULL, "Remove bookmark"),
            MenuPick::Hide => item(assets::HIDE, "Hide from the sidebar").apart(),
            MenuPick::ShowHidden => item(assets::EYE, "Show hidden")
                .hint(self.settings.sidebar_hidden.len().to_string()),
            MenuPick::Names(on) => item(
                assets::SIDE_LIST,
                if on { "Show names" } else { "Hide names" },
            )
            .hint("Ctrl+\\"),
            MenuPick::FirstOrder => item(assets::RESET, "Put back in the first order"),
            MenuPick::CopyPicture => item(assets::COPY, "Copy"),
            MenuPick::ShowInFolder => item(assets::PROJECTS, "Show in folder"),
            MenuPick::DrawOn => item(assets::TOOL_PEN, "Draw on it"),
            MenuPick::Edit => item(assets::RENAME, "Edit"),
            MenuPick::CopyWhole => item(assets::COPY, "Copy with what it does"),
            MenuPick::InSpellbook => item(assets::SPELLBOOK, "Put in the Spellbook"),
            MenuPick::ShowFirst => item(assets::EYE, "Show this one first"),
            MenuPick::PutInCategory => item(assets::SIDE_LIST, "Put in a category"),
            MenuPick::Category(i) => {
                let own = self.settings.sidebar_own.get(i);
                item(assets::SIDE_LIST, own.map_or("", |h| h.name.as_str()))
            }
            MenuPick::NewCategory => item(assets::PLUS, "New category"),
            // These two depend on what the menu is about: see `link_item`.
            MenuPick::Links | MenuPick::Link(_) => MenuItem::default(),
            MenuPick::Make(m) => item(
                crate::components::title_bar::kind_icon(m.kind()),
                match m {
                    Make::Note => "Note",
                    Make::Board => "Board",
                    Make::Profile => "Profile",
                    Make::Project => "Project",
                },
            ),
            MenuPick::Find => item(assets::SEARCH, "Something you have").apart(),
        }
    }

    /// What the menu says it's about.
    fn menu_title(&self, of: &MenuFor) -> Option<MenuTitle> {
        let place = |a: &Address| MenuTitle {
            picture: match a {
                Address::Profile(n, _) => self.place_pictures(&Target::Profile(n.clone())),
                Address::Project(n, _) => self.place_pictures(&Target::Project(n.clone())),
                _ => Vec::new(),
            }
            .into_iter()
            .next(),
            icon: Some(place_icon(a)),
            name: self.title_of(a),
        };
        match of {
            MenuFor::Tab(i) => self.shell.tabs.all().get(*i).map(|t| place(t.here())),
            MenuFor::Place(a) => Some(place(a)),
            MenuFor::Side(key) => {
                let key = key.as_deref()?;
                match self.head_of(key) {
                    Some(h) => Some(MenuTitle {
                        picture: None,
                        icon: None,
                        name: h.label().into(),
                    }),
                    None => Address::parse(key).as_ref().map(place),
                }
            }
            MenuFor::Item(id) => self.item_title(id),
            MenuFor::SpellPicture(_) => None,
            MenuFor::Spell(id) => Some(MenuTitle {
                picture: self.spell_picture(id),
                icon: None,
                name: self.spell_word(id)?,
            }),
            MenuFor::Categories(a) => Some(place(a)),
            MenuFor::AddTo(key) => Some(MenuTitle {
                picture: None,
                icon: None,
                name: format!("Add to {}", self.settings.own_head(key)?.name),
            }),
            MenuFor::Links(a) => Some(MenuTitle {
                picture: None,
                icon: None,
                name: match a {
                    Address::Board(_) => format!("{} belongs to", self.title_of(a)),
                    Address::Profile(..) => format!("Projects that read {}", self.title_of(a)),
                    _ => format!("Read in {}", self.title_of(a)),
                },
            }),
            MenuFor::EditorProfiles => Some(MenuTitle {
                picture: None,
                icon: None,
                name: "Agents here read".into(),
            }),
            MenuFor::Boards(_) => Some(MenuTitle {
                picture: None,
                icon: None,
                name: "Put on a board".into(),
            }),
        }
    }

    pub(super) fn go_menu_handler(&self, cx: &mut Context<Self>) -> GoMenuHandler {
        let view = cx.entity().downgrade();
        Rc::new(move |address, ev, _, cx| {
            cx.stop_propagation();
            let _ = view.update(cx, |this, cx| {
                this.shell.menu = Some((MenuFor::Place(address.clone()), ev.position));
                cx.notify();
            });
        })
    }

    /// While the sidebar's edge is dragged, a layer over everything follows the mouse, keeps
    /// the two-way arrow, and keeps the width when you let go.
    pub(super) fn render_list_drag(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.list_drag?;
        Some(
            gpui::div()
                .id("list-drag")
                .absolute()
                .inset_0()
                .occlude()
                .cursor(gpui::CursorStyle::ResizeLeftRight)
                .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, window, cx| {
                    let Some((from, was)) = this.list_drag else {
                        return;
                    };
                    let unit = f32::from(window.rem_size()) / theme::BASE_REM_PX;
                    let px = (was + f32::from(ev.position.x - from) / unit)
                        .clamp(theme::LIST_MIN_PX, theme::LIST_MAX_PX)
                        .round();
                    if px != this.settings.list_px {
                        this.settings.list_px = px;
                        cx.notify();
                    }
                }))
                .on_mouse_up(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.list_drag = None;
                        this.keep_tabs();
                        cx.notify();
                    }),
                )
                .into_any_element(),
        )
    }

    // ---- Go to anything ------------------------------------------------------------------

    pub(super) fn open_go(
        &mut self,
        seed: &str,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.block_for_project_editor(cx) {
            return;
        }
        self.close_floats();
        self.shell.own.adding_to = None;
        self.shell.new_tab = new_tab;
        self.search_open = true;
        self.load_local_search(cx);
        self.search_input.update(cx, |s, cx| {
            s.set_value(seed.to_string(), window, cx);
            s.set_placeholder(
                if new_tab {
                    "Open in a new tab"
                } else {
                    "Go to anything"
                },
                window,
                cx,
            );
            s.focus(window, cx);
        });
        self.refresh_search(cx);
        cx.notify();
    }

    /// Go to anything, for something to put in one of your categories.
    fn find_for_category(&mut self, head: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_go("", false, window, cx);
        if !self.search_open {
            return;
        }
        let name = self.settings.own_head(&head).map(|h| h.name.clone());
        self.search_input.update(cx, |s, cx| {
            let ask = format!("What goes in {}?", name.unwrap_or_default());
            s.set_placeholder(ask, window, cx);
        });
        self.shell.own.adding_to = Some(head);
    }

    pub(super) fn refresh_search(&mut self, cx: &mut Context<Self>) {
        let typed = self.search_input.read(cx).value().to_string();
        let (only, query) = look_in(&typed);
        let place = |kind, title: String, place: String, to| Found {
            row: GoPanelRow { kind, title, place },
            to: GoTo::Place(to),
        };

        // Places first, by name: they're what you usually mean.
        let mut places: Vec<Found> = Vec::new();
        if only.is_none_or(|k| k == Kind::Profiles) {
            places.extend(self.page.switcher.iter().map(|e| {
                place(
                    Kind::Profiles,
                    e.title.clone(),
                    "Profile".into(),
                    Address::Profile(e.name.clone(), ProfileView::Guide),
                )
            }));
            places.extend(self.projects_cache.iter().map(|p| {
                place(
                    Kind::Projects,
                    p.title(),
                    "Project".into(),
                    Address::Project(p.name.clone(), false),
                )
            }));
        }
        if only.is_none_or(|k| k == Kind::Boards) {
            places.extend(self.boards.list.iter().map(|b| {
                place(
                    Kind::Boards,
                    b.title.clone(),
                    "Board".into(),
                    Address::Board(b.slug.clone()),
                )
            }));
        }
        if only.is_none_or(|k| k == Kind::Tools) {
            places.extend(
                self.tool_places()
                    .into_iter()
                    .map(|(a, name)| place(Kind::Tools, name, "Plugin".into(), a)),
            );
        }
        if only.is_none() {
            places.extend(
                [
                    (Kind::Home, Address::Home),
                    (Kind::Notes, Address::Notes),
                    (Kind::Saved, Address::Saved),
                    (Kind::Boards, Address::Boards),
                    (Kind::Projects, Address::Projects),
                    (Kind::Profiles, Address::Profiles),
                    (Kind::Tools, Address::Tools),
                    (Kind::Messages, Address::Messages),
                    (Kind::History, Address::History),
                    (Kind::Spellbook, Address::Spellbook),
                    (Kind::Settings, Address::Settings),
                ]
                .map(|(k, a)| place(k, k.label().into(), String::new(), a)),
            );
        }

        // Things to do and settings, once you type: those named so with the places, those
        // meant by another word after them.
        let (mut acts, mut meant) = (Vec::new(), Vec::new());
        if only.is_none() && !query.is_empty() && self.shell.own.adding_to.is_none() {
            for (rank, title, place, kind, act) in acts_for(query, self.theme_mode, name_match) {
                let f = Found {
                    row: GoPanelRow {
                        kind,
                        title,
                        place: place.into(),
                    },
                    to: GoTo::Do(act),
                };
                match rank {
                    Some(r) => acts.push((r, f)),
                    None => meant.push(f),
                }
            }
        }

        let mut found: Vec<Found>;
        if query.is_empty() {
            found = Vec::new();
            if only.is_none() {
                // Nothing typed: the notes and saved things you touched last.
                found.extend(self.recent.iter().map(|n| {
                    let saved = n.saved_kind().is_some();
                    Found {
                        row: GoPanelRow {
                            kind: if saved { Kind::Saved } else { Kind::Notes },
                            title: n.title(),
                            place: String::new(),
                        },
                        to: if saved {
                            GoTo::Saved(n.id.clone())
                        } else {
                            GoTo::Place(Address::Note(n.id.clone()))
                        },
                    }
                }));
            }
            found.append(&mut places);
        } else {
            let mut named: Vec<(u8, Found)> = places
                .into_iter()
                .filter_map(|f| Some((name_match(&f.row.title, query)?, f)))
                .collect();
            named.append(&mut acts);
            named.sort_by_key(|(rank, _)| *rank);
            found = named.into_iter().map(|(_, f)| f).collect();
        }
        if !query.is_empty() || matches!(only, Some(Kind::Notes | Kind::Saved)) {
            found.extend(self.found_notes(only, query));
        }
        if !query.is_empty() && only.is_none_or(|k| k == Kind::Profiles) {
            if self.search_snapshot.is_none() {
                self.search_snapshot = self.vault.search_snapshot().ok();
            }
            let hits = match &self.search_snapshot {
                Some(snap) => snap.query(query),
                None => self.vault.search_filtered(query).unwrap_or_default(),
            };
            found.extend(hits.into_iter().take(FOUND).map(|h| {
                let title =
                    self.title_of(&Address::Profile(h.profile.clone(), ProfileView::default()));
                let to = match h.id {
                    Some(id) => GoTo::Item(h.profile, id),
                    None => GoTo::Place(Address::Profile(h.profile, ProfileView::default())),
                };
                Found {
                    row: GoPanelRow {
                        kind: Kind::Profiles,
                        title: h.text,
                        place: title,
                    },
                    to,
                }
            }));
        }
        // Before the many notes and rules that only have the words in them somewhere.
        let at = found.iter().position(|f| {
            matches!(f.to, GoTo::Item(..) | GoTo::Saved(_))
                || matches!(&f.to, GoTo::Place(Address::Note(_)))
        });
        let at = at.unwrap_or(found.len());
        found.splice(at..at, meant);
        found.truncate(FOUND);
        // `!n`, `!b` and `!p` also make one: first, so Enter makes it.
        let make = match only {
            Some(Kind::Notes) => Some(Make::Note),
            Some(Kind::Boards) => Some(Make::Board),
            Some(Kind::Profiles) => Some(Make::Profile),
            _ => None,
        };
        if let Some(m) = make {
            found.insert(
                0,
                Found {
                    row: GoPanelRow {
                        kind: m.kind(),
                        title: if query.is_empty() {
                            m.title().to_string()
                        } else {
                            format!("{} “{query}”", m.title())
                        },
                        place: "Make it".into(),
                    },
                    to: GoTo::Make(m, query.to_string()),
                },
            );
        }
        self.shell.found = found;
        self.search_selected = 0;
        self.shell.found_scroll.set_offset(Point::default());
        cx.notify();
    }

    /// Notes, letters and saved things with these words in them.
    fn found_notes(&self, only: Option<Kind>, query: &str) -> Vec<Found> {
        if only.is_some_and(|k| !matches!(k, Kind::Notes | Kind::Saved)) {
            return Vec::new();
        }
        let Some(local) = &self.local_search else {
            return Vec::new();
        };
        local
            .query(query)
            .into_iter()
            .filter_map(|h| {
                let saved = matches!(h.section.as_str(), "Website" | "Saved picture");
                let kind = if saved { Kind::Saved } else { Kind::Notes };
                if only.is_some_and(|k| k != kind) {
                    return None;
                }
                let id = h.id?;
                let place = match h.profile.strip_prefix("project:") {
                    Some(p) => self.title_of(&Address::Project(p.into(), false)),
                    None if h.profile == "loose" => String::new(),
                    None => self.title_of(&Address::Profile(h.profile, ProfileView::default())),
                };
                Some(Found {
                    row: GoPanelRow {
                        kind,
                        title: h.text,
                        place,
                    },
                    to: if saved {
                        GoTo::Saved(id)
                    } else {
                        GoTo::Place(Address::Note(id))
                    },
                })
            })
            .take(FOUND)
            .collect()
    }

    pub(super) fn move_found(&mut self, down: bool, cx: &mut Context<Self>) {
        let n = self.shell.found.len();
        if n == 0 {
            return;
        }
        self.search_selected = (self.search_selected + if down { 1 } else { n - 1 }) % n;
        self.shell.found_scroll.scroll_to_item(self.search_selected);
        cx.notify();
    }

    pub(super) fn pick_found(
        &mut self,
        i: usize,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Enter reaches here twice, from the field and from the window: once is enough.
        if !self.search_open {
            return;
        }
        let Some(found) = self.shell.found.get(i).cloned() else {
            return;
        };
        let how = if new_tab || self.shell.new_tab {
            How::NewTab
        } else {
            How::Here
        };
        self.search_open = false;
        if let Some(head) = self.shell.own.adding_to.take() {
            // Found from a category's +: it goes there, and you stay where you are.
            match found.to {
                GoTo::Make(m, name) => {
                    self.make_in_category(m, Some(name), head, window, cx);
                    if self.make_is_naming() {
                        return;
                    }
                }
                GoTo::Place(a) => self.put_in_category(&a, &head, cx),
                GoTo::Item(profile, _) => {
                    let a = Address::Profile(profile, ProfileView::Guide);
                    self.put_in_category(&a, &head, cx)
                }
                GoTo::Saved(_) => self.put_in_category(&Address::Saved, &head, cx),
                GoTo::Do(_) => {}
            }
            self.focus_handle.focus(window);
            cx.notify();
            return;
        }
        match found.to {
            GoTo::Make(m, name) => {
                self.make_new(m, Some(name), window, cx);
                if self.make_is_naming() {
                    return;
                }
            }
            GoTo::Place(a) => self.go_to(&a, how, window, cx),
            GoTo::Do(act) => {
                self.focus_handle.focus(window);
                self.act(act, window, cx);
                cx.notify();
                return;
            }
            GoTo::Item(profile, id) => {
                self.go_to(
                    &Address::Profile(profile.clone(), ProfileView::Guide),
                    how,
                    window,
                    cx,
                );
                if self.page.profile_name == profile && self.active_page == ActivePage::Profile {
                    self.open_item_id = Some(id);
                }
            }
            GoTo::Saved(id) => {
                self.go_to(&Address::Saved, how, window, cx);
                if self.active_page == ActivePage::Saved {
                    self.open_saved_tab(Some(&id), cx);
                }
            }
        }
        self.focus_handle.focus(window);
        cx.notify();
    }

    pub(super) fn render_go(&self, cx: &mut Context<Self>) -> GoPanel {
        let typed = self.search_input.read(cx).value().to_string();
        let (only, query) = look_in(&typed);
        let empty = if self.local_search_pending && !matches!(only, Some(Kind::Tools)) {
            "Reading your notes…"
        } else if query.is_empty() {
            "Nothing here yet."
        } else {
            "Nothing matches. Try fewer words."
        };
        GoPanel::new(
            self.theme_mode.palette(),
            self.search_input.clone(),
            self.shell.found.iter().map(|f| f.row.clone()).collect(),
            self.search_selected,
            self.shell.found_scroll.clone(),
        )
        .empty(empty)
        .on_pick({
            let view = cx.entity().downgrade();
            move |i, ev, window, cx| {
                let new_tab = ev.modifiers().control;
                let _ = view.update(cx, |this, cx| {
                    this.keyboard_focus = false;
                    this.pick_found(*i, new_tab, window, cx);
                });
            }
        })
        .on_dismiss(cx.listener(|this, _, window, cx| this.close_search(window, cx)))
    }

    // ---- Drawing the bar and the sidebar -------------------------------------------------

    pub(super) fn render_title_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> TitleBar {
        let tabs = self
            .shell
            .tabs
            .all()
            .iter()
            .map(|t| TitleBarTab {
                title: t.title.clone(),
                kind: t.here().kind(),
                news: match t.here() {
                    Address::Board(slug) => self.board_news(slug),
                    Address::Project(name, _) => self.project_news(name),
                    _ => false,
                },
            })
            .collect();
        let back = self.shell.tabs.can_go_back().then(|| {
            let f: crate::components::ClickHandler =
                Box::new(cx.listener(|this, _, window, cx| {
                    this.keyboard_focus = false;
                    this.go_back(window, cx);
                }));
            f
        });
        TitleBar::new(
            self.theme_mode.palette(),
            self.anchors.clone(),
            tabs,
            self.shell.tabs.current(),
        )
        .inbox_open(self.inbox_open)
        .live(self.live_controls(window, cx))
        .on_home(cx.listener(|this, _, _, cx| this.toggle_make_menu(cx)))
        .on_back(back)
        .on_tab(cx.listener(|this, i: &usize, window, cx| this.select_tab(*i, window, cx)))
        .on_close(cx.listener(|this, i: &usize, window, cx| this.close_tab(*i, window, cx)))
        .on_tab_menu({
            let view = cx.entity().downgrade();
            move |i, ev, _, cx| {
                cx.stop_propagation();
                let _ = view.update(cx, |this, cx| {
                    this.shell.menu = Some((MenuFor::Tab(i), ev.position));
                    cx.notify();
                });
            }
        })
        .on_tab_move({
            let view = cx.entity().downgrade();
            move |from, to, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.shell.tabs.shift(from, to);
                    this.keep_tabs();
                    cx.notify();
                });
            }
        })
        .on_place({
            let view = cx.entity().downgrade();
            move |key, at, window, cx| {
                let _ = view.update(cx, |this, cx| this.place_in_tab(key, at, window, cx));
            }
        })
        .on_new_tab(cx.listener(|this, _, window, cx| this.open_go("", true, window, cx)))
        .on_go(cx.listener(|this, _, window, cx| {
            this.keyboard_focus = false;
            this.open_go("", false, window, cx);
        }))
        .inbox(
            self.inbox_count(),
            cx.listener(|this, _, _, cx| {
                if this.block_for_project_editor(cx) {
                    return;
                }
                let open = !this.inbox_open;
                this.close_floats();
                this.inbox_open = open;
                cx.notify();
            }),
        )
    }

    pub(super) fn render_sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> Sidebar {
        let view = cx.entity().downgrade();
        let (drop_view, back_view, menu_view) = (view.clone(), view.clone(), view);
        let groups = self.side_groups(window, cx);
        let sidebar = Sidebar::new(self.theme_mode.palette(), self.shell.tabs.here().clone())
            .names(self.sidebar_names(window), self.settings.list_px)
            .library_keys(self.settings.library_keys)
            .settings_open(self.settings_open)
            .menu_open(self.shell.menu.is_some())
            .groups(groups)
            .folded(self.settings.sidebar_folded.clone())
            .on_fold({
                let view = cx.entity().downgrade();
                Rc::new(move |key, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.keyboard_focus = false;
                        let folded = &mut this.settings.sidebar_folded;
                        match folded.iter().position(|f| f == key) {
                            Some(i) => {
                                folded.remove(i);
                            }
                            None => folded.push(key.to_string()),
                        }
                        this.keep_tabs();
                        cx.notify();
                    });
                })
            })
            .on_go(self.go_handler(cx))
            .on_menu(Rc::new(move |key, ev, _, cx| {
                let key = key.map(str::to_string);
                let _ = menu_view.update(cx, |this, cx| {
                    this.shell.menu = Some((MenuFor::Side(key), ev.position));
                    cx.notify();
                });
            }))
            .moves(
                self.shell.side.clone(),
                Rc::new(move |key, at, _, cx| {
                    let _ = drop_view.update(cx, |this, cx| this.side_drop(key, at, cx));
                }),
            )
            .on_settings(Box::new(cx.listener(|this, _, _, cx| {
                this.keyboard_focus = false;
                this.pick_settings(cx);
            })))
            .on_names(Box::new(cx.listener(|this, _, window, cx| {
                this.keyboard_focus = false;
                this.toggle_names(window, cx);
            })))
            .on_own(
                {
                    let view = cx.entity().downgrade();
                    Rc::new(move |key, ev, _, cx| {
                        let key = key.to_string();
                        let _ = view.update(cx, |this, cx| {
                            this.shell.menu = Some((MenuFor::AddTo(key), ev.position()));
                            cx.notify();
                        });
                    })
                },
                Box::new(cx.listener(|this, _, window, cx| {
                    this.keyboard_focus = false;
                    this.new_category(window, cx);
                })),
            )
            .on_add_project(Box::new(cx.listener(|this, _, window, cx| {
                this.shell.own.adding_to = None;
                this.browse_project_folders(window, cx)
            })))
            .on_add_profile(Box::new(cx.listener(|this, _, window, cx| {
                this.make_new(Make::Profile, None, window, cx)
            })))
            .on_resize({
                let view = cx.entity().downgrade();
                Rc::new(move |ev, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.list_drag = Some((ev.position.x, this.settings.list_px));
                        cx.notify();
                    });
                })
            });
        if self.shell.finding_hidden {
            sidebar.finding_hidden(
                Rc::new(move |key, _, cx| {
                    let _ = back_view.update(cx, |this, cx| {
                        this.set_side_hidden(key, false, cx);
                    });
                }),
                Box::new(cx.listener(|this, _, _, cx| {
                    this.stop_finding_hidden(cx);
                })),
            )
        } else {
            sidebar
        }
    }

    /// The right-click menu, where the mouse was.
    pub(super) fn render_shell_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (of, at) = self.shell.menu.clone()?;
        let opens = |a: &Address| {
            let mut picks = vec![MenuPick::OpenInTab];
            picks.extend(self.place_picks(a));
            picks
        };
        let picks = match &of {
            MenuFor::Tab(i) => {
                let here = self.shell.tabs.all().get(*i).map(|t| t.here().clone());
                let mut picks = here.as_ref().map_or_else(Vec::new, |a| self.place_picks(a));
                picks.push(MenuPick::Close);
                if self.shell.tabs.all().len() > 1 {
                    picks.push(MenuPick::CloseOthers);
                }
                picks
            }
            MenuFor::Side(Some(key)) => {
                let mut picks = Address::parse(key).as_ref().map_or_else(Vec::new, opens);
                // Hide stands before what takes the thing itself away.
                let at = picks
                    .iter()
                    .position(|p| matches!(p, MenuPick::Remove | MenuPick::Delete))
                    .unwrap_or(picks.len());
                picks.insert(at, MenuPick::Hide);
                if side::is_heading(key) {
                    if key.starts_with(side::OWN) {
                        picks.insert(0, MenuPick::Rename);
                        picks.push(MenuPick::Remove);
                    }
                    picks.insert(at.min(1), MenuPick::NewCategory);
                }
                picks
            }
            MenuFor::Side(None) => {
                let mut picks = vec![MenuPick::NewCategory];
                if !self.settings.sidebar_hidden.is_empty() && !self.shell.finding_hidden {
                    picks.push(MenuPick::ShowHidden);
                }
                picks.push(MenuPick::Names(!self.settings.sidebar_names));
                if !self.settings.sidebar_order.is_empty() {
                    picks.push(MenuPick::FirstOrder);
                }
                picks
            }
            MenuFor::Place(a) => opens(a),
            MenuFor::Item(id) => self.item_picks(id),
            MenuFor::Boards(_) => {
                let n = self.boards.list.len().min(MENU_BOARDS);
                let mut picks: Vec<MenuPick> = (0..n).map(MenuPick::Board).collect();
                picks.push(MenuPick::NewBoard);
                picks
            }
            MenuFor::Links(_) | MenuFor::EditorProfiles => (0..self.link_choices(&of).len())
                .map(MenuPick::Link)
                .collect(),
            MenuFor::Spell(id) => self.spell_picks(id),
            MenuFor::SpellPicture(at) => self.spell_picture_picks(*at),
            MenuFor::Categories(_) => {
                let n = self.settings.sidebar_own.len();
                let mut picks: Vec<MenuPick> = (0..n).map(MenuPick::Category).collect();
                picks.push(MenuPick::NewCategory);
                picks
            }
            MenuFor::AddTo(_) => {
                let make = [Make::Board, Make::Note, Make::Profile, Make::Project];
                let mut picks: Vec<MenuPick> = make.map(MenuPick::Make).into();
                picks.push(MenuPick::Find);
                picks
            }
        };
        let choices = self.link_choices(&of);
        let items: Vec<MenuItem> = picks
            .iter()
            .map(|p| match p {
                MenuPick::Link(i) => choices
                    .get(*i)
                    .map_or_else(MenuItem::default, |c| MenuItem::choice(&c.name, c.on)),
                MenuPick::Links => self.links_item(&of),
                p => self.menu_item(*p),
            })
            .collect();
        let of_what = of.clone();
        let menu = ActionMenu::new("shell-menu", self.theme_mode.palette(), items)
            .title(self.menu_title(&of));
        let count = menu.rows();
        let menu = menu
            .on_select(Rc::new(cx.listener(move |this, i: &usize, window, cx| {
                this.shell.menu = None;
                cx.notify();
                let Some(pick) = picks.get(*i).copied() else {
                    return;
                };
                // A sidebar row and a tab offer what their place does, and more.
                let of = match &of {
                    MenuFor::Side(Some(k)) if pick != MenuPick::Hide => {
                        Address::parse(k).map_or_else(|| of.clone(), MenuFor::Place)
                    }
                    MenuFor::Tab(i) if !matches!(pick, MenuPick::Close | MenuPick::CloseOthers) => {
                        match this.shell.tabs.all().get(*i) {
                            Some(t) => MenuFor::Place(t.here().clone()),
                            None => return,
                        }
                    }
                    _ => of.clone(),
                };
                match (&of, pick) {
                    (MenuFor::Side(Some(key)), MenuPick::Hide) => {
                        let name = this.side_name(key);
                        let op = this.set_side_hidden(key, true, cx);
                        this.push_toast(
                            format!("{name} is hidden from the sidebar."),
                            Some("Undo".into()),
                            op,
                            cx,
                        );
                    }
                    (MenuFor::Side(_), MenuPick::ShowHidden) => this.shell.finding_hidden = true,
                    (MenuFor::Side(_), MenuPick::Names(_)) => this.toggle_names(window, cx),
                    (MenuFor::Side(_), MenuPick::FirstOrder) => this.first_order(cx),
                    (MenuFor::Side(_), MenuPick::NewCategory) => {
                        this.new_category(window, cx);
                    }
                    (MenuFor::Side(Some(key)), MenuPick::Rename) => {
                        this.start_rename(Named::Category(key.clone()), window, cx)
                    }
                    (MenuFor::Side(Some(key)), MenuPick::Remove) => this.remove_category(key, cx),
                    (MenuFor::Spell(id), pick) => this.spell_pick(id, pick, window, cx),
                    (MenuFor::SpellPicture(at), pick) => this.spell_picture_pick(*at, pick, cx),
                    (MenuFor::Item(id), MenuPick::InSpellbook) => {
                        if let Some(path) = this.item_file(id) {
                            this.item_to_spells(path, window, cx)
                        }
                    }
                    (MenuFor::Place(a), MenuPick::Links) => {
                        this.shell.menu = Some((MenuFor::Links(a.clone()), at));
                    }
                    (MenuFor::Links(_) | MenuFor::EditorProfiles, MenuPick::Link(i)) => {
                        // A board has one place; the others take several, so it stays open.
                        if !matches!(&of, MenuFor::Links(Address::Board(_))) {
                            this.shell.menu = Some((of.clone(), at));
                        }
                        this.pick_link_choice(&of, i, cx)
                    }
                    (MenuFor::Place(a), MenuPick::PutInCategory) => {
                        this.shell.menu = Some((MenuFor::Categories(a.clone()), at));
                    }
                    (MenuFor::Categories(a), MenuPick::Category(i)) => {
                        let own = this.settings.sidebar_own.get(i);
                        if let Some(key) = own.map(|h| h.key.clone()) {
                            this.put_in_category(a, &key, cx);
                        }
                    }
                    (MenuFor::Categories(a), MenuPick::NewCategory) => {
                        let key = this.new_category(window, cx);
                        this.put_in_category(a, &key, cx);
                    }
                    (MenuFor::AddTo(key), MenuPick::Make(what)) => {
                        this.make_in_category(what, None, key.clone(), window, cx)
                    }
                    (MenuFor::AddTo(key), MenuPick::Find) => {
                        this.find_for_category(key.clone(), window, cx)
                    }
                    (MenuFor::Item(id), MenuPick::CopyPicture) => this.copy_item(id, cx),
                    (MenuFor::Item(id), MenuPick::ShowInFolder) => this.show_item(id, cx),
                    (MenuFor::Item(id), MenuPick::DrawOn) => {
                        let on = this.vault.draw_on_item(id);
                        this.draw_on(on, window, cx)
                    }
                    (MenuFor::Item(id), MenuPick::Rename) => this.rename_item(id, window, cx),
                    (MenuFor::Item(id), MenuPick::Remove) => this.remove_item(id, cx),
                    (MenuFor::Place(a), MenuPick::OpenInTab) => {
                        this.go_to(a, How::NewTab, window, cx)
                    }
                    (MenuFor::Place(Address::Note(id)) | MenuFor::Item(id), MenuPick::OnBoard) => {
                        // The boards, where the menu was.
                        this.refresh_board_list();
                        this.shell.menu = Some((MenuFor::Boards(id.clone()), at));
                    }
                    (MenuFor::Boards(id), MenuPick::Board(i)) => {
                        if let Some(slug) = this.boards.list.get(i).map(|b| b.slug.clone()) {
                            this.put_on_board(id, &slug, cx);
                        }
                    }
                    (MenuFor::Boards(id), MenuPick::NewBoard) => {
                        match this.vault.new_board("New board", None, None) {
                            Ok(b) => this.put_on_board(id, &b.slug, cx),
                            Err(e) => this.push_toast(e.to_string(), None, None, cx),
                        }
                    }
                    (MenuFor::Place(a), pick) => this.place_pick(a, pick, window, cx),
                    (MenuFor::Tab(i), MenuPick::Close) => this.close_tab(*i, window, cx),
                    (MenuFor::Tab(i), MenuPick::CloseOthers) => {
                        this.select_tab(*i, window, cx);
                        if this.shell.tabs.current() == *i {
                            this.shell.tabs.close_others(*i);
                            this.keep_tabs();
                        }
                    }
                    _ => {}
                }
            })))
            .into_any_element();
        let mut at = point(at.x, at.y);
        if matches!(of_what, MenuFor::Links(_) | MenuFor::EditorProfiles) {
            // A menu of names can be wider than the others.
            at.x =
                at.x.min(window.viewport_size().width - theme::to_pixels(window, 336.0));
        }
        let placed = menu_at("shell-menu-float", at, count, menu, window, cx);
        Some(dismiss_layer(
            "shell-menu-layer",
            placed,
            cx.listener(|this, _, _, cx| {
                this.shell.menu = None;
                cx.notify();
            }),
        ))
    }
}

/// The icon a place goes by where it has no picture.
pub(super) fn place_icon(a: &Address) -> &'static str {
    use crate::first_party::{
        accounts, clipboard_view, colours, ghost, markup, pc, recorder, skills,
    };
    match a {
        Address::Plugin(id) if id == pc::ID => assets::SCREEN,
        Address::Plugin(id) if id == colours::ID => assets::DROP,
        Address::Plugin(id) if id == ghost::ID => assets::GHOST,
        Address::Plugin(id) if id == skills::ID => assets::STAR,
        Address::Plugin(id) if id == accounts::ID => assets::PERSON,
        Address::Plugin(id) if id == recorder::ID => assets::PLAY,
        Address::Plugin(id) if id == markup::ID => assets::TOOL_PEN,
        Address::Plugin(id) if id == clipboard_view::ID => assets::COPY,
        a => crate::components::title_bar::kind_icon(a.kind()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_says_where_to_look() {
        assert_eq!(look_in("!p me"), (Some(Kind::Profiles), "me"));
        assert_eq!(look_in(" !n "), (Some(Kind::Notes), ""));
        assert_eq!(look_in("!s red car"), (Some(Kind::Saved), "red car"));
        assert_eq!(look_in("!t"), (Some(Kind::Tools), ""));
        assert_eq!(look_in("!perfect"), (None, "!perfect"));
        assert_eq!(look_in("in:ui glow"), (None, "in:ui glow"));
    }

    #[test]
    fn names_that_start_with_it_come_first() {
        assert_eq!(name_match("Units", "un"), Some(0));
        assert_eq!(name_match("Night market", "mar"), Some(1));
        assert_eq!(name_match("Night market", "ight"), Some(2));
        assert_eq!(name_match("Night market", "desk"), None);
        assert_eq!(name_match("Night market", "t"), None);
    }
}
