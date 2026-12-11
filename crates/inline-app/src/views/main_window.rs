//! Main window view (Stage 2B: full editing, Review, Remove, Move, Search, Settings,
//! live vault watching, Windows theme following, Toast with Undo, and 160 ms motion).
//!
//! Composes only `crate::components` and `crate::theme`.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, ScrollHandle, Styled, Subscription, Window,
    div, prelude::FluentBuilder,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::setup::{self, ClaudePaths};
use inline_core::{Saved, Vault};

use crate::components::{
    AgentView, HomePage, InlineEditor, ItemRow, NoticeLine, OpenedItem, PageFrame, PluginTabPage,
    SearchPanel, SearchRow, SectionBlock, SettingsPage, SettingsViewData, SwitcherMenu, ToastItem,
    ToastStack, TopBar, TopBarTab, page, sync_component_theme,
};
use crate::hotkey_tray::HotkeyTrayHandle;
use crate::model::{HomeModel, PageModel, RowData, RowSource};
use crate::platform;
use crate::settings::{AppSettings, Appearance};
use crate::theme::{self, ThemeMode};

const SCALE_STEPS: [f32; 4] = [0.90, 1.0, 1.25, 1.5];

#[derive(Debug, Clone)]
pub struct LaunchOptions {
    pub profile: String,
    pub start_home: bool,
    pub sample_plugins: bool,
    pub start_hover_profile: Option<usize>,
    pub start_plugin_tab: Option<String>,
    pub appearance_override: Option<Appearance>,
    pub scale_override: Option<f32>,
    pub open_index: Option<usize>,
    pub start_edit_index: Option<usize>,
    pub start_menu_open: bool,
    pub start_agent_view: bool,
    pub start_search_open: bool,
    pub start_search_query: Option<String>,
    pub start_settings_open: bool,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            profile: "main".to_string(),
            start_home: true,
            sample_plugins: false,
            start_hover_profile: None,
            start_plugin_tab: None,
            appearance_override: None,
            scale_override: None,
            open_index: None,
            start_edit_index: None,
            start_menu_open: false,
            start_agent_view: false,
            start_search_open: false,
            start_search_query: None,
            start_settings_open: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ActivePage {
    Home,
    Profile,
    Plugin(String),
    AgentView,
    Settings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EditTarget {
    When,
    Row { row_id: String, source: RowSource },
}

pub type AppearanceSyncCallback = Rc<dyn Fn(ThemeMode, f32, &mut App) + 'static>;
pub type OpenCaptureCallback = Rc<dyn Fn(Option<String>, &mut App) + 'static>;

pub struct MainWindow {
    vault: Vault,
    settings: AppSettings,
    settings_path: PathBuf,
    hotkey_handle: Option<Rc<HotkeyTrayHandle>>,
    hotkey_error: Option<String>,
    on_appearance_changed: Option<AppearanceSyncCallback>,
    on_open_capture: Option<OpenCaptureCallback>,
    sample_plugins: bool,
    accepted_plugin_ids: Vec<String>,
    home: HomeModel,
    page: PageModel,
    active_page: ActivePage,
    return_page: ActivePage,
    home_focused: Option<usize>,
    hovered_profile: Option<usize>,
    history: Vec<String>,
    open_item_id: Option<String>,
    closing_item_id: Option<String>,
    confirm_remove_id: Option<String>,
    move_picker_id: Option<String>,
    edit_target: Option<EditTarget>,
    edit_input: Option<Entity<InputState>>,
    edit_error: Option<String>,
    _edit_sub: Option<Subscription>,
    review_mode: bool,
    menu_open: bool,
    search_open: bool,
    search_input: Entity<InputState>,
    search_rows: Vec<SearchRow>,
    search_selected: usize,
    _search_sub: Subscription,
    theme_mode: ThemeMode,
    reduce_motion: bool,
    focused_row: Option<usize>,
    menu_focused: usize,
    keyboard_focus: bool,
    copied: bool,
    toasts: Vec<ToastItem>,
    next_toast_id: u64,
    claude_connected: bool,
    claude_preview: Option<String>,
    claude_error: Option<String>,
    scroll_handle: ScrollHandle,
    focus_handle: FocusHandle,
    _appearance_sub: Subscription,
}

pub struct MainWindowInit {
    pub settings: AppSettings,
    pub settings_path: PathBuf,
    pub hotkey_handle: Option<Rc<HotkeyTrayHandle>>,
    pub launch: LaunchOptions,
    pub on_appearance_changed: Option<AppearanceSyncCallback>,
    pub on_open_capture: Option<OpenCaptureCallback>,
}

impl MainWindow {
    pub fn new(
        vault: Vault,
        init: MainWindowInit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut settings = init.settings;
        let settings_path = init.settings_path;
        let hotkey_handle = init.hotkey_handle;
        let opts = init.launch;
        let on_appearance_changed = init.on_appearance_changed;
        let on_open_capture = init.on_open_capture;
        if let Some(app) = opts.appearance_override {
            settings.appearance = app;
        }
        if let Some(sc) = opts.scale_override {
            settings.ui_scale = sc;
        }
        settings.start_at_login = platform::start_at_login_enabled();

        let windows_dark = platform::windows_prefers_dark();
        let theme_mode = settings.appearance.resolve(windows_dark);
        let reduce_motion = platform::reduce_motion_enabled();

        theme::apply_ui_scale(window, settings.ui_scale);
        sync_component_theme(theme_mode.palette(), settings.ui_scale, cx);

        let home = HomeModel::load(&vault, opts.sample_plugins, &[]);
        let page = PageModel::load(&vault, &opts.profile);
        let open_item_id = opts.open_index.and_then(|idx| {
            page.flat_rows()
                .get(idx)
                .filter(|r| r.link_target.is_none())
                .map(|r| r.id.clone())
        });
        let menu_focused = page.switcher.iter().position(|e| e.is_current).unwrap_or(0);

        let search_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx)
                .placeholder("Search rules, references, profiles… (in:ui, is:dislike)");
            if let Some(ref q) = opts.start_search_query {
                s.set_value(q.clone(), window, cx);
            }
            s
        });
        let search_sub =
            cx.subscribe_in(&search_input, window, |this, _, ev, window, cx| match ev {
                InputEvent::Change => this.refresh_search(cx),
                InputEvent::PressEnter { .. } => this.pick_selected_search(window, cx),
                _ => {}
            });

        let appearance_sub = cx.observe_window_appearance(window, |this, window, cx| {
            if this.settings.appearance == Appearance::FollowWindows {
                let dark = platform::windows_prefers_dark();
                let next = Appearance::FollowWindows.resolve(dark);
                if next != this.theme_mode {
                    this.theme_mode = next;
                    this.apply_theme_everywhere(window, cx);
                }
            }
        });

