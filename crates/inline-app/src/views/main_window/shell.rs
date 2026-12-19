//! The shell: tabs, the sidebar, the list beside the page, Go to anything,
//! and getting from one place to another.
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
use inline_core::NoteFilter;

use super::{ActivePage, MainWindow};
use crate::components::sidebar::{self, rail_order};
use crate::components::{
    ActionMenu, GoHandler, GoMenuHandler, GoPanel, GoPanelRow, How, ListGroup, ListRow, Make,
    SideList, Sidebar, TitleBar, TitleBarTab, dismiss_layer, menu_at, motion,
};
use crate::settings::AppSettings;
use crate::tabs::{Address, Kind, ProfileView, Tabs};
use crate::theme;

/// How many notes the list shows before it points at all of them.
const LISTED: usize = 60;
/// How many rows Go to anything shows.
const FOUND: usize = 40;

pub(super) struct ShellUi {
    pub tabs: Tabs,
    /// Where each kind was last, so its sidebar button goes back there.
    last: HashMap<Kind, Address>,
    /// The Notes list, kept until a note changes.
    notes: Option<Vec<ListGroup>>,
    menu: Option<(MenuFor, Point<Pixels>)>,
    /// In a narrow window, the list is open over the page.
    list_over: bool,
    /// What Go to anything picks opens in a new tab (`+` and Ctrl+T).
    new_tab: bool,
    found: Vec<Found>,
    found_scroll: ScrollHandle,
    /// A sidebar place pressed, and once held, lifted and dragged.
    side_drag: Option<SideDrag>,
    /// Each sidebar place's slide out of the dragged one's way, in design px.
    side_glides: HashMap<Kind, motion::Glide>,
    /// A drag just ended, so the click its release makes isn't a click.
    side_dropped: bool,
}

#[derive(Debug, Clone, Copy)]
struct SideDrag {
    kind: Kind,
    /// Where the press was and where the mouse is, in window px.
    from_y: f32,
    y: f32,
    lifted: bool,
}

/// How far the mouse can wander before a held press counts as not held.
const HOLD_SLACK_PX: f32 = 6.0;
const SIDE_SLIDE_MS: u64 = 180;

impl ShellUi {
    pub fn new(settings: &AppSettings) -> Self {
        Self {
            tabs: Tabs::restore(&settings.tabs, settings.tab),
            last: HashMap::new(),
            notes: None,
            menu: None,
            list_over: false,
            new_tab: false,
            found: Vec::new(),
            found_scroll: ScrollHandle::new(),
            side_drag: None,
            side_glides: HashMap::new(),
            side_dropped: false,
        }
    }

    /// Where this kind was last.
    pub fn last(&self, kind: Kind) -> Option<&Address> {
        self.last.get(&kind)
    }

    /// A note changed, so the list is read again when it's next drawn.
    pub fn notes_changed(&mut self) {
        self.notes = None;
    }
}