        let active_page = if opts.start_settings_open {
            ActivePage::Settings
        } else if let Some(ref tab_id) = opts.start_plugin_tab {
            ActivePage::Plugin(tab_id.clone())
        } else if opts.start_agent_view {
            ActivePage::AgentView
        } else if opts.start_home
            && opts.open_index.is_none()
            && opts.start_edit_index.is_none()
            && !opts.start_search_open
        {
            ActivePage::Home
        } else {
            ActivePage::Profile
        };
        let return_page = if opts.start_home || opts.start_plugin_tab.is_some() {
            ActivePage::Home
        } else {
            ActivePage::Profile
        };

        let hotkey_error = hotkey_handle.as_ref().and_then(|h| h.initial_error.clone());
        let claude_connected = check_claude_connected();

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window);

        let mut this = Self {
            vault,
            settings,
            settings_path,
            hotkey_handle,
            hotkey_error,
            on_appearance_changed,
            on_open_capture,
            sample_plugins: opts.sample_plugins,
            accepted_plugin_ids: Vec::new(),
            home,
            page,
            active_page,
            return_page,
            home_focused: None,
            hovered_profile: opts.start_hover_profile,
            history: Vec::new(),
            open_item_id,
            closing_item_id: None,
            confirm_remove_id: None,
            move_picker_id: None,
            edit_target: None,
            edit_input: None,
            edit_error: None,
            _edit_sub: None,
            review_mode: false,
            menu_open: opts.start_menu_open,
            search_open: opts.start_search_open,
            search_input,
            search_rows: Vec::new(),
            search_selected: 0,
            _search_sub: search_sub,
            theme_mode,
            reduce_motion,
            focused_row: None,
            menu_focused,
            keyboard_focus: false,
            copied: false,
            toasts: Vec::new(),
            next_toast_id: 1,
            claude_connected,
            claude_preview: None,
            claude_error: None,
            scroll_handle: ScrollHandle::new(),
            focus_handle,
            _appearance_sub: appearance_sub,
        };

        if opts.start_search_open {
            this.refresh_search(cx);
            this.search_input.update(cx, |s, cx| s.focus(window, cx));
        }

        if let Some(edit_idx) = opts.start_edit_index
            && let Some(row) = this.page.flat_rows().get(edit_idx).copied().cloned()
            && row.link_target.is_none()
        {
            this.begin_edit_row(row.id, row.source, row.edit_text, window, cx);
        }

        this
    }

    /// Reloads Home and the current profile from disk (called by live vault watcher or after Capture saves).
    pub fn reload_from_vault(&mut self, cx: &mut Context<Self>) {
        let name = self.page.profile_name.clone();
        self.home = HomeModel::load(&self.vault, self.sample_plugins, &self.accepted_plugin_ids);
        self.page = PageModel::load(&self.vault, &name);
        if self.page.notice.is_none() {
            self.review_mode = false;
        }
        if self.search_open {
            self.refresh_search(cx);
        }
        cx.notify();
    }

    /// Receives a save result from Quick Capture, reloads the vault, and displays a Toast with Undo.
    pub fn on_capture_saved(&mut self, saved: Saved, cx: &mut Context<Self>) {
        self.reload_from_vault(cx);
        self.push_toast(
            saved.message.trim_end_matches('.').to_string(),
            saved.op.as_ref().map(|_| "Undo".to_string()),
            saved.op,
            cx,
        );
    }

    pub fn open_settings(&mut self, cx: &mut Context<Self>) {
        if self.active_page != ActivePage::Settings {
            self.return_page = self.active_page.clone();
        }
        self.active_page = ActivePage::Settings;
        self.menu_open = false;
        self.search_open = false;
        self.claude_connected = check_claude_connected();
        self.scroll_handle.set_offset(gpui::Point::default());
        cx.notify();
    }

    fn go_home(&mut self, cx: &mut Context<Self>) {
        self.home = HomeModel::load(&self.vault, self.sample_plugins, &self.accepted_plugin_ids);
        self.active_page = ActivePage::Home;
        self.menu_open = false;
        self.search_open = false;
        self.review_mode = false;
        self.open_item_id = None;
        self.closing_item_id = None;
        self.cancel_edit_silent();
        self.home_focused = None;
        self.hovered_profile = None;
        self.scroll_handle.set_offset(gpui::Point::default());
        cx.notify();
    }

    fn handle_plugin_action(&mut self, action_id: &str, command: &str, cx: &mut Context<Self>) {
        if action_id.starts_with("knock-job-")
            && !self.accepted_plugin_ids.iter().any(|id| id == action_id)
        {
            self.accepted_plugin_ids.push(action_id.to_string());
            self.home =
                HomeModel::load(&self.vault, self.sample_plugins, &self.accepted_plugin_ids);
            self.push_toast(format!("Ran: {command} (sample)"), None, None, cx);
        } else {
            self.push_toast(format!("Would run: {command} (sample)"), None, None, cx);
        }
    }

    fn open_plugin(&mut self, plugin_id: &str, cx: &mut Context<Self>) {
        if self.active_page != ActivePage::Plugin(plugin_id.to_string()) {
            self.return_page = self.active_page.clone();
        }
        self.active_page = ActivePage::Plugin(plugin_id.to_string());
        self.menu_open = false;
        self.search_open = false;
        self.scroll_handle.set_offset(gpui::Point::default());
        cx.notify();
    }

    fn review_profile_from_home(&mut self, profile_name: &str, cx: &mut Context<Self>) {
        self.navigate_to(profile_name, false, cx);
        self.review_mode = true;
        cx.notify();
    }

    fn apply_theme_everywhere(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        theme::apply_ui_scale(window, self.settings.ui_scale);
        sync_component_theme(self.theme_mode.palette(), self.settings.ui_scale, cx);
        if let Some(ref cb) = self.on_appearance_changed {
            cb(self.theme_mode, self.settings.ui_scale, cx);
        }
        cx.notify();
    }

    fn persist_settings(&self) {
        let _ = self.settings.save(&self.settings_path);
    }

    fn push_toast(
        &mut self,
        message: String,
        action_label: Option<String>,
        undo_op: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(ToastItem {
            id,
            message,
            action_label,
            undo_op,
        });
        while self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = this.update(cx, |view, cx| {
                view.toasts.retain(|t| t.id != id);
                cx.notify();
            });
        })
        .detach();
    }

    fn navigate_to(&mut self, profile_name: &str, push_history: bool, cx: &mut Context<Self>) {
        if profile_name == self.page.profile_name && self.active_page == ActivePage::Profile {
            self.menu_open = false;
            cx.notify();
            return;
        }
        if push_history && profile_name != self.page.profile_name {
            self.history.push(self.page.profile_name.clone());
        }
        self.page = PageModel::load(&self.vault, profile_name);
        self.active_page = ActivePage::Profile;
        self.open_item_id = None;
        self.closing_item_id = None;
        self.confirm_remove_id = None;
        self.move_picker_id = None;
        self.cancel_edit_silent();
        self.review_mode = false;
        self.menu_open = false;
        self.search_open = false;
        self.focused_row = None;
        self.copied = false;
        self.menu_focused = self
            .page
            .switcher
            .iter()
            .position(|e| e.is_current)
            .unwrap_or(0);
        self.scroll_handle.set_offset(gpui::Point::default());
        cx.notify();
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        match self.active_page {
            ActivePage::Settings | ActivePage::Plugin(_) => {
                let target = match self.return_page {
                    ActivePage::Home => ActivePage::Home,
                    _ => ActivePage::Profile,
                };
                self.active_page = target;
                cx.notify();
                return;
            }
            ActivePage::AgentView => {
                self.active_page = ActivePage::Profile;
                cx.notify();
                return;
            }
            ActivePage::Home => return,
            ActivePage::Profile => {}
        }
        if let Some(prev) = self.history.pop() {
            self.navigate_to(&prev, false, cx);
        } else {
            self.go_home(cx);
        }
    }

    fn toggle_item(&mut self, id: &str, cx: &mut Context<Self>) {
        self.confirm_remove_id = None;
        self.move_picker_id = None;
        if self.open_item_id.as_deref() == Some(id) {
            self.close_open_item_animated(cx);
        } else {
            self.closing_item_id = None;
            self.open_item_id = Some(id.to_string());
            cx.notify();
        }
    }

    fn close_open_item_animated(&mut self, cx: &mut Context<Self>) {
        let Some(prev_id) = self.open_item_id.take() else {
            return;
        };
        if self.reduce_motion {
            self.closing_item_id = None;
            cx.notify();
            return;
        }
        self.closing_item_id = Some(prev_id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(theme::T_BASE_MS))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.closing_item_id.as_deref() == Some(prev_id.as_str()) {
                    view.closing_item_id = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn toggle_menu(&mut self, cx: &mut Context<Self>) {
        self.menu_open = !self.menu_open;
        if self.menu_open {
            self.search_open = false;
            self.menu_focused = self
                .page
                .switcher
                .iter()
                .position(|e| e.is_current)
                .unwrap_or(0);
        }
        cx.notify();
    }

    fn toggle_agent_view(&mut self, cx: &mut Context<Self>) {
        self.active_page = if self.active_page == ActivePage::AgentView {
            ActivePage::Profile
        } else {
            ActivePage::AgentView
        };
        self.menu_open = false;
        self.search_open = false;
        self.copied = false;
        cx.notify();
    }

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = true;
        self.menu_open = false;
        self.search_selected = 0;
        self.refresh_search(cx);
        self.search_input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = false;
        self.focus_handle.focus(window);
        cx.notify();
    }

    fn refresh_search(&mut self, cx: &mut Context<Self>) {
        let query = self.search_input.read(cx).value().to_string();
        let hits = if query.trim().is_empty() {
            // Show all profiles as starting quick-jump suggestions when query is empty.
            self.page
                .switcher
                .iter()
                .map(|e| SearchRow {
                    profile: e.name.clone(),
                    profile_title: e.title.clone(),
                    section: "Profile".to_string(),
                    item_id: None,
                    text: e.title.clone(),
                })
                .collect()
        } else {
            let titles: std::collections::HashMap<String, String> = self
                .page
                .switcher
                .iter()
                .map(|e| (e.name.clone(), e.title.clone()))
                .collect();
            self.vault
                .search_filtered(&query)
                .unwrap_or_default()
                .into_iter()
                .map(|h| {
                    let pt = titles
                        .get(&h.profile)
                        .cloned()
                        .unwrap_or_else(|| h.profile.clone());
                    SearchRow {
                        profile: h.profile,
                        profile_title: pt,
                        section: h.section,
                        item_id: h.id,
                        text: h.text,
                    }
                })
                .collect()
        };
        self.search_rows = hits;
        self.search_selected = 0;
        cx.notify();
    }

    fn pick_search_row(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.search_rows.get(idx).cloned() else {
            return;
        };
        self.search_open = false;
        self.navigate_to(&row.profile, true, cx);
        if let Some(id) = row.item_id {
            self.open_item_id = Some(id);
        }
        self.focus_handle.focus(window);
        cx.notify();
    }

    fn pick_selected_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_search_row(self.search_selected, window, cx);
    }

    fn begin_edit_when(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let initial = self.page.when.clone();
        self.start_editor(EditTarget::When, initial, window, cx);
    }

    fn begin_edit_row(
        &mut self,
        row_id: String,
        source: RowSource,
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_editor(EditTarget::Row { row_id, source }, initial, window, cx);
    }

    fn start_editor(
        &mut self,
        target: EditTarget,
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            let mut s = InputState::new(window, cx);
            s.set_value(initial, window, cx);
            s
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        let sub = cx.subscribe_in(&input, window, |this, _, ev, window, cx| match ev {
            InputEvent::PressEnter { secondary: true } => this.save_edit(window, cx),
            InputEvent::Change if this.edit_error.is_some() => {
                this.edit_error = None;
                cx.notify();
            }
            _ => {}
        });
        self.edit_target = Some(target);
        self.edit_input = Some(input);
        self.edit_error = None;
        self._edit_sub = Some(sub);
        self.confirm_remove_id = None;
        self.move_picker_id = None;
        cx.notify();
    }

    fn cancel_edit_silent(&mut self) {
        self.edit_target = None;
        self.edit_input = None;
        self.edit_error = None;
        self._edit_sub = None;
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_edit_silent();
        self.focus_handle.focus(window);
        cx.notify();
    }

    fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(target), Some(input)) = (self.edit_target.clone(), self.edit_input.clone())
        else {
            return;
        };
        let value = input.read(cx).value().to_string();
        let result = match target {
            EditTarget::When => self
                .vault
                .edit_profile_when(&self.page.profile_name, &value),
            EditTarget::Row { source, .. } => match source {
                RowSource::Item { id, .. } => self.vault.edit_item(&id, &value),
                RowSource::ProfileBullet {
                    profile,
                    section,
                    index,
                    ..
                } => self
                    .vault
                    .edit_profile_bullet(&profile, &section, index, Some(&value)),
                RowSource::ProfileLink { .. } => return,
            },
        };
        match result {
            Ok(saved) => {
                self.cancel_edit_silent();
                self.reload_from_vault(cx);
                self.focus_handle.focus(window);
                self.push_toast(
                    saved.message.trim_end_matches('.').to_string(),
                    saved.op.as_ref().map(|_| "Undo".to_string()),
                    saved.op,
                    cx,
                );
            }
            Err(e) => {
                self.edit_error = Some(e.to_string());
                cx.notify();
            }
        }
    }

    fn handle_keep(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.vault.keep(id) {
            Ok(saved) => {
                if self.open_item_id.as_deref() == Some(id) {
                    self.open_item_id = None;
                }
                self.reload_from_vault(cx);
                self.push_toast(
                    saved.message.trim_end_matches('.').to_string(),
                    saved.op.as_ref().map(|_| "Undo".to_string()),
                    saved.op,
                    cx,
                );
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    fn handle_discard(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.vault.discard(id) {
            Ok(saved) => {
                if self.open_item_id.as_deref() == Some(id) {
                    self.open_item_id = None;
                }
                self.reload_from_vault(cx);
                self.push_toast(
                    saved.message.trim_end_matches('.').to_string(),
                    saved.op.as_ref().map(|_| "Undo".to_string()),
                    saved.op,
                    cx,
                );
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    fn handle_undo_item(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.vault.undo(Some(id)) {
            Ok(res) => {
                if self.open_item_id.as_deref() == Some(id) {
                    self.open_item_id = None;
                }
                self.reload_from_vault(cx);
                self.push_toast(
                    "Undone".to_string(),
                    Some("Redo".to_string()),
                    Some(res.op),
                    cx,
                );
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    fn handle_toast_undo(&mut self, toast_id: u64, op: &str, cx: &mut Context<Self>) {
        self.toasts.retain(|t| t.id != toast_id);
        match self.vault.undo(Some(op)) {
            Ok(_) => {
                self.reload_from_vault(cx);
                self.push_toast("Restored".to_string(), None, None, cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    fn handle_remove_click(&mut self, row_id: &str, source: &RowSource, cx: &mut Context<Self>) {
        if self.confirm_remove_id.as_deref() != Some(row_id) {
            let id_owned = row_id.to_string();
            self.confirm_remove_id = Some(id_owned.clone());
            cx.notify();
            // Inline confirm expires after 3 s.
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let _ = this.update(cx, |view, cx| {
                    if view.confirm_remove_id.as_deref() == Some(id_owned.as_str()) {
                        view.confirm_remove_id = None;
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        }

        self.confirm_remove_id = None;
        let result = match source {
            RowSource::Item { id, .. } => self.vault.remove_item(id),
            RowSource::ProfileBullet {
                profile,
                section,
                index,
                ..
            } => self
                .vault
                .edit_profile_bullet(profile, section, *index, None),
            RowSource::ProfileLink { .. } => return,
        };
        match result {
            Ok(saved) => {
                self.open_item_id = None;
                self.reload_from_vault(cx);
                self.push_toast(
                    saved.message.trim_end_matches('.').to_string(),
                    saved.op.as_ref().map(|_| "Undo".to_string()),
                    saved.op,
                    cx,
                );
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    fn handle_move(&mut self, id: &str, target_profile: &str, cx: &mut Context<Self>) {
        self.move_picker_id = None;
        match self.vault.move_item(id, target_profile) {
            Ok(saved) => {
                self.open_item_id = None;
                self.reload_from_vault(cx);
                self.push_toast(
                    saved.message.trim_end_matches('.').to_string(),
                    saved.op.as_ref().map(|_| "Undo".to_string()),
                    saved.op,
                    cx,
                );
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    fn toggle_review(&mut self, cx: &mut Context<Self>) {
        self.review_mode = !self.review_mode;
        self.open_item_id = None;
        self.closing_item_id = None;
        cx.notify();
    }

    fn set_appearance(&mut self, app: Appearance, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.appearance = app;
        self.theme_mode = app.resolve(platform::windows_prefers_dark());
        self.persist_settings();
        self.apply_theme_everywhere(window, cx);
    }

    fn set_scale(&mut self, scale: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.ui_scale = scale.clamp(0.90, 1.50);
        self.persist_settings();
        self.apply_theme_everywhere(window, cx);
    }

    fn step_scale(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let cur_idx = SCALE_STEPS
            .iter()
            .position(|&s| (s - self.settings.ui_scale).abs() < 0.04)
            .unwrap_or(1) as isize;
        let next = (cur_idx + delta).clamp(0, (SCALE_STEPS.len() - 1) as isize) as usize;
        self.set_scale(SCALE_STEPS[next], window, cx);
    }

    fn change_hotkey(&mut self, spec: &str, cx: &mut Context<Self>) {
        if let Some(ref handle) = self.hotkey_handle {
            match handle.rebind(spec.to_string()) {
                Ok(()) => {
                    self.settings.hotkey = spec.to_string();
                    self.hotkey_error = None;
                    self.persist_settings();
                    self.push_toast(format!("Hotkey set to {spec}"), None, None, cx);
                }
                Err(e) => {
                    self.hotkey_error = Some(e);
                    cx.notify();
                }
            }
        } else {
            self.settings.hotkey = spec.to_string();
            self.hotkey_error = None;
            self.persist_settings();
            cx.notify();
        }
    }

    fn toggle_start_at_login(&mut self, cx: &mut Context<Self>) {
        let next = !self.settings.start_at_login;
        match platform::set_start_at_login(next) {
            Ok(()) => {
                self.settings.start_at_login = next;
                self.persist_settings();
                cx.notify();
            }
            Err(e) => self.push_toast(e, None, None, cx),
        }
    }

    fn copy_agent_text(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.page.rendered_text.clone()));
        self.copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |view, cx| {
                view.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn copy_main_and_current(&mut self, cx: &mut Context<Self>) {
        let mut combined = String::new();
        if let Ok(main_p) = self.vault.load("main")
            && let Ok(text) = self.vault.render(&main_p)
        {
            combined.push_str(&text);
        }
        if self.page.profile_name != "main" {
            if !combined.is_empty() {
                combined.push('\n');
            }
            combined.push_str(&self.page.rendered_text);
        }
        cx.write_to_clipboard(ClipboardItem::new_string(combined));
        self.push_toast(
            format!("Copied Main and {}", self.page.title),
            None,
            None,
            cx,
        );
    }

    fn open_external_current(&mut self, cx: &mut Context<Self>) {
        let path = self
            .open_item_id
            .as_deref()
            .and_then(|id| {
                self.page
                    .flat_rows()
                    .into_iter()
                    .find(|r| r.id == id)
                    .and_then(|r| r.file_path().cloned())
            })
            .unwrap_or_else(|| self.page.profile_path.clone());
        if let Err(e) = platform::open_in_external_editor(&path) {
            self.push_toast(e, None, None, cx);
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;

        // While Search overlay is open, handle its navigation keys first.
        if self.search_open {
            match key {
                "escape" => {
                    self.close_search(window, cx);
                    return;
                }
                "down" => {
                    self.keyboard_focus = true;
                    if !self.search_rows.is_empty() {
                        self.search_selected = (self.search_selected + 1) % self.search_rows.len();
                        cx.notify();
                    }
                    return;
                }
                "up" => {
                    self.keyboard_focus = true;
                    if !self.search_rows.is_empty() {
                        self.search_selected = (self.search_selected + self.search_rows.len() - 1)
                            % self.search_rows.len();
                        cx.notify();
                    }
                    return;
                }
                "enter" => {
                    self.pick_selected_search(window, cx);
                    return;
                }
                _ => return,
            }
        }

        // While editing inline, only handle Esc and Ctrl+Enter.
        if self.edit_target.is_some() {
            if key == "escape" {
                self.cancel_edit(window, cx);
            } else if key == "enter" && mods.control {
                self.save_edit(window, cx);
            }
            return;
        }

        if mods.control && mods.shift {
            match key.to_ascii_lowercase().as_str() {
                "d" => {
                    let next = match self.theme_mode {
                        ThemeMode::Day => Appearance::Night,
                        ThemeMode::Night => Appearance::Day,
                    };
                    self.set_appearance(next, window, cx);
                    return;
                }
                "c" => {
                    self.copy_main_and_current(cx);
                    return;
                }
                "e" => {
                    self.open_external_current(cx);
                    return;
                }
                _ => {}
            }
        }

        if mods.control && !mods.alt && !mods.shift {
            match key {
                "k" | "K" => {
                    self.open_search(window, cx);
                    return;
                }
                "n" | "N" => {
                    if let Some(ref cb) = self.on_open_capture {
                        let preferred = if self.active_page == ActivePage::Home {
                            None
                        } else {
                            Some(self.page.profile_name.clone())
                        };
                        cb(preferred, cx);
                    }
                    return;
                }
                "b" | "B" => {
                    if self.active_page == ActivePage::Profile
                        || self.active_page == ActivePage::AgentView
                    {
                        self.keyboard_focus = true;
                        self.toggle_agent_view(cx);
                    }
                    return;
                }
                "p" | "P" => {
                    self.keyboard_focus = true;
                    self.toggle_menu(cx);
                    return;
                }
                "," => {
                    self.open_settings(cx);
                    return;
                }
                "=" | "+" => {
                    self.step_scale(1, window, cx);
                    return;
                }
                "-" => {
                    self.step_scale(-1, window, cx);
                    return;
                }
                "0" => {
                    self.set_scale(1.0, window, cx);
                    return;
                }
                "enter" => {
                    // Ctrl+Enter keeps the open reviewable item.
                    if let Some(id) = self.open_item_id.clone() {
                        self.handle_keep(&id, cx);
                    }
                    return;
                }
                _ => {}
            }
        }

        if mods.alt && !mods.control && key == "left" {
            self.keyboard_focus = true;
            self.go_back(cx);
            return;
        }

        // Single-key shortcuts on the profile page.
        if !mods.control && !mods.alt && self.active_page == ActivePage::Profile && !self.menu_open
        {
            if key.eq_ignore_ascii_case("e")
                && let Some(open_id) = self.open_item_id.clone()
                && let Some(row) = self
                    .page
                    .flat_rows()
                    .into_iter()
                    .find(|r| r.id == open_id)
                    .cloned()
                && row.link_target.is_none()
            {
                self.begin_edit_row(row.id, row.source, row.edit_text, window, cx);
                return;
            }
            if key == "delete"
                && let Some(open_id) = self.open_item_id.clone()
                && let Some(row) = self
                    .page
                    .flat_rows()
                    .into_iter()
                    .find(|r| r.id == open_id)
                    .cloned()
                && row.link_target.is_none()
            {
                self.handle_remove_click(&row.id, &row.source, cx);
                return;
            }
        }

        match key {
            "escape" => {
                self.keyboard_focus = true;
                if self.menu_open {
                    self.menu_open = false;
                    cx.notify();
                } else if matches!(
                    self.active_page,
                    ActivePage::Settings | ActivePage::Plugin(_) | ActivePage::AgentView
                ) {
                    self.go_back(cx);
                } else if self.review_mode {
                    self.review_mode = false;
                    cx.notify();
                } else if self.open_item_id.is_some() {
                    self.close_open_item_animated(cx);
                } else if self.active_page == ActivePage::Profile {
                    self.go_back(cx);
                }
            }
            "right" | "down" => {
                self.keyboard_focus = true;
                if self.menu_open && key == "down" {
                    let count = self.page.switcher.len();
                    if count > 0 {
                        self.menu_focused = (self.menu_focused + 1) % count;
                        cx.notify();
                    }
                } else if self.active_page == ActivePage::Home {
                    let count = self.home.profiles.len();
                    if count > 0 {
                        self.home_focused = Some(match self.home_focused {
                            None => 0,
                            Some(i) => (i + 1).min(count - 1),
                        });
                        cx.notify();
                    }
                } else if self.active_page == ActivePage::Profile && key == "down" {
                    let count = self.page.flat_rows().len();
                    if count > 0 {
                        self.focused_row = Some(match self.focused_row {
                            None => 0,
                            Some(i) => (i + 1).min(count - 1),
                        });
                        cx.notify();
                    }
                }
            }
            "left" | "up" => {
                self.keyboard_focus = true;
                if self.menu_open && key == "up" {
                    let count = self.page.switcher.len();
                    if count > 0 {
                        self.menu_focused = (self.menu_focused + count - 1) % count;
                        cx.notify();
                    }
                } else if self.active_page == ActivePage::Home {
                    let count = self.home.profiles.len();
                    if count > 0 {
                        self.home_focused = Some(match self.home_focused {
                            None => 0,
                            Some(i) => i.saturating_sub(1),
                        });
                        cx.notify();
                    }
                } else if self.active_page == ActivePage::Profile && key == "up" {
                    let count = self.page.flat_rows().len();
                    if count > 0 {
                        self.focused_row = Some(match self.focused_row {
                            None => 0,
                            Some(i) => i.saturating_sub(1),
                        });
                        cx.notify();
                    }
                }
            }
            "enter" => {
                self.keyboard_focus = true;
                if self.menu_open {
                    if let Some(entry) = self.page.switcher.get(self.menu_focused).cloned() {
                        self.navigate_to(&entry.name, true, cx);
                    }
                } else if self.active_page == ActivePage::Home {
                    if let Some(idx) = self.home_focused
                        && let Some(prof) = self.home.profiles.get(idx).cloned()
                    {
                        self.navigate_to(&prof.name, false, cx);
                    }
                } else if self.active_page == ActivePage::AgentView {
                    self.copy_agent_text(cx);
                } else if let Some(idx) = self.focused_row
                    && let Some(row) = self.page.flat_rows().get(idx).copied()
                {
                    if let Some(target) = row.link_target.clone() {
                        self.navigate_to(&target, true, cx);
                    } else {
                        let id = row.id.clone();
                        self.toggle_item(&id, cx);
                    }
                }
            }
            _ => {}
        }
    }

    fn render_row(
        &self,
        row: &RowData,
        flat_index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let pal = self.theme_mode.palette();

        // If this row is currently being edited in place, render the InlineEditor.
        if let Some(EditTarget::Row { row_id, .. }) = &self.edit_target
            && row_id == &row.id
            && let Some(input) = &self.edit_input
        {
            return InlineEditor::new(row.id.clone(), pal, input.clone())
                .error(self.edit_error.clone())
                .on_save(cx.listener(|this, _, window, cx| this.save_edit(window, cx)))
                .on_cancel(cx.listener(|this, _, window, cx| this.cancel_edit(window, cx)))
                .into_any_element();
        }

        let is_open = self.open_item_id.as_deref() == Some(row.id.as_str())
            || (self.review_mode && row.needs_review());
        let is_closing = !is_open && self.closing_item_id.as_deref() == Some(row.id.as_str());
        let is_focused = self.keyboard_focus
            && !self.menu_open
            && !self.search_open
            && self.focused_row == Some(flat_index);

        let opened = if (is_open || is_closing) && row.link_target.is_none() {
            let row_id_edit = row.id.clone();
            let row_source_edit = row.source.clone();
            let row_edit_text = row.edit_text.clone();
            let row_id_move = row.id.clone();
            let row_id_remove = row.id.clone();
            let row_source_remove = row.source.clone();
            let row_id_keep = row.id.clone();
            let row_id_undo = row.id.clone();
            let row_id_discard = row.id.clone();
            let shot_open = row.screenshot.clone();

            let move_targets =
                (self.move_picker_id.as_deref() == Some(row.id.as_str())).then(|| {
                    self.page
                        .switcher
                        .iter()
                        .filter(|e| e.name != self.page.profile_name)
                        .map(|e| (e.name.clone(), e.title.clone()))
                        .collect::<Vec<_>>()
                });
            let row_id_move_pick = row.id.clone();

            let mut item_el = OpenedItem::new(row.id.clone(), pal, row.details_line.clone())
                .exact_time(row.exact_time.clone())
                .user_said(row.user_said.clone())
                .why(row.why.clone())
                .screenshot(row.screenshot.clone())
                .actions(row.review_actions(self.review_mode))
                .can_move(row.can_move())
                .confirming_remove(self.confirm_remove_id.as_deref() == Some(row.id.as_str()))
                .move_targets(move_targets)
                .closing(is_closing)
                .reduce_motion(self.reduce_motion)
                .on_edit(cx.listener(move |this, _, window, cx| {
                    this.begin_edit_row(
                        row_id_edit.clone(),
                        row_source_edit.clone(),
                        row_edit_text.clone(),
                        window,
                        cx,
                    );
                }))
                .on_toggle_move(cx.listener(move |this, _, _, cx| {
                    if this.move_picker_id.as_deref() == Some(row_id_move.as_str()) {
                        this.move_picker_id = None;
                    } else {
                        this.move_picker_id = Some(row_id_move.clone());
                    }
                    cx.notify();
                }))
                .on_move_to(cx.listener(move |this, target, _, cx| {
                    this.handle_move(&row_id_move_pick, target, cx);
                }))
                .on_remove(cx.listener(move |this, _, _, cx| {
                    this.handle_remove_click(&row_id_remove, &row_source_remove, cx);
                }))
                .on_keep(cx.listener(move |this, _, _, cx| {
                    this.handle_keep(&row_id_keep, cx);
                }))
                .on_undo(cx.listener(move |this, _, _, cx| {
                    this.handle_undo_item(&row_id_undo, cx);
                }))
                .on_discard(cx.listener(move |this, _, _, cx| {
                    this.handle_discard(&row_id_discard, cx);
                }));

            if let Some(shot_path) = shot_open {
                item_el = item_el.on_open_screenshot(cx.listener(move |this, _, _, cx| {
                    if let Err(e) = platform::open_in_external_editor(&shot_path) {
                        this.push_toast(e, None, None, cx);
                    }
                }));
            }
            Some(item_el.into_any_element())
        } else {
            None
        };

        let link_target = row.link_target.clone();
        let row_id = row.id.clone();

        ItemRow::new(
            ("item-row", flat_index),
            pal,
            row.lead.clone(),
            row.text.clone(),
        )
        .thumbnail(row.thumbnail.clone())
        .show_dot(row.needs_review())
        .focused(is_focused)
        .opened_body(opened)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.keyboard_focus = false;
            this.focused_row = Some(flat_index);
            if let Some(target) = &link_target {
                this.navigate_to(target, true, cx);
            } else {
                this.toggle_item(&row_id, cx);
            }
        }))
        .into_any_element()
    }
}

/// Finds a stable installed `inl.exe` (PATH, `%USERPROFILE%\.cargo\bin`, or non-target sibling).
/// Never returns an executable inside a Cargo `target/debug` or `target/release` directory.
fn find_stable_inl_exe() -> Option<PathBuf> {
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("inl.exe");
            if candidate.is_file() && !setup::is_cargo_target_path(&candidate) {
                return Some(candidate);
            }
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE") {
        let cargo_inl = PathBuf::from(home)
            .join(".cargo")
            .join("bin")
            .join("inl.exe");
        if cargo_inl.is_file() && !setup::is_cargo_target_path(&cargo_inl) {
            return Some(cargo_inl);
        }
    }
    if let Ok(cur) = std::env::current_exe()
        && let Some(dir) = cur.parent()
    {
        let sibling = dir.join("inl.exe");
        if sibling.is_file() && !setup::is_cargo_target_path(&sibling) {
            return Some(sibling);
        }
    }
    None
}

fn check_claude_connected() -> bool {
    let paths = ClaudePaths::default_paths();
    let Some(hook_exe) = setup::claude_code_hook_exe(&paths) else {
        return false;
    };
    setup::claude_code(&paths, &hook_exe, true)
        .map(|p| p.is_empty())
        .unwrap_or(false)
}

impl Focusable for MainWindow {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for MainWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = self.theme_mode.palette();

        let (crumb_p, crumb_c) = match &self.active_page {
            ActivePage::Home | ActivePage::Plugin(_) => (String::new(), "Inline".to_string()),
            ActivePage::Settings => (String::new(), "Settings".to_string()),
            ActivePage::Profile | ActivePage::AgentView => (
                self.page.crumb_parents.clone(),
                self.page.crumb_current.clone(),
            ),
        };

        let is_home = self.active_page == ActivePage::Home;
        let show_agent_view = matches!(
            self.active_page,
            ActivePage::Profile | ActivePage::AgentView
        );
        let show_back = self.active_page == ActivePage::Settings;

        // Top-bar tabs appear when plugins declare tabs on Home or plugin tabs.
        let mut top_tabs = Vec::new();
        if matches!(self.active_page, ActivePage::Home | ActivePage::Plugin(_)) {
            let plugin_tabs: Vec<TopBarTab> = self
                .home
                .plugins
                .iter()
                .filter_map(|p| {
                    let t = p.tab.as_ref()?;
                    Some(TopBarTab {
                        id: p.id.clone(),
                        label: t.label.clone(),
                        active: self.active_page == ActivePage::Plugin(p.id.clone()),
                        attention_dot: p.has_attention(),
                    })
                })
                .collect();
            if !plugin_tabs.is_empty() {
                top_tabs.push(TopBarTab {
                    id: "home".to_string(),
                    label: "Home".to_string(),
                    active: is_home,
                    attention_dot: false,
                });
                top_tabs.extend(plugin_tabs);
            }
        }

        let mut top_bar = TopBar::new(
            pal,
            crumb_p,
            crumb_c,
            self.active_page == ActivePage::AgentView,
        )
        .show_search(!is_home)
        .show_agent_view(show_agent_view)
        .tabs(top_tabs)
        .on_select_tab(cx.listener(|this, tab_id, _, cx| {
            this.keyboard_focus = false;
            if tab_id == "home" {
                this.go_home(cx);
            } else {
                this.open_plugin(tab_id, cx);
            }
        }))
        .on_toggle_menu(cx.listener(|this, _, _, cx| {
            this.keyboard_focus = false;
            this.toggle_menu(cx);
        }))
        .on_open_search(cx.listener(|this, _, window, cx| {
            this.keyboard_focus = false;
            this.open_search(window, cx);
        }))
        .on_toggle_agent(cx.listener(|this, _, _, cx| {
            this.keyboard_focus = false;
            this.toggle_agent_view(cx);
        }));
        if show_back {
            top_bar = top_bar.on_back(cx.listener(|this, _, _, cx| {
                this.keyboard_focus = false;
                this.go_back(cx);
            }));
        }

        let content = match &self.active_page {
            ActivePage::Home => {
                let focused_profile = (self.keyboard_focus && !self.menu_open && !self.search_open)
                    .then_some(self.home_focused)
                    .flatten();
                let expanded_profile = self.hovered_profile.or(focused_profile);
                PageFrame::new(self.scroll_handle.clone()).child(
                    HomePage::new(
                        pal,
                        self.home.profiles.clone(),
                        self.home.plugins.clone(),
                        self.home.notice.clone(),
                        self.claude_connected,
                        self.reduce_motion,
                    )
                    .expanded_profile(expanded_profile)
                    .focused_profile(focused_profile)
                    .on_hover_profile(cx.listener(|this, payload: &(usize, bool), _, cx| {
                        let (idx, hovered) = *payload;
                        if hovered {
                            if this.hovered_profile != Some(idx) {
                                this.hovered_profile = Some(idx);
                                cx.notify();
                            }
                        } else if this.hovered_profile == Some(idx) {
                            this.hovered_profile = None;
                            cx.notify();
                        }
                    }))
                    .on_open_profile(cx.listener(|this, name, _, cx| {
                        this.keyboard_focus = false;
                        this.navigate_to(name, false, cx);
                    }))
                    .on_open_plugin_tab(cx.listener(|this, id, _, cx| {
                        this.keyboard_focus = false;
                        this.open_plugin(id, cx);
                    }))
                    .on_plugin_action(cx.listener(|this, payload: &(String, String), _, cx| {
                        this.keyboard_focus = false;
                        this.handle_plugin_action(&payload.0, &payload.1, cx);
                    }))
                    .on_review_notice(cx.listener(|this, name, _, cx| {
                        this.keyboard_focus = false;
                        this.review_profile_from_home(name, cx);
                    }))
                    .on_open_search(cx.listener(|this, _, window, cx| {
                        this.keyboard_focus = false;
                        this.open_search(window, cx);
                    }))
                    .on_open_capture(cx.listener(|this, _, _, cx| {
                        this.keyboard_focus = false;
                        if let Some(ref cb) = this.on_open_capture {
                            cb(None, cx);
                        }
                    }))
                    .on_open_settings(cx.listener(|this, _, _, cx| {
                        this.keyboard_focus = false;
                        this.open_settings(cx);
                    })),
                )
            }

            ActivePage::Plugin(plugin_id) => {
                let plugin = self
                    .home
                    .plugins
                    .iter()
                    .find(|p| &p.id == plugin_id)
                    .cloned();
                let mut frame = PageFrame::new(self.scroll_handle.clone());
                if let Some(p) = plugin {
                    frame = frame.child(PluginTabPage::new(pal, p).on_action(cx.listener(
                        |this, payload: &(String, String), _, cx| {
                            this.keyboard_focus = false;
                            this.handle_plugin_action(&payload.0, &payload.1, cx);
                        },
                    )));
                }
                frame
            }

            ActivePage::AgentView => PageFrame::new(self.scroll_handle.clone()).child(
                AgentView::new(
                    pal,
                    self.page.profile_name.clone(),
                    self.page.rendered_text.clone(),
                    self.page.tokens,
                    self.page.budget,
                    self.copied,
                )
                .copy_focused(self.keyboard_focus && !self.menu_open && !self.search_open)
                .on_copy(cx.listener(|this, _, _, cx| {
                    this.keyboard_focus = false;
                    this.copy_agent_text(cx);
                })),
            ),

            ActivePage::Settings => {
                let data = SettingsViewData {
                    hotkey: self.settings.hotkey.clone(),
                    hotkey_error: self.hotkey_error.clone(),
                    start_at_login: self.settings.start_at_login,
                    appearance: self.settings.appearance,
                    ui_scale: self.settings.ui_scale,
                    vault_path: self.vault.root().display().to_string(),
                    claude_connected: self.claude_connected,
                    claude_preview: self.claude_preview.clone(),
                    claude_error: self.claude_error.clone(),
                };
                PageFrame::new(self.scroll_handle.clone()).child(
                    SettingsPage::new(pal, data)
                        .on_hotkey(cx.listener(|this, spec, _, cx| this.change_hotkey(spec, cx)))
                        .on_toggle_login(cx.listener(|this, _, _, cx| {
                            this.toggle_start_at_login(cx);
                        }))
                        .on_appearance(cx.listener(|this, app: &Appearance, window, cx| {
                            this.set_appearance(*app, window, cx);
                        }))
                        .on_scale(cx.listener(|this, sc: &f32, window, cx| {
                            this.set_scale(*sc, window, cx);
                        }))
                        .on_open_vault(cx.listener(|this, _, _, cx| {
                            if let Err(e) = platform::reveal_in_explorer(this.vault.root()) {
                                this.push_toast(e, None, None, cx);
                            }
                        }))
                        .on_claude_preview(cx.listener(|this, _, _, cx| {
                            let paths = ClaudePaths::default_paths();
                            let Some(exe) = find_stable_inl_exe() else {
                                this.claude_preview = None;
                                this.claude_error = Some(
                                    "Install inl first (cargo install --path crates/inl) — Inline won't link Claude Code to a Cargo target folder."
                                        .to_string(),
                                );
                                cx.notify();
                                return;
                            };
                            match setup::claude_code(&paths, &exe, true) {
                                Ok(plan) if plan.is_empty() => {
                                    this.claude_connected = true;
                                    this.claude_preview = None;
                                    this.claude_error = None;
                                }
                                Ok(plan) => {
                                    this.claude_preview = Some(plan.describe());
                                    this.claude_error = None;
                                }
                                Err(e) => {
                                    this.claude_error = Some(e.to_string());
                                }
                            }
                            cx.notify();
                        }))
                        .on_claude_apply(cx.listener(|this, _, _, cx| {
                            let paths = ClaudePaths::default_paths();
                            let Some(exe) = find_stable_inl_exe() else {
                                this.claude_error = Some(
                                    "Install inl first (cargo install --path crates/inl) — Inline won't link Claude Code to a Cargo target folder."
                                        .to_string(),
                                );
                                cx.notify();
                                return;
                            };
                            match setup::claude_code(&paths, &exe, true).and_then(|p| p.apply()) {
                                Ok(_) => {
                                    this.claude_connected = true;
                                    this.claude_preview = None;
                                    this.claude_error = None;
                                    this.push_toast("Connected Claude Code".into(), None, None, cx);
                                }
                                Err(e) => {
                                    this.claude_error = Some(e.to_string());
                                    cx.notify();
                                }
                            }
                        }))
                        .on_claude_cancel(cx.listener(|this, _, _, cx| {
                            this.claude_preview = None;
                            this.claude_error = None;
                            cx.notify();
                        }))
                        .on_copy_mcp(cx.listener(|this, _, _, cx| {
                            let exe = setup::claude_code_hook_exe(&ClaudePaths::default_paths())
                                .filter(|p| !setup::is_cargo_target_path(p))
                                .or_else(find_stable_inl_exe)
                                .unwrap_or_else(|| PathBuf::from("inl"));
                            let snippet = setup::mcp_snippet(&exe);
                            cx.write_to_clipboard(ClipboardItem::new_string(snippet));
                            this.push_toast("Copied MCP config snippet".into(), None, None, cx);
                        }))
                        .on_copy_agents(cx.listener(|this, _, _, cx| {
                            let exe = setup::claude_code_hook_exe(&ClaudePaths::default_paths())
                                .filter(|p| !setup::is_cargo_target_path(p))
                                .or_else(find_stable_inl_exe)
                                .unwrap_or_else(|| PathBuf::from("inl"));
                            let block = setup::agents_block(&setup::inl_command(&exe));
                            cx.write_to_clipboard(ClipboardItem::new_string(block));
                            this.push_toast("Copied AGENTS.md block".into(), None, None, cx);
                        })),
                )
            }

            ActivePage::Profile => {
                let editing_when = matches!(self.edit_target, Some(EditTarget::When));
                let when_editor = if editing_when && let Some(input) = &self.edit_input {
                    Some(
                        InlineEditor::new("when-editor", pal, input.clone())
                            .error(self.edit_error.clone())
                            .on_save(cx.listener(|this, _, window, cx| this.save_edit(window, cx)))
                            .on_cancel(
                                cx.listener(|this, _, window, cx| this.cancel_edit(window, cx)),
                            )
                            .into_any_element(),
                    )
                } else {
                    None
                };
                let subtitle = if editing_when {
                    None
                } else {
                    Some(self.page.when.clone().into())
                };
                let on_edit_when = if editing_when {
                    None
                } else {
                    Some(Box::new(cx.listener(|this, _, window, cx| {
                        this.begin_edit_when(window, cx);
                    })) as crate::components::ClickHandler)
                };

                let mut frame =
                    PageFrame::new(self.scroll_handle.clone()).child(page::page_header(
                        self.page.title.clone(),
                        subtitle,
                        when_editor,
                        on_edit_when,
                        pal,
                    ));

                if let Some(err) = &self.page.load_error {
                    frame = frame.child(page::empty_state(err.clone(), pal));
                } else {
                    if let Some(notice) = &self.page.notice {
                        let label = if self.review_mode { "Done" } else { "Review" };
                        frame = frame.child(
                            NoticeLine::new(pal, notice.sentence.clone(), label).on_action(
                                cx.listener(|this, _, _, cx| {
                                    this.keyboard_focus = false;
                                    this.toggle_review(cx);
                                }),
                            ),
                        );
                    }

                    if self.page.sections.is_empty() {
                        frame = frame.child(page::empty_state(
                            format!(
                                "Nothing in {} yet. Tell an agent \"add this as a rule\", or press Ctrl+N.",
                                self.page.title
                            ),
                            pal,
                        ));
                    } else {
                        let mut flat_idx = 0usize;
                        let mut section_els = Vec::with_capacity(self.page.sections.len());
                        for sec in &self.page.sections {
                            let mut rows = Vec::with_capacity(sec.rows.len());
                            for row in &sec.rows {
                                rows.push(self.render_row(row, flat_idx, cx));
                                flat_idx += 1;
                            }
                            section_els.push(
                                SectionBlock::new(sec.label.clone(), pal, rows).into_any_element(),
                            );
                        }
                        frame = frame.children(section_els);
                    }
                }
                frame
            }
        };

        let menu_focused = self.keyboard_focus.then_some(self.menu_focused);
        let query_empty = self.search_input.read(cx).value().trim().is_empty();

        // Keep `track_focus` on the content area below `TopBar` rather than the outer root so
        // GPUI's focus-transfer MouseDown handler never calls `prevent_default()` on `HTCAPTION`
        // drags/double-clicks in the titlebar. Key events still bubble up to `on_key_down` here.
        let body = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            .child(content);

        div()
            .relative()
            .size_full()
            .bg(pal.bg)
            .text_color(pal.text)
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_key_down(cx.listener(Self::on_key_down))
            .child(top_bar)
            .child(body)
            .when(self.menu_open, |el| {
                let mut entries = self.page.switcher.clone();
                if self.active_page != ActivePage::Profile
                    && self.active_page != ActivePage::AgentView
                {
                    for e in &mut entries {
                        e.is_current = false;
                    }
                }
                el.child(
                    SwitcherMenu::new(pal, entries, self.reduce_motion)
                        .home_active(self.active_page == ActivePage::Home)
                        .focused_index(menu_focused)
                        .on_go_home(cx.listener(|this, _, _, cx| {
                            this.keyboard_focus = false;
                            this.go_home(cx);
                        }))
                        .on_select(cx.listener(|this, name, _, cx| {
                            this.keyboard_focus = false;
                            this.navigate_to(name, true, cx);
                        }))
                        .on_open_settings(cx.listener(|this, _, _, cx| {
                            this.keyboard_focus = false;
                            this.open_settings(cx);
                        }))
                        .on_dismiss(cx.listener(|this, _, _, cx| {
                            this.menu_open = false;
                            cx.notify();
                        })),
                )
            })
            .when(self.search_open, |el| {
                el.child(
                    SearchPanel::new(
                        pal,
                        self.search_input.clone(),
                        query_empty,
                        self.search_rows.clone(),
                        self.search_selected,
                        self.keyboard_focus,
                        self.reduce_motion,
                    )
                    .on_pick(cx.listener(|this, idx: &usize, window, cx| {
                        this.keyboard_focus = false;
                        this.pick_search_row(*idx, window, cx);
                    }))
                    .on_dismiss(cx.listener(|this, _, window, cx| {
                        this.close_search(window, cx);
                    })),
                )
            })
            .when(!self.toasts.is_empty(), |el| {
                el.child(
                    ToastStack::new(pal, self.toasts.clone(), self.reduce_motion).on_action(
                        cx.listener(|this, payload: &(u64, String), _, cx| {
                            this.handle_toast_undo(payload.0, &payload.1, cx);
                        }),
                    ),
                )
            })
    }
}