#[derive(Debug, Clone)]
pub(super) enum MenuFor {
    Tab(usize),
    Place(Address),
    /// A saved thing or a reference, by its id.
    Item(String),
    /// Which board to put this item on.
    Boards(String),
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
fn name_match(name: &str, query: &str) -> Option<u8> {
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

impl MainWindow {
    // ---- Where the window is -------------------------------------------------------------

    /// The page showing, as an address. None for one that's not a place, such as a project
    /// being added.
    fn address(&self) -> Option<Address> {
        let profile = |v| Address::Profile(self.page.profile_name.clone(), v);
        Some(match &self.active_page {
            ActivePage::Home => Address::Home,
            ActivePage::Profile => profile(ProfileView::Guide),
            ActivePage::Gallery => profile(ProfileView::References),
            ActivePage::Workflows => profile(ProfileView::Workflows),
            ActivePage::AgentView => profile(ProfileView::Agent),
            ActivePage::Plugin(id) => Address::Plugin(id.clone()),
            ActivePage::Tool => Address::Tool(self.tools.open.clone()?),
            ActivePage::Tools => Address::Tools,
            ActivePage::Projects => Address::Projects,
            ActivePage::Project(n) => Address::Project(n.clone(), false),
            ActivePage::ProjectAgent(n) => Address::Project(n.clone(), true),
            ActivePage::Request(id) => Address::Request(id.clone()),
            ActivePage::Notes => Address::Notes,
            ActivePage::Note(id) => Address::Note(id.clone()),
            ActivePage::Saved => Address::Saved,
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
    fn title_of(&self, address: &Address) -> String {
        let found = match address {
            Address::Note(id) => self
                .notes
                .page
                .as_ref()
                .filter(|p| p.id == *id)
                .map(|p| p.title.clone())
                .or_else(|| {
                    let groups = self.shell.notes.as_ref()?;
                    let mut rows = groups.iter().flat_map(|g| &g.rows);
                    rows.find(|r| r.address == *address)
                        .map(|r| r.title.clone())
                })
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
        if self.edit_target.is_some() {
            self.save_edit(window, cx);
            if self.edit_target.is_some() {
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

    /// Loads the tab in front. One whose place is gone goes back to where it was before.
    pub(super) fn show_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        loop {
            let here = self.shell.tabs.here().clone();
            if self.address().as_ref() == Some(&here) || self.open_address(&here, window, cx) {
                break;
            }
            self.shell.tabs.forget(&here);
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
            Address::Note(id) => {
                self.open_note(id, window, cx);
                return self.active_page == ActivePage::Note(id.clone());
            }
            Address::Saved => {
                self.open_saved_tab(None, cx);
                self.scroll_handle.set_offset(Point::default());
            }
            Address::Boards => {
                self.leave_page_state();
                self.refresh_board_list();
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
            Address::Tool(_) | Address::Plugin(_) => {
                if matches!(address, Address::Tool(_)) && self.tools.plugins.is_empty() {
                    self.tools.plugins = self.vault.plugins();
                }
                if !self.tool_places().iter().any(|(a, _)| a == address) {
                    self.push_toast("That tool isn't on any more.".into(), None, None, cx);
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
        self.shell.list_over = false;
        self.search_open = false;
        self.inbox_open = false;
        self.profile_add_open = false;
        self.notes.menu_open = false;
        self.notes.link_open = false;
    }

    fn pick_kind(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        if kind == Kind::Settings {
            if self.settings_open {
                self.close_settings(cx);
            } else {
                self.open_settings(cx);
            }
            return;
        }
        self.close_settings(cx);
        if kind == self.kind() && kind.has_list() && self.project_editor.is_none() {
            self.toggle_list(window, cx);
            return;
        }
        let floats = theme::window_width(window) < theme::LIST_FLOATS_PX;
        let to = match kind {
            Kind::Home => Address::Home,
            Kind::Saved => Address::Saved,
            Kind::Tools => Address::Tools,
            Kind::Settings => Address::Settings,
            Kind::Notes | Kind::Boards | Kind::Profiles | Kind::Projects => {
                self.shell.last.get(&kind).cloned().unwrap_or_else(|| {
                    let first = |groups: Vec<ListGroup>| {
                        let mut rows = groups.into_iter().flat_map(|g| g.rows);
                        rows.next().map(|r| r.address)
                    };
                    match kind {
                        Kind::Notes => first(self.note_groups()).unwrap_or(Address::Notes),
                        Kind::Boards => first(self.board_groups()).unwrap_or(Address::Boards),
                        Kind::Profiles => {
                            Address::Profile(self.page.profile_name.clone(), ProfileView::Guide)
                        }
                        _ => first(self.project_groups()).unwrap_or(Address::Projects),
                    }
                })
            }
        };
        self.go_to(&to, How::Here, window, cx);
        self.shell.list_over = floats && kind.has_list() && self.kind() == kind;
    }

    pub(super) fn toggle_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.kind().has_list() {
            return;
        }
        if theme::window_width(window) < theme::LIST_FLOATS_PX {
            self.shell.list_over = !self.shell.list_over;
        } else {
            // The board beside the list keeps what it shows where it is on screen.
            let unit = f32::from(window.rem_size()) / theme::BASE_REM_PX;
            let w = self.settings.list_px * unit;
            let dx = if self.settings.list_hidden { w } else { -w };
            if let Some(b) = self.front_board() {
                b.update(cx, |b, cx| b.left_moves(dx, cx));
            }
            self.settings.list_hidden = !self.settings.list_hidden;
            self.keep_tabs();
        }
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
        let mods = ev.keystroke.modifiers;
        if key == "escape" && self.make.open {
            self.make.open = false;
            cx.notify();
            return true;
        }
        if key == "escape" && self.settings_open && self.recording.is_none() {
            self.close_settings(cx);
            return true;
        }
        if key == "escape" && (self.shell.menu.is_some() || self.shell.list_over) {
            self.shell.menu = None;
            self.shell.list_over = false;
            cx.notify();
            return true;
        }
        if !mods.control || mods.alt {
            return false;
        }
        match key {
            "t" if !mods.shift => self.open_go("", true, window, cx),
            "k" if !mods.shift => self.open_go("", false, window, cx),
            "p" if !mods.shift => self.open_go("!p ", false, window, cx),
            "w" if !mods.shift => self.close_tab(self.shell.tabs.current(), window, cx),
            "tab" => {
                self.close_floats();
                self.sync_tabs();
                if self.shell.tabs.all().len() > 1 && self.ready_to_leave(window, cx) {
                    self.shell.tabs.step(!mods.shift);
                    self.show_tab(window, cx);
                }
            }
            "\\" if !mods.shift => self.toggle_list(window, cx),
            _ => return false,
        }
        cx.stop_propagation();
        true
    }

    // ---- The list ------------------------------------------------------------------------

    fn note_groups(&mut self) -> Vec<ListGroup> {
        if let Some(groups) = &self.shell.notes {
            return groups.clone();
        }
        let mut all = self.vault.note_list(NoteFilter::All);
        all.reverse(); // newest first
        let row = |s: &inline_core::NoteSummary| ListRow {
            address: Address::Note(s.id.clone()),
            title: s.title.clone(),
            depth: 0,
            dab: None,
            news: false,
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
                depth: 0,
                dab: None,
                news: false,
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

    fn profile_groups(&self) -> Vec<ListGroup> {
        let pal = self.theme_mode.palette();
        let rows = self.page.switcher.iter().map(|e| ListRow {
            address: Address::Profile(e.name.clone(), ProfileView::Guide),
            title: e.title.clone(),
            depth: e.depth,
            dab: Some(pal.dab(&e.name)),
            news: false,
        });
        vec![ListGroup {
            heading: String::new(),
            rows: rows.collect(),
        }]
    }

    fn project_groups(&self) -> Vec<ListGroup> {
        let pal = self.theme_mode.palette();
        let mut rows: Vec<ListRow> = self
            .projects_cache
            .iter()
            .map(|p| ListRow {
                address: Address::Project(p.name.clone(), false),
                title: p.title(),
                depth: 0,
                dab: Some(pal.dab(&p.name)),
                news: false,
            })
            .collect();
        rows.sort_by_key(|r| r.title.to_lowercase());
        vec![ListGroup {
            heading: String::new(),
            rows,
        }]
    }

    /// Whether the list is beside the page, rather than hidden or over it.
    pub(super) fn list_docked(&self, window: &Window) -> bool {
        self.kind().has_list()
            && !self.settings.list_hidden
            && theme::window_width(window) >= theme::LIST_FLOATS_PX
    }

    /// What a click on somewhere to go does, for the list and for pages.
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

    fn menu_label(&self, pick: MenuPick) -> String {
        match pick {
            MenuPick::OpenInTab => "Open in a new tab".into(),
            MenuPick::Pin(true) => "Pin".into(),
            MenuPick::Pin(false) => "Unpin".into(),
            MenuPick::Close => "Close".into(),
            MenuPick::CloseOthers => "Close the others".into(),
            MenuPick::OnBoard => "Put on a board".into(),
            MenuPick::Board(i) => self
                .boards
                .list
                .get(i)
                .map_or_else(String::new, |b| b.title.clone()),
            MenuPick::NewBoard => "New board".into(),
            MenuPick::Rename => "Rename".into(),
            MenuPick::Share(true) => "Share with agents".into(),
            MenuPick::Share(false) => "Make private".into(),
            MenuPick::Remove => "Remove".into(),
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

    pub(super) fn render_list(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<SideList> {
        let docked = self.list_docked(window);
        if !docked && !self.shell.list_over {
            return None;
        }
        let kind = self.kind();
        let groups = match kind {
            Kind::Notes => self.note_groups(),
            Kind::Boards => self.board_groups(),
            Kind::Profiles => self.profile_groups(),
            Kind::Projects => self.project_groups(),
            _ => return None,
        };
        let here = self.shell.tabs.here().clone();
        let list = SideList::new(self.theme_mode.palette(), kind.label(), groups, here)
            .floating(!docked)
            .width(self.settings.list_px)
            .on_resize({
                let view = cx.entity().downgrade();
                Rc::new(move |ev, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.list_drag = Some((ev.position.x, this.settings.list_px));
                        cx.notify();
                    });
                })
            })
            .on_hide(cx.listener(|this, _, window, cx| this.toggle_list(window, cx)))
            .on_go(self.go_handler(cx))
            .on_menu(self.go_menu_handler(cx));
        Some(match kind {
            Kind::Notes => list.empty("Notes you write land here.").on_add(
                "New note",
                cx.listener(|this, _, window, cx| this.new_note(None, window, cx)),
            ),
            Kind::Boards => list.empty("Boards you make land here.").on_add(
                "New board",
                cx.listener(|this, _, window, cx| this.new_board(window, cx)),
            ),
            Kind::Projects => list
                .empty("Add a project folder and it shows here.")
                .on_add(
                    "Add a project",
                    cx.listener(|this, _, window, cx| this.browse_project_folders(window, cx)),
                ),
            _ => list,
        })
    }

    /// While the list's edge is dragged, a layer over everything follows the mouse, keeps the
    /// two-way arrow, and keeps the width when you let go.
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
                    .map(|(a, name)| place(Kind::Tools, name, "Tool".into(), a)),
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
                    (Kind::Tools, Address::Tools),
                    (Kind::Settings, Address::Settings),
                ]
                .map(|(k, a)| place(k, k.label().into(), String::new(), a)),
            );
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
        match found.to {
            GoTo::Make(m, name) => {
                self.make_new(m, Some(name), window, cx);
                if self.make_is_naming() {
                    return;
                }
            }
            GoTo::Place(a) => self.go_to(&a, how, window, cx),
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
        // Hidden, or over the page and closed: a way back that you can see.
        let list_away =
            self.kind().has_list() && !self.list_docked(window) && !self.shell.list_over;
        let show_list = list_away.then(|| {
            let f: crate::components::ClickHandler =
                Box::new(cx.listener(|this, _, window, cx| this.toggle_list(window, cx)));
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
        .on_show_list(show_list)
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
        let order = rail_order(&self.settings.sidebar_order);
        let slide = motion::duration(SIDE_SLIDE_MS, cx);
        let unit = f32::from(window.rem_size()) / theme::BASE_REM_PX;
        let drag = self.shell.side_drag.filter(|d| d.lifted);
        let mut moving = false;
        let offsets = order
            .iter()
            .map(|k| match drag {
                Some(d) if d.kind == *k => (d.y - d.from_y) / unit,
                _ => self.shell.side_glides.get(k).map_or(0.0, |g| {
                    moving |= g.is_running(slide);
                    g.value(slide)
                }),
            })
            .collect();
        if moving {
            window.request_animation_frame();
        }
        Sidebar::new(self.theme_mode.palette(), self.kind())
            .settings_open(self.settings_open)
            .order(order, offsets, drag.map(|d| d.kind))
            .on_kind(cx.listener(|this, kind: &Kind, window, cx| {
                // The lifted place is drawn over the drag layer, so letting go makes a click.
                if this.shell.side_dropped || this.shell.side_drag.is_some_and(|d| d.lifted) {
                    return;
                }
                this.keyboard_focus = false;
                this.pick_kind(*kind, window, cx);
            }))
            .on_press(cx.listener(|this, (kind, y): &(Kind, f32), window, cx| {
                this.side_press(*kind, *y, window, cx);
            }))
            .on_release(cx.listener(|this, _: &(), _, _| {
                if this.shell.side_drag.is_some_and(|d| !d.lifted) {
                    this.shell.side_drag = None;
                }
            }))
    }

    /// A press on a sidebar place: held still for `HOLD`, it lifts to be dragged.
    fn side_press(&mut self, kind: Kind, y: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.side_dropped = false;
        self.shell.side_drag = Some(SideDrag {
            kind,
            from_y: y,
            y,
            lifted: false,
        });
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(sidebar::HOLD).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(d) = this.shell.side_drag.as_mut() else {
                    return;
                };
                if d.kind != kind || d.lifted {
                    return;
                }
                let at = window.mouse_position();
                if (f32::from(at.y) - d.from_y).abs() > HOLD_SLACK_PX {
                    this.shell.side_drag = None;
                    return;
                }
                d.lifted = true;
                d.y = f32::from(at.y);
                cx.notify();
            });
        })
        .detach();
    }

    /// Where the dragged place would land, as an index into the order.
    fn side_target(&self, order: &[Kind], d: SideDrag, window: &Window) -> (usize, usize) {
        let from = order.iter().position(|k| *k == d.kind).unwrap_or(0);
        let unit = f32::from(window.rem_size()) / theme::BASE_REM_PX;
        let steps = ((d.y - d.from_y) / unit / sidebar::rail_pitch()).round() as isize;
        let to = (from as isize + steps).clamp(0, order.len() as isize - 1) as usize;
        (from, to)
    }

    fn side_move(&mut self, y: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.shell.side_drag.as_mut().filter(|d| d.lifted) else {
            return;
        };
        d.y = y;
        let d = *d;
        let order = rail_order(&self.settings.sidebar_order);
        let (from, to) = self.side_target(&order, d, window);
        let slide = motion::duration(SIDE_SLIDE_MS, cx);
        let pitch = sidebar::rail_pitch();
        for (i, k) in order.iter().enumerate() {
            if *k == d.kind {
                continue;
            }
            let aside = if from < to && i > from && i <= to {
                -pitch
            } else if to < from && i >= to && i < from {
                pitch
            } else {
                0.0
            };
            self.shell
                .side_glides
                .entry(*k)
                .or_insert_with(|| motion::Glide::at(0.0))
                .set(aside, slide);
        }
        cx.notify();
    }

    fn side_drop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.shell.side_drag.take().filter(|d| d.lifted) else {
            return;
        };
        self.shell.side_dropped = true;
        let mut order = rail_order(&self.settings.sidebar_order);
        let (from, to) = self.side_target(&order, d, window);
        let unit = f32::from(window.rem_size()) / theme::BASE_REM_PX;
        let left = (d.y - d.from_y) / unit - (to as f32 - from as f32) * sidebar::rail_pitch();
        let k = order.remove(from);
        order.insert(to, k);
        // The others are already where the new order puts them; the dropped one eases home.
        self.shell.side_glides.clear();
        let mut home = motion::Glide::at(0.0);
        home.from_to(left, 0.0);
        self.shell.side_glides.insert(d.kind, home);
        if from != to {
            self.settings.sidebar_order = order.iter().map(|k| k.label().to_string()).collect();
            self.keep_tabs();
        }
        cx.notify();
    }

    /// While a sidebar place is lifted: a layer over everything that takes the mouse.
    pub(super) fn render_side_drag(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.shell.side_drag.filter(|d| d.lifted)?;
        Some(
            gpui::div()
                .id("side-drag")
                .absolute()
                .inset_0()
                .occlude()
                .cursor(gpui::CursorStyle::ClosedHand)
                .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, window, cx| {
                    this.side_move(f32::from(ev.position.y), window, cx);
                }))
                .on_mouse_up(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.side_drop(window, cx)),
                )
                .into_any_element(),
        )
    }

    /// The right-click menu, where the mouse was.
    pub(super) fn render_shell_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (of, at) = self.shell.menu.clone()?;
        // A board offers Rename, sharing and Remove, from the list and from its tab.
        let board_of = |a: &Address| match a {
            Address::Board(slug) => self.boards.list.iter().find(|b| &b.slug == slug),
            _ => None,
        };
        let board_picks = |a: &Address| {
            board_of(a).map_or_else(Vec::new, |b| {
                vec![
                    MenuPick::Rename,
                    MenuPick::Share(!b.shared),
                    MenuPick::Remove,
                ]
            })
        };
        let picks = match &of {
            MenuFor::Tab(i) => {
                let mut picks = self
                    .shell
                    .tabs
                    .all()
                    .get(*i)
                    .map_or_else(Vec::new, |t| board_picks(t.here()));
                picks.push(MenuPick::Close);
                if self.shell.tabs.all().len() > 1 {
                    picks.push(MenuPick::CloseOthers);
                }
                picks
            }
            MenuFor::Place(a @ Address::Board(_)) => {
                let mut picks = vec![MenuPick::OpenInTab];
                picks.extend(board_picks(a));
                picks
            }
            MenuFor::Place(Address::Note(id)) => {
                let pinned = self.shell.notes.as_ref().is_some_and(|groups| {
                    groups.iter().any(|g| {
                        g.heading == "Pinned"
                            && g.rows
                                .iter()
                                .any(|r| matches!(&r.address, Address::Note(n) if n == id))
                    })
                });
                vec![
                    MenuPick::OpenInTab,
                    MenuPick::Pin(!pinned),
                    MenuPick::OnBoard,
                ]
            }
            MenuFor::Place(_) => vec![MenuPick::OpenInTab],
            MenuFor::Item(_) => vec![MenuPick::OnBoard],
            MenuFor::Boards(_) => {
                let n = self.boards.list.len().min(MENU_BOARDS);
                let mut picks: Vec<MenuPick> = (0..n).map(MenuPick::Board).collect();
                picks.push(MenuPick::NewBoard);
                picks
            }
        };
        let labels: Vec<String> = picks.iter().map(|p| self.menu_label(*p)).collect();
        let count = labels.len();
        let menu = ActionMenu::new("shell-menu", self.theme_mode.palette(), labels)
            .on_select(Rc::new(cx.listener(move |this, i: &usize, window, cx| {
                this.shell.menu = None;
                cx.notify();
                let Some(pick) = picks.get(*i).copied() else {
                    return;
                };
                match (&of, pick) {
                    (MenuFor::Place(a), MenuPick::OpenInTab) => {
                        this.go_to(a, How::NewTab, window, cx)
                    }
                    (MenuFor::Place(Address::Note(id)), MenuPick::Pin(on)) => {
                        let r = this.vault.pin_note(&format!("id:{id}"), on);
                        this.saved(r, cx);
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
                    (MenuFor::Place(Address::Board(slug)), pick) => {
                        this.board_pick(slug, pick, window, cx)
                    }
                    (MenuFor::Tab(i), MenuPick::Rename | MenuPick::Share(_) | MenuPick::Remove) => {
                        if let Some(Address::Board(slug)) =
                            this.shell.tabs.all().get(*i).map(|t| t.here().clone())
                        {
                            this.board_pick(&slug, pick, window, cx);
                        }
                    }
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
        let at = point(at.x, at.y);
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
