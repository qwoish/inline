//! Main window view: Home, profile pages (Rules, Review, Agent view), plugin tabs, Search,
//! Settings and toasts, in the "Type" look.
//!
//! Composes only `crate::components` and `crate::theme`.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, ScrollHandle, Styled, Subscription, Window,
    div, prelude::FluentBuilder,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::setup::{self, ClaudePaths};
use inline_core::{ContentChange, ReviewStatus, Saved, Vault};

use crate::clipboard::ClipboardTracker;
use crate::components::{
    AgentLine, AgentSheet, Button, ButtonKind, CaptureKind, FloatAlign, HomePage, HotkeyNote,
    IndexHandler, InlineEditor, LineAnchors, MotionPrefs, NOTES_PLACEHOLDER, OpenedRule, PageFrame,
    PageHeader, PluginPage, ProfileMenu, ProfileSection, ProjectList, ProjectOverview, RequestPage,
    RuleRow, SearchPanel, SearchRow, Segmented, SettingsPage, SettingsViewData, StrHandler,
    SwitcherEntry, ToastItem, ToastStack, TopBar, TopBarAnchors, TopBarTab, WaitingLine,
    count_word, dismiss_layer, empty_state, float_at, sentence_case, sync_component_theme,
};
use crate::hotkey_tray::{AppEvent, HotkeySlot, HotkeyTrayHandle};
use crate::keys::{self, Hotkey, Mods};
use crate::model::{HomeModel, PageModel, RowData, RowSource};
use crate::needs::{NeedItem, NeedTarget, ProjectModel, RequestModel};
use crate::platform;
use crate::settings::{AppSettings, Appearance};
use crate::theme::{self, ThemeMode};
use crate::thumbs::ThumbCache;
use crate::views::capture_window::CaptureStart;

mod gallery;
mod notes;
mod projects;
mod saved;
mod tools;
mod workflows;

const SCALE_STEPS: [f32; 4] = [0.90, 1.0, 1.25, 1.5];

#[derive(Debug, Clone)]
pub struct LaunchOptions {
    pub profile: String,
    pub start_home: bool,
    pub sample_plugins: bool,
    /// Starts with every Tier 2 plugin off (`--no-plugins`).
    pub no_plugins: bool,
    pub start_hover_profile: Option<usize>,
    pub start_plugin_tab: Option<String>,
    /// Opens this Tier 1 tool (`--tool`), with this file in it (`--tool-file`).
    pub start_tool: Option<String>,
    pub start_tool_file: Option<String>,
    /// Opens Snip & mark up on this picture (`--markup`).
    pub start_markup: Option<String>,
    pub appearance_override: Option<Appearance>,
    pub scale_override: Option<f32>,
    pub open_index: Option<usize>,
    pub start_edit_index: Option<usize>,
    pub start_menu_open: bool,
    pub start_agent_view: bool,
    pub start_search_open: bool,
    pub start_search_query: Option<String>,
    pub start_settings_open: bool,
    pub start_review: bool,
    /// Opens Settings with the hotkey recorder listening (`--record-hotkey`).
    pub start_recording: bool,
    /// Records this key as if pressed (`--press-hotkey`), for screenshots of the result.
    pub press_hotkey: Option<String>,
    /// Opens this project's page (`--project`).
    pub start_project: Option<String>,
    pub start_project_folders: Vec<PathBuf>,
    pub start_project_commit: bool,
    pub offscreen_keys: Option<String>,
    /// With `--project`, opens its Agent view (`--project-agent`).
    pub start_project_agent: bool,
    /// Opens the first fix on the page (`--show-fix`), for screenshots.
    pub start_show_fix: bool,
    /// Opens a request for review by id, or `first` (`--request`).
    pub start_request: Option<String>,
    /// With `--request`, answers it as if its button were clicked (`--answer approve` or
    /// `send-back`), for checks and screenshots of the result.
    pub start_answer: Option<ReviewStatus>,
    /// Clicks the toast's Undo after this many milliseconds (`--undo-after`).
    pub undo_after_ms: Option<u64>,
    /// Opens the Notes tab on Notes (0) or Letters (1) (`--notes`, `--letters`).
    pub start_notes: Option<usize>,
    pub start_saved: bool,
    pub start_saved_item: Option<String>,
    pub start_workflows: bool,
    /// Opens a note or letter by id (`--note`), from the Notes tab, or from the project
    /// page with `--project`.
    pub start_note: Option<String>,
    /// With `--note` on a letter, shows What agents see (`--letter-agents`).
    pub start_letter_agents: bool,
    /// With `--note`, adds this as an entry through the add box (`--note-add`).
    pub start_note_add: Option<String>,
    /// With `--note`, pre-fills the add box without submitting (`--note-draft`).
    pub start_note_draft: Option<String>,
    /// With `--note`, edits this part in place (`--note-edit`; 0 is the text at the top).
    pub start_note_edit: Option<usize>,
    /// With `--note-edit`, sets the open editor's draft text (`--note-edit-text`).
    pub start_note_edit_text: Option<String>,
    /// With `--note-edit`, tries to save the open editor after this many milliseconds (`--note-edit-save-after`).
    pub start_note_edit_save_after_ms: Option<u64>,
    /// In an offscreen run, select a fresh entry after a rejected save and retry.
    pub start_note_edit_reselect: Option<usize>,
    /// With `--note`, opens its `…` menu (`--note-menu`).
    pub start_note_menu: bool,
    /// With `--note`, opens `Link…` with this typed (`--note-link`).
    pub start_note_link: Option<String>,
    /// Opens the profile on its Gallery view (`--gallery`).
    pub start_gallery: bool,
    /// Opens the Gallery with this 0-based photo selected (`--photo <n>`).
    pub start_photo: Option<usize>,
    /// Opens the in-place add photo card on the profile page (`--paste-photo <path>`).
    pub start_paste_photo: Option<PathBuf>,
    /// Optional pre-filled words for `--paste-photo` (`--paste-words`).
    pub start_paste_words: Option<String>,
    /// With `--paste-photo`, select Liked instead of Disliked (`--paste-liked`).
    pub start_paste_liked: bool,
    /// Opens Home with Needs you expanded (`--needs-expanded`).
    pub start_needs_expanded: bool,
    /// Prints the time to build/load Gallery thumbnails and exits (`--bench-gallery`).
    pub bench_gallery: bool,
    /// Runs the performance benchmarks on the open vault and exits (`--bench-4c`).
    pub bench_4c: bool,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            profile: "main".to_string(),
            start_home: true,
            sample_plugins: false,
            no_plugins: false,
            start_hover_profile: None,
            start_plugin_tab: None,
            start_tool: None,
            start_tool_file: None,
            start_markup: None,
            appearance_override: None,
            scale_override: None,
            open_index: None,
            start_edit_index: None,
            start_menu_open: false,
            start_agent_view: false,
            start_search_open: false,
            start_search_query: None,
            start_settings_open: false,
            start_review: false,
            start_recording: false,
            press_hotkey: None,
            start_project: None,
            start_project_folders: Vec::new(),
            start_project_commit: false,
            offscreen_keys: None,
            start_project_agent: false,
            start_show_fix: false,
            start_request: None,
            start_answer: None,
            undo_after_ms: None,
            start_notes: None,
            start_saved: false,
            start_saved_item: None,
            start_workflows: false,
            start_note: None,
            start_letter_agents: false,
            start_note_add: None,
            start_note_draft: None,
            start_note_edit: None,
            start_note_edit_text: None,
            start_note_edit_save_after_ms: None,
            start_note_edit_reselect: None,
            start_note_menu: false,
            start_note_link: None,
            start_gallery: false,
            start_photo: None,
            start_paste_photo: None,
            start_paste_words: None,
            start_paste_liked: false,
            start_needs_expanded: false,
            bench_gallery: false,
            bench_4c: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ActivePage {
    Home,
    Profile,
    Workflows,
    /// A profile's Gallery view (only when the profile has photos).
    Gallery,
    Plugin(String),
    AgentView,
    Settings,
    /// A project's Overview, by name.
    Project(String),
    NewProject,
    /// A project's Agent view.
    ProjectAgent(String),
    /// A request for review, by id.
    Request(String),
    /// The Notes tab.
    Notes,
    Saved,
    /// A note or letter, by id.
    Note(String),
    /// The open Tier 1 tool (`tools.open`).
    Tool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EditTarget {
    When {
        expected: String,
    },
    Row {
        row_id: String,
        source: RowSource,
        expected: String,
    },
    /// The open note's title.
    NoteTitle {
        id: String,
        expected: String,
    },
    /// One part of the open note: the text at the top, or a dated entry.
    NotePart {
        id: String,
        index: usize,
        expected: inline_core::NotePartEdit,
    },
}

#[derive(Clone, PartialEq, Eq)]
struct RemoveConfirmation {
    row_id: String,
    source: RowSource,
    started: Instant,
}

impl RemoveConfirmation {
    fn matches(&self, row_id: &str, source: &RowSource) -> bool {
        self.row_id == row_id && &self.source == source
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct InboxRuleRow {
    id: String,
    profile_title: String,
    by: String,
    text: String,
    is_proposed: bool,
}

pub type AppearanceSyncCallback = Rc<dyn Fn(ThemeMode, f32, &mut App) + 'static>;
pub type OpenCaptureCallback = Rc<dyn Fn(CaptureStart, &mut App) + 'static>;

pub struct MainWindow {
    vault: Vault,
    settings: AppSettings,
    settings_path: PathBuf,
    hotkey_handle: Option<Rc<HotkeyTrayHandle>>,
    /// A sentence under each hotkey's recorder: Show, then Snip.
    hotkey_notes: [Option<HotkeyNote>; 2],
    /// The hotkey being recorded; Settings shows "Press a key".
    recording: Option<HotkeySlot>,
    event_tx: async_channel::Sender<AppEvent>,
    hwnd: Option<isize>,
    on_appearance_changed: Option<AppearanceSyncCallback>,
    on_open_capture: Option<OpenCaptureCallback>,
    sample_plugins: bool,
    accepted_plugin_ids: Vec<String>,
    /// Started Tier 2 plugins, each with a tab.
    tier2: Vec<Box<dyn inline_ui::plugin::Running>>,
    /// Tier 1 plugins: the tool screens, the inbox rows and Settings › Plugins.
    tools: tools::ToolsUi,
    _tier2_subscriptions: Vec<gpui::Subscription>,
    /// Said once the window is up, such as a plugin turned off at launch.
    startup_notes: Vec<String>,
    home: HomeModel,
    page: PageModel,
    thumbs: ThumbCache,
    active_page: ActivePage,
    saved: saved::SavedUi,
    clipboard_allowed: bool,
    file_picker_allowed: bool,
    project_editor: Option<projects::ProjectEditor>,
    project_browse_pending: bool,
    workflows: workflows::WorkflowsUi,
    profile_add_anchor: crate::components::Anchor,
    profile_add_open: bool,
    recent: Vec<inline_core::Note>,
    return_page: ActivePage,
    home_focused: Option<usize>,
    /// Whether Home's Needs you list is expanded below the slim banner.
    inbox_open: bool,
    inbox_rules: std::collections::HashMap<String, Vec<InboxRuleRow>>,
    profiles_cache: Vec<inline_core::Profile>,
    plugin_view: usize,
    anchors: Rc<TopBarAnchors>,
    history: Vec<String>,
    open_item_id: Option<String>,
    closing_item_id: Option<String>,
    confirm_remove: Option<RemoveConfirmation>,
    move_picker_id: Option<String>,
    edit_target: Option<EditTarget>,
    edit_input: Option<Entity<InputState>>,
    edit_error: Option<String>,
    edit_conflict: bool,
    _edit_sub: Option<Subscription>,
    review_mode: bool,
    menu_open: bool,
    search_open: bool,
    search_input: Entity<InputState>,
    search_rows: Vec<SearchRow>,
    local_search: Option<inline_core::SearchSnapshot>,
    local_search_pending: bool,
    local_search_revision: u64,
    search_selected: usize,
    search_snapshot: Option<inline_core::SearchSnapshot>,
    _search_sub: Subscription,
    /// Cached project list and lightweight vault directory stamp for fast window activation.
    projects_cache: Vec<inline_core::Project>,
    vault_stamp: Option<VaultStamp>,
    reminder_date: String,
    reload_pending: bool,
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
    _activation_sub: Subscription,
    /// The open project page.
    project: Option<ProjectModel>,
    /// The open request page.
    request: Option<RequestModel>,
    /// The Needs you item (`account:<name>`) or project page (`project`) whose fix is open.
    open_fix: Option<String>,
    notes_input: Entity<InputState>,
    line_anchors: LineAnchors,
    /// The plan line `Show in plan` is flashing.
    hot_line: Option<usize>,
    gallery: gallery::GalleryUi,
    notes: notes::NotesUi,
}

pub struct MainWindowInit {
    pub settings: AppSettings,
    pub clipboard_allowed: bool,
    pub file_picker_allowed: bool,
    pub settings_path: PathBuf,
    pub hotkey_handle: Option<Rc<HotkeyTrayHandle>>,
    /// Where the hotkey recorder sends the key it catches.
    pub event_tx: async_channel::Sender<AppEvent>,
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
        cx.set_global(MotionPrefs {
            reduce: reduce_motion,
        });

        theme::apply_ui_scale(window, settings.ui_scale);
        sync_component_theme(theme_mode.palette(), settings.ui_scale, cx);

        cx.set_global(crate::first_party::knock_tab::KnockPath(
            inline_core::knock_exe(settings.knock_exe.as_deref()),
        ));
        cx.set_global(crate::first_party::Allowed {
            clipboard: init.clipboard_allowed,
            file_picker: init.file_picker_allowed,
        });
        let tier2 = crate::tier2::start(&vault, &mut settings, &settings_path, opts.no_plugins, cx);
        let weak = cx.weak_entity();
        let tier2_subscriptions = tier2
            .running
            .iter()
            .map(|r| {
                let weak = weak.clone();
                r.on_change(
                    cx,
                    Box::new(move |cx| {
                        let _ = weak.update(cx, |_, cx| cx.notify());
                    }),
                )
            })
            .collect();

        let thumbs = ThumbCache::default();
        let load_t0 = std::time::Instant::now();
        // Startup builds Home, the page and its lists from one read of the notes folder.
        let startup_batch = vault.read_batch();
        let vault_stamp = VaultStamp::capture(&vault);
        let reminder_date = crate::notes_model::local_date_in(0);
        let (home, loaded_profiles, projects_cache) =
            HomeModel::load_with_data(&vault, &thumbs, opts.sample_plugins, &[]);
        let page = PageModel::from_loaded_profiles_with_saved(
            &vault,
            &opts.profile,
            &thumbs,
            &loaded_profiles,
            Some(&home.saved),
        );
        let search_snapshot = Some(Vault::search_snapshot_from_profiles(&loaded_profiles));
        let load_elapsed = load_t0.elapsed();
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

        // Switching to another app while recording a hotkey cancels it. Coming back re-reads
        // the account checks, so a fix run in a terminal shows at once.
        let activation_sub = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.on_window_activated(cx);
            } else {
                this.cancel_recording(cx);
            }
        });
        let notes_input = cx.new(|cx| {
            InputState::new(window, cx)
                .auto_grow(theme::NOTES_MIN_ROWS, theme::NOTES_MAX_ROWS)
                .placeholder(NOTES_PLACEHOLDER)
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
        } else if (opts.start_gallery || opts.start_photo.is_some()) && page.has_photos() {
            ActivePage::Gallery
        } else if opts.start_home
            && opts.open_index.is_none()
            && opts.start_edit_index.is_none()
            && opts.start_paste_photo.is_none()
            && !opts.start_search_open
        {
            ActivePage::Home
        } else {
            ActivePage::Profile
        };
        let return_page = if opts.start_home || opts.start_plugin_tab.is_some() {
            ActivePage::Home
        } else if active_page == ActivePage::Gallery {
            ActivePage::Gallery
        } else {
            ActivePage::Profile
        };

        let hotkey_notes = hotkey_handle
            .as_ref()
            .map(|h| h.initial_errors.clone().map(|e| e.map(HotkeyNote::error)))
            .unwrap_or_default();
        let claude_connected = check_claude_connected();

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window);
        let gallery = gallery::GalleryUi::new(window, cx);
        let notes = notes::NotesUi::new(window, cx);

        let recent = vault.recent_notes(6);
        let mut this = Self {
            vault,
            settings,
            settings_path,
            hotkey_handle,
            hotkey_notes,
            recording: None,
            event_tx: init.event_tx,
            hwnd: platform::hwnd_of(window),
            on_appearance_changed,
            on_open_capture,
            sample_plugins: opts.sample_plugins,
            accepted_plugin_ids: Vec::new(),
            tier2: tier2.running,
            tools: tools::ToolsUi::default(),
            _tier2_subscriptions: tier2_subscriptions,
            startup_notes: tier2.notes,
            home,
            page,
            thumbs,
            active_page,
            saved: saved::SavedUi::default(),
            clipboard_allowed: init.clipboard_allowed,
            file_picker_allowed: init.file_picker_allowed,
            project_editor: None,
            project_browse_pending: false,
            workflows: workflows::WorkflowsUi::default(),
            profile_add_anchor: Rc::new(std::cell::Cell::new(None)),
            profile_add_open: false,
            recent,
            return_page,
            home_focused: None,
            inbox_open: opts.start_needs_expanded,
            inbox_rules: inbox_rules(&loaded_profiles),
            profiles_cache: loaded_profiles,
            plugin_view: 0,
            anchors: Rc::new(TopBarAnchors::default()),
            history: Vec::new(),
            open_item_id,
            closing_item_id: None,
            confirm_remove: None,
            move_picker_id: None,
            edit_target: None,
            edit_input: None,
            edit_error: None,
            edit_conflict: false,
            _edit_sub: None,
            review_mode: false,
            menu_open: opts.start_menu_open,
            search_open: opts.start_search_open,
            search_input,
            search_rows: Vec::new(),
            local_search: None,
            local_search_pending: false,
            local_search_revision: 0,
            search_selected: 0,
            search_snapshot,
            _search_sub: search_sub,
            projects_cache,
            vault_stamp,
            reminder_date,
            reload_pending: false,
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
            _activation_sub: activation_sub,
            project: None,
            request: None,
            open_fix: None,
            notes_input,
            line_anchors: LineAnchors::default(),
            hot_line: None,
            gallery,
            notes,
        };

        if let Some(name) = opts.start_project.clone() {
            this.open_project(&name, cx);
            if opts.start_project_agent {
                this.active_page = ActivePage::ProjectAgent(name);
            } else if opts.start_show_fix {
                this.open_fix = Some("project".into());
            }
        } else if let Some(id) = opts.start_request.clone() {
            let id = if id == "first" {
                this.home
                    .needs
                    .iter()
                    .find_map(|n| match &n.target {
                        NeedTarget::Request(id) => Some(id.clone()),
                        _ => None,
                    })
                    .unwrap_or_default()
            } else {
                id
            };
            this.open_request(&id, window, cx);
            if let Some(status) = opts.start_answer {
                this.answer_request(status, window, cx);
            }
        } else if opts.start_show_fix {
            this.open_fix = this
                .home
                .needs
                .iter()
                .find(|n| matches!(n.target, NeedTarget::Account(_)))
                .map(|n| n.key.clone());
            if this.home.needs.len() > 1 {
                this.inbox_open = true;
            }
        }

        this.rebuild_saved_entries();
        if opts.start_gallery && this.page.has_photos() {
            this.active_page = ActivePage::Gallery;
        }
        if let Some(pic) = opts.start_markup.clone() {
            crate::first_party::open_in_markup(&pic, cx);
            this.tools.last = Some(format!("t2:{}", crate::first_party::markup::ID));
        }
        if let Some(id) = opts.start_tool.clone() {
            this.tools.plugins = this.vault.plugins();
            this.open_tool(&id, window, cx);
            if let Some(f) = opts.start_tool_file.clone() {
                this.drop_tool_file(std::path::Path::new(&f), cx);
            }
        } else {
            this.refresh_tools(cx);
        }
        if !this.file_picker_allowed && !opts.start_project_folders.is_empty() {
            this.receive_project_folders(opts.start_project_folders.clone(), window, cx);
            if opts.start_project_commit {
                this.save_project_editor(cx);
            }
        }
        if !this.file_picker_allowed
            && let Some(sequence) = opts.offscreen_keys.clone()
        {
            // Dispatch to our own window in GPUI. This never sends input to the desktop.
            cx.spawn_in(window, async move |_, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(450))
                    .await;
                for key in sequence.split_whitespace() {
                    if !matches!(key, "tab" | "shift-tab" | "escape" | "ctrl-enter") {
                        continue;
                    }
                    if let Ok(keystroke) = gpui::Keystroke::parse(key) {
                        let _ = cx.update(|window, cx| {
                            window.dispatch_keystroke(keystroke, cx);
                        });
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(80))
                        .await;
                }
            })
            .detach();
        }
        if opts.start_saved || opts.start_saved_item.is_some() {
            this.open_saved_tab(opts.start_saved_item.as_deref(), cx);
        }
        if opts.start_workflows {
            this.open_workflows(cx);
        }
        if let Some(view) = opts.start_notes {
            this.open_notes_tab(Some(view), cx);
        }
        if let Some(id) = opts.start_note.clone() {
            if opts.start_project.is_none() && opts.start_notes.is_none() {
                this.open_notes_tab(None, cx);
            }
            this.open_note(&id, window, cx);
            if opts.start_letter_agents {
                this.notes.letter_view = 1;
            }
            this.note_launch(&opts, window, cx);
        }
        if !matches!(this.active_page, ActivePage::Note(_) | ActivePage::Notes) {
            this.load_about(cx);
        }
        drop(startup_batch);

        if opts.start_review && this.active_page == ActivePage::Profile {
            this.review_mode = this.page.review_count() > 0;
        }

        if opts.start_search_open {
            this.load_local_search(cx);
            this.refresh_search(cx);
            this.search_input.update(cx, |s, cx| s.focus(window, cx));
        }

        if opts.start_recording {
            this.start_recording(HotkeySlot::Show, cx);
            if let Some(spec) = opts.press_hotkey.as_deref()
                && let Ok(hk) = keys::parse(spec)
            {
                this.on_key_recorded(hk.key.vk, hk.mods, cx);
            }
        }

        if let Some(ms) = opts.undo_after_ms {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(ms))
                    .await;
                let _ = this.update(cx, |view, cx| {
                    let last = view
                        .toasts
                        .iter()
                        .rev()
                        .find_map(|t| t.undo_op.clone().map(|op| (t.id, op)));
                    if let Some((id, op)) = last {
                        view.handle_toast_undo(id, &op, cx);
                    }
                });
            })
            .detach();
        }

        if this.active_page == ActivePage::Gallery {
            if opts.bench_gallery {
                let thumb_elapsed = this.build_gallery_thumbs_sync();
                let total = load_elapsed + thumb_elapsed;
                println!(
                    "gallery_open_total_ms={:.2} load_ms={:.2} thumbs_ms={:.2} photos={}",
                    total.as_secs_f64() * 1000.0,
                    load_elapsed.as_secs_f64() * 1000.0,
                    thumb_elapsed.as_secs_f64() * 1000.0,
                    this.page.photos.len()
                );
                cx.defer(|cx| cx.quit());
            } else {
                // Build thumbs synchronously on explicit launch flags so screenshots never capture placeholders.
                if opts.start_gallery || opts.start_photo.is_some() {
                    this.build_gallery_thumbs_sync();
                } else {
                    this.ensure_gallery_thumbs(cx);
                }
            }
            if let Some(idx) = opts.start_photo
                && let Some(ph) = this.page.photos.get(idx)
            {
                this.gallery.selected_id = Some(ph.id.clone());
            }
        }
        if let Some(ref paste_path) = opts.start_paste_photo
            && let Some(img) = ClipboardTracker::from_file(paste_path)
        {
            if this.page.has_photos() {
                this.active_page = ActivePage::Gallery;
                this.build_gallery_thumbs_sync();
            }
            this.begin_add_photo(img, window, cx);
            this.gallery.add_liked = opts.start_paste_liked;
            if let Some(ref words) = opts.start_paste_words {
                this.gallery
                    .add_input
                    .update(cx, |s, cx| s.set_value(words.clone(), window, cx));
            }
        }

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(30))
                    .await;
                if this
                    .update(cx, |view, cx| {
                        view.refresh_reminders_on(crate::notes_model::local_date_in(0), cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        if opts.bench_4c {
            this.run_bench_4c(load_elapsed, window, cx);
            cx.defer(|cx| cx.quit());
        }

        if let Some(edit_idx) = opts.start_edit_index
            && let Some(row) = this.page.flat_rows().get(edit_idx).copied().cloned()
            && row.link_target.is_none()
        {
            this.begin_edit_row(row.id, row.source, row.edit_text, window, cx);
        }

        this
    }

    /// Called when the main window becomes active.
    /// Rechecks project accounts and refreshes any vault data changed since the last model load.
    fn on_window_activated(&mut self, cx: &mut Context<Self>) {
        self.activate_on(crate::notes_model::local_date_in(0), cx);
    }

    fn activate_on(&mut self, date: String, cx: &mut Context<Self>) {
        // A journal mark answers without touching files; file stamps need a fresh capture.
        let (change, captured) = match &mut self.vault_stamp {
            Some(previous) if previous.journal.is_some() => {
                (previous.change(&self.vault, None), None)
            }
            previous => {
                let now = VaultStamp::capture(&self.vault);
                let change = match (previous, &now) {
                    (Some(previous), Some(now)) => previous.change(&self.vault, Some(now)),
                    _ => ContentChange::Other,
                };
                (change, Some(now))
            }
        };
        if change != ContentChange::Nothing {
            let stamp = captured.unwrap_or_else(|| VaultStamp::capture(&self.vault));
            self.reload_with_stamp(stamp, cx);
            self.refresh_reminders_on(date, cx);
            return;
        }
        self.refresh_reminders_on(date, cx);
        crate::needs::refresh_account_needs(
            &self.vault,
            &self.projects_cache,
            &mut self.home.needs,
        );
        match self.active_page.clone() {
            ActivePage::Project(name) | ActivePage::ProjectAgent(name) => {
                self.project = ProjectModel::load(&self.vault, &name).ok();
            }
            _ => {}
        }
        cx.notify();
    }

    fn refresh_reminders_on(&mut self, date: String, cx: &mut Context<Self>) {
        if date != self.reminder_date {
            crate::needs::refresh_reminder_needs(&self.vault, &date, &mut self.home.needs);
            self.reminder_date = date;
            cx.notify();
        }
    }

    /// The benchmarks (`--bench-4c`): measures real desktop paths in release mode.
    fn run_bench_4c(
        &mut self,
        initial_load: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        fn stats_ms(samples: &[f64]) -> (f64, f64, f64, f64) {
            let mut s = samples.to_vec();
            s.sort_by(|a, b| a.total_cmp(b));
            let n = s.len();
            let med = if n % 2 == 1 {
                s[n / 2]
            } else {
                (s[n / 2 - 1] + s[n / 2]) / 2.0
            };
            let p95_idx = ((n as f64 * 0.95).ceil() as usize)
                .saturating_sub(1)
                .min(n - 1);
            (med, s[p95_idx], s[0], s[n - 1])
        }
        fn print_row(label: &str, cold: f64, warm: &[f64]) {
            let (med, p95, min, max) = stats_ms(warm);
            println!(
                "bench_4c {label}: cold={cold:.2}ms warm_median={med:.2}ms warm_p95={p95:.2}ms min={min:.2}ms max={max:.2}ms n={}",
                warm.len()
            );
        }

        // 1. Initial load (cold from constructor + 5 warm reloads of HomeModel + PageModel + SearchSnapshot)
        let cold_init = initial_load.as_secs_f64() * 1000.0;
        let mut warm_init = Vec::new();
        for _ in 0..5 {
            // The same reads as the window constructor: one batch, page built from Home's data.
            let t = std::time::Instant::now();
            let _batch = self.vault.read_batch();
            let (h, profs, _projs) = HomeModel::load_with_data(
                &self.vault,
                &self.thumbs,
                self.sample_plugins,
                &self.accepted_plugin_ids,
            );
            let _p = PageModel::from_loaded_profiles_with_saved(
                &self.vault,
                "main",
                &self.thumbs,
                &profs,
                Some(&h.saved),
            );
            let _s = Vault::search_snapshot_from_profiles(&profs);
            let _items = self.vault.read_batch_with_profiles(&profs);
            let _a = crate::notes_model::AboutLists::load(
                &self.vault,
                &inline_core::Target::Profile("main".into()),
            );
            warm_init.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        print_row("initial_load", cold_init, &warm_init);

        // 2. Profile navigation
        let t = std::time::Instant::now();
        self.navigate_to("ui", true, cx);
        let cold_nav = t.elapsed().as_secs_f64() * 1000.0;
        let mut warm_nav = Vec::new();
        for i in 0..10 {
            let target = if i % 2 == 0 { "main" } else { "ui" };
            let t = std::time::Instant::now();
            self.navigate_to(target, false, cx);
            warm_nav.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        print_row("profile_nav", cold_nav, &warm_nav);

        // 3. Search per keystroke over both profile and personal content.
        let local_snapshot_start = Instant::now();
        self.local_search = Some(self.vault.local_note_search_snapshot());
        println!(
            "bench_4c local_search_snapshot: {:.2}ms",
            local_snapshot_start.elapsed().as_secs_f64() * 1000.0
        );
        let queries = [
            "t",
            "ty",
            "typ",
            "typo",
            "typog",
            "typogr",
            "typogra",
            "typograp",
            "typograph",
            "typography",
            "in:ui spacing",
            "is:dislike layout",
            "by:bench caching",
            "validation",
            "accessibility",
        ];
        self.search_input
            .update(cx, |s, cx| s.set_value(queries[0], window, cx));
        let t = std::time::Instant::now();
        self.refresh_search(cx);
        let cold_search = t.elapsed().as_secs_f64() * 1000.0;
        let mut warm_search = Vec::new();
        for q in &queries {
            self.search_input
                .update(cx, |s, cx| s.set_value(*q, window, cx));
            let t = std::time::Instant::now();
            self.refresh_search(cx);
            warm_search.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        print_row("search_keystroke", cold_search, &warm_search);

        // Quick Capture: the reads `show_capture` makes each time it opens. The note list
        // for Add to a note is read only when that choice is used, timed separately.
        let mut capture_open = Vec::new();
        let mut capture_note_list = Vec::new();
        for _ in 0..11 {
            let t = std::time::Instant::now();
            let _profiles = PageModel::switcher_only(&self.vault, "main");
            let _places = crate::notes_model::places(&self.vault);
            capture_open.push(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            let _notes = crate::notes_model::all_notes(&self.vault);
            capture_note_list.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        print_row("capture_open", capture_open[0], &capture_open[1..]);
        print_row(
            "capture_add_to_note_list",
            capture_note_list[0],
            &capture_note_list[1..],
        );

        // 4. Note opening & 5. Link/backlink resolution
        let sample_note_id = self
            .vault
            .note_list(inline_core::NoteFilter::All)
            .first()
            .map(|n| n.id.clone());
        if let Some(id) = sample_note_id {
            // As `open_note` does: one batch with the profiles the window already holds.
            let note_open = |this: &Self| {
                let _batch = this.vault.read_batch_with_profiles(&this.profiles_cache);
                let _ = crate::notes_model::NotePage::load(&this.vault, &id);
            };
            let t = std::time::Instant::now();
            note_open(self);
            let cold_note = t.elapsed().as_secs_f64() * 1000.0;
            let mut warm_note = Vec::new();
            for _ in 0..7 {
                let t = std::time::Instant::now();
                note_open(self);
                warm_note.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            print_row("note_open", cold_note, &warm_note);

            let t = std::time::Instant::now();
            let _ = self.vault.link_list(&id);
            let cold_links = t.elapsed().as_secs_f64() * 1000.0;
            let mut warm_links = Vec::new();
            for _ in 0..7 {
                let t = std::time::Instant::now();
                let _ = self.vault.link_list(&id);
                warm_links.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            print_row("links_resolve", cold_links, &warm_links);
        }

        // 6. Watcher reload (`reload_from_vault`)
        self.active_page = ActivePage::Home;
        let t = std::time::Instant::now();
        self.reload_from_vault(cx);
        let cold_watcher = t.elapsed().as_secs_f64() * 1000.0;
        let mut warm_watcher = Vec::new();
        for _ in 0..5 {
            let t = std::time::Instant::now();
            self.reload_from_vault(cx);
            warm_watcher.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        print_row("watcher_reload", cold_watcher, &warm_watcher);

        // The watcher cannot deliver its queued changes while this constructor runs.
        // Measure the activation fallback before it has refreshed the model.
        let read_vault = self.vault.clone().with_agent("bench");
        let scenarios = [
            "unchanged",
            "after_start",
            "after_load",
            "after_search",
            "agent_save",
            "external_edit",
            "external_profile_edit",
            "open_project",
            "date_change",
        ];
        let scratch = self.vault.root().join(".inline/bench-4c-fixture").is_file();
        let project_name = self
            .projects_cache
            .first()
            .map(|project| project.name.clone());
        let external = self.vault.root().join("notes/bench-external.md");
        let external_profile = self
            .vault
            .root()
            .join("profiles/ui/rules/bench-external.md");
        for scenario in scenarios {
            if matches!(
                scenario,
                "agent_save" | "external_edit" | "external_profile_edit"
            ) && !scratch
            {
                continue;
            }
            let mut times = Vec::new();
            for i in 0..11 {
                let date = crate::notes_model::local_date_in(0);
                self.active_page = ActivePage::Home;
                match scenario {
                    "after_start" => {
                        if read_vault.start().is_err() {
                            break;
                        }
                    }
                    "after_load" => {
                        if read_vault.load_profile("ui").is_err() {
                            break;
                        }
                    }
                    "after_search" => {
                        if read_vault.search("typography", None).is_err() {
                            break;
                        }
                    }
                    "agent_save" => {
                        if read_vault
                            .add_note(inline_core::NewNote {
                                title: Some(format!("Benchmark agent note {i}")),
                                body: "Synthetic activation fixture.".into(),
                                ..Default::default()
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    "external_edit" => {
                        if std::fs::write(
                            &external,
                            format!("External fixture revision {}", "x".repeat(i + 1)),
                        )
                        .is_err()
                        {
                            break;
                        }
                    }
                    "external_profile_edit" => {
                        if std::fs::write(&external_profile, format!("---\nid: BENCH-PROFILE-EDIT\nlevel: prefer\n---\nExternal fixture revision {}", "x".repeat(i + 1))).is_err() {
                            break;
                        }
                    }
                    "open_project" => {
                        let Some(name) = &project_name else {
                            break;
                        };
                        self.active_page = ActivePage::Project(name.clone());
                    }
                    "date_change" => self.reminder_date = crate::notes_model::local_date_in(-1),
                    _ => {}
                }
                let now = Instant::now();
                self.activate_on(date, cx);
                times.push(now.elapsed().as_secs_f64() * 1000.0);
            }
            if let Some((first, warm)) = times.split_first()
                && !warm.is_empty()
            {
                print_row(&format!("activation_{scenario}"), *first, warm);
            }
        }
    }

    /// Reloads Home and the current profile from disk (called by live vault watcher or after Capture saves).
    pub fn reload_from_vault(&mut self, cx: &mut Context<Self>) {
        let g = cx
            .try_global::<crate::first_party::clipboard_view::VaultGeneration>()
            .copied()
            .unwrap_or_default();
        cx.set_global(crate::first_party::clipboard_view::VaultGeneration(g.0 + 1));
        self.refresh_tools(cx);
        self.reload_with_stamp(VaultStamp::capture(&self.vault), cx);
    }

    fn reload_with_stamp(&mut self, vault_stamp: Option<VaultStamp>, cx: &mut Context<Self>) {
        match self
            .vault
            .clone()
            .with_lock_timeout(Duration::ZERO)
            .check_pending_writes()
        {
            Ok(()) => {}
            Err(inline_core::Error::Busy(_)) => {
                if !self.reload_pending {
                    self.reload_pending = true;
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(150))
                            .await;
                        let _ = this.update(cx, |view, cx| {
                            view.reload_pending = false;
                            view.reload_from_vault(cx);
                        });
                    })
                    .detach();
                }
                return;
            }
            Err(error) => {
                self.push_toast(error.to_string(), None, None, cx);
                return;
            }
        }
        self.local_search = None;
        self.local_search_pending = false;
        self.local_search_revision += 1;
        if self.search_open {
            self.load_local_search(cx);
        }
        let reminder_date = crate::notes_model::local_date_in(0);
        if let (Some(previous), Some(current)) = (&mut self.vault_stamp, &vault_stamp)
            && previous.change(&self.vault, Some(current)) == ContentChange::NotesOnly
        {
            self.home.saved =
                crate::needs::refresh_note_needs(&self.vault, &reminder_date, &mut self.home.needs);
            crate::needs::refresh_account_needs(
                &self.vault,
                &self.projects_cache,
                &mut self.home.needs,
            );
            self.home
                .refresh_card_photos(&self.vault, &self.thumbs, &self.profiles_cache);
            if let Some(profile) = self
                .profiles_cache
                .iter()
                .find(|p| p.name == self.page.profile_name)
            {
                self.page.refresh_saved_photos(
                    &self.vault,
                    &self.thumbs,
                    profile,
                    &self.home.saved,
                );
            }
            if self.active_page == ActivePage::Gallery {
                if !self.page.has_photos() {
                    self.active_page = ActivePage::Profile;
                    self.gallery.selected_id = None;
                } else if let Some(ref sid) = self.gallery.selected_id
                    && !self.page.photos.iter().any(|p| &p.id == sid)
                {
                    self.gallery.selected_id = None;
                }
            }
            self.reminder_date = reminder_date;
            self.vault_stamp = vault_stamp;
            if let ActivePage::Project(name) | ActivePage::ProjectAgent(name) = &self.active_page {
                self.project = ProjectModel::load(&self.vault, name).ok();
            }
            self.reload_notes(cx);
            self.refresh_saved_media(cx);
            cx.notify();
            return;
        }
        let name = self.page.profile_name.clone();
        let vault = self.vault.clone();
        let _batch = vault.read_batch();
        let (home, loaded_profiles, projects) = HomeModel::load_with_data(
            &self.vault,
            &self.thumbs,
            self.sample_plugins,
            &self.accepted_plugin_ids,
        );
        self.inbox_rules = inbox_rules(&loaded_profiles);
        self.page = PageModel::from_loaded_profiles_with_saved(
            &self.vault,
            &name,
            &self.thumbs,
            &loaded_profiles,
            Some(&home.saved),
        );
        self.search_snapshot = Some(Vault::search_snapshot_from_profiles(&loaded_profiles));
        self.home = home;
        self.profiles_cache = loaded_profiles;
        self.projects_cache = projects;
        self.vault_stamp = vault_stamp;
        self.reminder_date = reminder_date;
        if let Some(confirm) = &self.confirm_remove
            && !self
                .page
                .sections
                .iter()
                .flat_map(|section| &section.rows)
                .any(|row| confirm.matches(&row.id, &row.source))
        {
            self.confirm_remove = None;
        }
        self.refresh_saved_media(cx);
        if self.page.review_count() == 0 {
            self.review_mode = false;
        }
        if self.active_page == ActivePage::Gallery {
            if !self.page.has_photos() {
                self.active_page = ActivePage::Profile;
                self.gallery.selected_id = None;
            } else {
                if let Some(ref sid) = self.gallery.selected_id
                    && !self.page.photos.iter().any(|p| &p.id == sid)
                {
                    self.gallery.selected_id = None;
                }
                self.ensure_gallery_thumbs(cx);
            }
        }
        if self.search_open {
            self.refresh_search(cx);
        }
        match self.active_page.clone() {
            ActivePage::Project(name) | ActivePage::ProjectAgent(name) => {
                self.project = ProjectModel::load(&self.vault, &name).ok();
            }
            ActivePage::Request(id) => {
                self.request = RequestModel::load(&self.vault, &id).ok();
            }
            _ => {}
        }
        self.reload_notes(cx);
        self.reload_workflows(cx);
        cx.notify();
    }

    fn open_project(&mut self, name: &str, cx: &mut Context<Self>) {
        match ProjectModel::load(&self.vault, name) {
            Ok(m) => {
                self.project = Some(m);
                self.active_page = ActivePage::Project(name.to_string());
                self.load_about(cx);
                self.open_fix = None;
                self.copied = false;
                self.menu_open = false;
                self.search_open = false;
                self.scroll_handle.set_offset(gpui::Point::default());
                cx.notify();
            }
            Err(e) => self.push_toast(e, None, None, cx),
        }
    }

    fn open_request(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match RequestModel::load(&self.vault, id) {
            Ok(m) => {
                let placeholder =
                    format!("Notes for {} (optional). Sent with either answer.", m.by);
                self.notes_input.update(cx, |s, cx| {
                    s.set_value("", window, cx);
                    s.set_placeholder(placeholder, window, cx);
                });
                self.active_page = ActivePage::Request(m.id.clone());
                self.request = Some(m);
                self.hot_line = None;
                self.line_anchors.borrow_mut().clear();
                self.menu_open = false;
                self.search_open = false;
                self.scroll_handle.set_offset(gpui::Point::default());
                cx.notify();
            }
            Err(e) => self.push_toast(e, None, None, cx),
        }
    }

    /// A Needs you item's first action.
    fn need_action(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.need(key) else {
            return;
        };
        match item.target {
            NeedTarget::Request(id) => self.open_request(&id, window, cx),
            NeedTarget::Note(id) => self.open_note(&id, window, cx),
            NeedTarget::Rules(profile) => self.review_profile_from_home(&profile, cx),
            NeedTarget::Account(_) => {
                self.open_fix = if self.open_fix.as_deref() == Some(key) {
                    None
                } else {
                    Some(key.to_string())
                };
                cx.notify();
            }
        }
    }

    fn block_for_project_editor(&mut self, cx: &mut Context<Self>) -> bool {
        if self.project_editor.is_some() {
            self.push_toast(
                "Save or cancel the project changes first.".into(),
                None,
                None,
                cx,
            );
            true
        } else {
            false
        }
    }

    fn inbox_count(&self) -> usize {
        inbox_row_count(&self.home.needs, &self.inbox_rules)
            + self.tools.waiting().len()
            + usize::from(self.tools.knock_waiting.is_some())
    }

    fn render_inbox(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        use crate::components::inbox::{InboxRow, inbox_panel};
        let pal = self.theme_mode.palette();
        let mut rows = Vec::new();
        for item in &self.home.needs {
            if let NeedTarget::Rules(profile) = &item.target
                && let Some(group) = self.inbox_rules.get(profile)
            {
                for rule in group {
                    let keep = rule.id.clone();
                    let second = rule.id.clone();
                    let second_btn: (String, crate::components::ClickHandler) = if rule.is_proposed
                    {
                        (
                            "Discard".into(),
                            Box::new(
                                cx.listener(move |this, _, _, cx| this.handle_discard(&second, cx)),
                            ),
                        )
                    } else {
                        (
                            "Undo".into(),
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.handle_undo_item(&second, cx)
                            })),
                        )
                    };
                    rows.push(InboxRow {
                        label: format!("{} · {}", rule.by, rule.profile_title),
                        text: rule.text.clone(),
                        extra: None,
                        buttons: vec![
                            (
                                "Keep".into(),
                                Box::new(
                                    cx.listener(move |this, _, _, cx| this.handle_keep(&keep, cx)),
                                ),
                            ),
                            second_btn,
                        ],
                    });
                }
                continue;
            }
            let key = item.key.clone();
            let account = matches!(item.target, NeedTarget::Account(_));
            let mut buttons: Vec<(String, crate::components::ClickHandler)> = vec![(
                item.action.clone(),
                Box::new(cx.listener(move |this, _, window, cx| {
                    if !account {
                        this.inbox_open = false;
                    }
                    this.need_action(&key, window, cx);
                })),
            )];
            if item.key.starts_with("remind:")
                && let NeedTarget::Note(id) = &item.target
            {
                let id = id.clone();
                let tomorrow = id.clone();
                buttons.push((
                    "Done".into(),
                    Box::new(cx.listener(move |this, _, _, cx| this.clear_reminder(&id, cx))),
                ));
                buttons.push((
                    "Tomorrow".into(),
                    Box::new(cx.listener(move |this, _, _, cx| {
                        let date = crate::notes_model::local_date_in(1);
                        let result = this
                            .vault
                            .set_note_remind(&format!("id:{tomorrow}"), Some(&date));
                        this.finish_inbox_write(result, cx);
                    })),
                ));
            }
            if item.key.starts_with("letter:")
                && let NeedTarget::Note(id) = &item.target
            {
                let id = id.clone();
                let discard = id.clone();
                buttons.push((
                    "Send".into(),
                    Box::new(cx.listener(move |this, _, _, cx| {
                        let result = this.vault.resend(&format!("id:{id}"));
                        this.finish_inbox_write(result, cx);
                    })),
                ));
                buttons.push((
                    "Discard".into(),
                    Box::new(cx.listener(move |this, _, _, cx| {
                        let result = this.vault.archive_note(&format!("id:{discard}"), true);
                        this.finish_inbox_write(result, cx);
                    })),
                ));
            }
            let extra = (self.open_fix.as_deref() == Some(item.key.as_str())
                && !item.commands.is_empty())
            .then(|| {
                let commands = item.commands.clone();
                crate::components::FixBox::new("inbox-account-fix", pal, commands.clone())
                    .on_copy(Box::new(cx.listener(move |this, _, _, cx| {
                        this.copy_commands(&commands, cx)
                    })))
                    .into_any_element()
            });
            if let (NeedTarget::Account(project), Some(label)) = (&item.target, &item.open_label) {
                let project = project.clone();
                buttons.push((
                    label.clone(),
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.inbox_open = false;
                        this.open_project(&project, cx);
                    })),
                ));
            }
            let extra = extra.or_else(|| {
                item.detail
                    .clone()
                    .map(|text| crate::components::saved::saved_text(text, pal))
            });
            rows.push(InboxRow {
                label: item.heading.clone(),
                text: if account {
                    item.strip_sentence.clone()
                } else {
                    item.sentence.clone()
                },
                buttons,
                extra,
            });
        }
        rows.extend(self.knock_inbox_row(cx));
        rows.extend(self.plugin_inbox_rows(cx));
        let pane = inbox_panel(pal, rows, window, cx);
        let placed = float_at(
            "inbox-float",
            self.anchors.inbox.get(),
            FloatAlign::Right,
            pane,
            window,
            cx,
        );
        dismiss_layer(
            "inbox-layer",
            placed,
            cx.listener(|this, _, _, cx| {
                this.inbox_open = false;
                cx.notify();
            }),
        )
    }

    fn need(&self, key: &str) -> Option<NeedItem> {
        self.home.needs.iter().find(|n| n.key == key).cloned()
    }

    fn finish_inbox_write(&mut self, result: inline_core::Result<Saved>, cx: &mut Context<Self>) {
        match result {
            Ok(saved) => {
                self.reload_from_vault(cx);
                self.push_toast(
                    saved.message,
                    saved.op.as_ref().map(|_| "Undo".into()),
                    saved.op,
                    cx,
                );
            }
            Err(error) => self.push_toast(error.to_string(), None, None, cx),
        }
    }

    fn copy_commands(&mut self, commands: &[String], cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(commands.join("\n")));
        self.push_toast("Copied the commands.".into(), None, None, cx);
    }

    /// Approve or Send back, then Home with a toast and Undo.
    fn answer_request(
        &mut self,
        status: ReviewStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(m) = self.request.clone() else {
            return;
        };
        let notes = self.notes_input.read(cx).value().to_string();
        match self.vault.answer_review(&m.id, status, Some(&notes)) {
            Ok(op) => {
                self.notes_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.request = None;
                self.go_home(cx);
                let message = match status {
                    ReviewStatus::Approved => format!("Approved. {} has your answer.", m.by),
                    ReviewStatus::SentBack => format!("Sent back. {} has your notes.", m.by),
                    _ => format!("Dismissed. {} has your answer.", m.by),
                };
                self.push_toast(message, Some("Undo".into()), Some(op), cx);
            }
            Err(inline_core::Error::Conflict(msg)) => {
                self.reload_from_vault(cx);
                self.push_toast(msg, None, None, cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    /// Scrolls a marked line to a third of the way down and flashes it.
    fn show_in_plan(&mut self, line: usize, cx: &mut Context<Self>) {
        let bounds = self.line_anchors.borrow().get(&line).copied();
        if let Some(b) = bounds {
            let view = self.scroll_handle.bounds();
            let offset = self.scroll_handle.offset();
            let max = self.scroll_handle.max_offset();
            let want = offset.y - (b.top() - view.top()) + view.size.height / 3.0;
            let y = want.min(gpui::Pixels::ZERO).max(-max.height);
            self.scroll_handle.set_offset(gpui::point(offset.x, y));
        }
        self.hot_line = Some(line);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(theme::MARK_FLASH_MS))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.hot_line == Some(line) {
                    view.hot_line = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Main and the project's lines, as `start` gives them in its folders: exactly `start`'s
    /// text from the project's first folder when it exists (so inline.toml links come too).
    fn project_start_text(&self) -> Option<String> {
        let m = self.project.as_ref()?;
        if let Some(folder) = m.folders.iter().map(PathBuf::from).find(|f| f.is_dir())
            && let Ok(started) = self.vault.clone().with_cwd(folder).start()
            && started.project.as_deref() == Some(m.name.as_str())
        {
            return Some(started.text);
        }
        let main = self
            .vault
            .load("main")
            .and_then(|p| self.vault.render(&p))
            .unwrap_or_default();
        Some(format!("{main}\n{}", m.agent_text))
    }

    /// Receives a save result from Quick Capture, reloads the vault, and displays a Toast with Undo.
    /// Preserves any unfinished draft, attached image, or active inline edit on the open note.
    pub fn on_capture_saved(&mut self, saved: Saved, window: &mut Window, cx: &mut Context<Self>) {
        let should_open = should_open_note_after_capture(
            &self.active_page,
            &saved.kind,
            &saved.id,
            self.has_active_note_draft(cx),
        );
        self.reload_from_vault(cx);
        if should_open {
            self.open_note(&saved.id, window, cx);
        }
        self.push_toast(
            saved.message.trim_end_matches('.').to_string(),
            saved.op.as_ref().map(|_| "Undo".to_string()),
            saved.op,
            cx,
        );
    }

    /// Quick capture for where you are: the open profile; a Note or a
    /// Letter from the Notes tab; Add to the note you're reading; a Note about the project
    /// or profile page you're on.
    fn open_capture_here(&mut self, cx: &mut Context<Self>) {
        let Some(cb) = self.on_open_capture.clone() else {
            return;
        };
        let profile = Some(self.page.profile_name.clone());
        let start = match &self.active_page {
            ActivePage::Home => CaptureStart::default(),
            ActivePage::Saved => CaptureStart {
                kind: Some(if self.saved.index == 0 {
                    CaptureKind::Website
                } else {
                    CaptureKind::SavedPicture
                }),
                ..Default::default()
            },
            ActivePage::Notes => CaptureStart {
                kind: Some(if self.notes.view == 1 {
                    CaptureKind::Letter
                } else {
                    CaptureKind::Note
                }),
                ..Default::default()
            },
            ActivePage::Note(id) => match self.notes.page.as_ref() {
                Some(p) if p.letter => CaptureStart {
                    kind: Some(CaptureKind::Letter),
                    ..Default::default()
                },
                _ => CaptureStart {
                    kind: Some(CaptureKind::AddToNote),
                    note: Some(id.clone()),
                    ..Default::default()
                },
            },
            ActivePage::Project(name) | ActivePage::ProjectAgent(name) => CaptureStart {
                about: Some(format!("project:{name}")),
                ..Default::default()
            },
            _ => CaptureStart {
                about: Some(format!("profile:{}", self.page.profile_name)),
                profile,
                ..Default::default()
            },
        };
        cb(start, cx);
    }

    pub fn open_settings(&mut self, cx: &mut Context<Self>) {
        if self.block_for_project_editor(cx) {
            return;
        }
        if self.active_page != ActivePage::Settings {
            self.return_page = self.active_page.clone();
        }
        self.active_page = ActivePage::Settings;
        self.menu_open = false;
        self.search_open = false;
        self.inbox_open = false;
        self.profile_add_open = false;
        self.claude_connected = check_claude_connected();
        self.scroll_handle.set_offset(gpui::Point::default());
        cx.notify();
    }

    fn go_home(&mut self, cx: &mut Context<Self>) {
        let (home, loaded_profiles, projects) = HomeModel::load_with_data(
            &self.vault,
            &self.thumbs,
            self.sample_plugins,
            &self.accepted_plugin_ids,
        );
        self.inbox_rules = inbox_rules(&loaded_profiles);
        self.profiles_cache = loaded_profiles;
        self.projects_cache = projects;
        self.home = home;
        self.recent = self.vault.recent_notes(6);
        self.rebuild_saved_entries();
        self.active_page = ActivePage::Home;
        self.menu_open = false;
        self.search_open = false;
        self.inbox_open = false;
        self.profile_add_open = false;
        self.review_mode = false;
        self.open_item_id = None;
        self.closing_item_id = None;
        self.cancel_edit_silent();
        self.home_focused = None;
        self.open_fix = None;
        self.gallery.selected_id = None;
        self.gallery.add_image = None;
        self.scroll_handle.set_offset(gpui::Point::default());
        cx.notify();
    }

    /// Sample plugin actions only say what they would run; taking FIX-4 updates the sample so
    /// the buttons feel live.
    fn handle_plugin_action(&mut self, action_id: &str, command: &str, cx: &mut Context<Self>) {
        if action_id == "knock-fix-4" && !self.accepted_plugin_ids.iter().any(|id| id == action_id)
        {
            self.accepted_plugin_ids.push(action_id.to_string());
            self.home = HomeModel::load(
                &self.vault,
                &self.thumbs,
                self.sample_plugins,
                &self.accepted_plugin_ids,
            );
            self.push_toast(
                format!("Sample only. A real Knock would run {command}."),
                None,
                None,
                cx,
            );
        } else {
            self.push_toast(
                format!("Sample only. A real Knock would run {command}."),
                None,
                None,
                cx,
            );
        }
    }

    /// A Tier 2 plugin that panicked stays off from now on, and says so once.
    fn note_stopped_plugins(&mut self, cx: &mut Context<Self>) {
        let mut notes = std::mem::take(&mut self.startup_notes);
        for (id, _) in inline_ui::plugin::take_stopped() {
            if !self.settings.plugins_off.iter().any(|o| o == id) {
                self.settings.plugins_off.push(id.to_string());
                self.persist_settings();
            }
            self.stop_plugin_work(id, cx);
            let name = self
                .tier2
                .iter()
                .map(|r| r.info())
                .find(|i| i.id == id)
                .map_or(id, |i| i.name);
            notes.push(format!("{name} stopped working, so Inline turned it off."));
        }
        for n in notes {
            self.push_toast(n, None, None, cx);
        }
    }

    pub(super) fn open_plugin(&mut self, plugin_id: &str, cx: &mut Context<Self>) {
        if self.active_page != ActivePage::Plugin(plugin_id.to_string()) {
            self.return_page = self.active_page.clone();
        }
        if self.active_page != ActivePage::Plugin(plugin_id.to_string()) {
            self.plugin_view = 0;
        }
        self.active_page = ActivePage::Plugin(plugin_id.to_string());
        if crate::tier2::IN_THE_MENU.contains(&plugin_id) {
            self.tools.last = Some(format!("t2:{plugin_id}"));
        }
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
            cx.background_executor()
                .timer(Duration::from_millis(theme::TOAST_MS))
                .await;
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
        let vault = self.vault.clone();
        let _batch = vault.read_batch_with_profiles(&self.profiles_cache);
        self.page = PageModel::from_loaded_profiles_with_saved(
            &self.vault,
            profile_name,
            &self.thumbs,
            &self.profiles_cache,
            Some(&self.home.saved),
        );
        self.active_page = ActivePage::Profile;
        self.reset_profile_ui(cx);
        cx.notify();
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        if self.project_editor.is_some()
            && matches!(
                self.active_page,
                ActivePage::NewProject | ActivePage::Project(_)
            )
        {
            self.cancel_project_edit(cx);
            return;
        }
        match self.active_page {
            ActivePage::Settings | ActivePage::Plugin(_) | ActivePage::Tool => {
                let target = match &self.return_page {
                    ActivePage::Home => ActivePage::Home,
                    ActivePage::Gallery if self.page.has_photos() => ActivePage::Gallery,
                    p @ (ActivePage::Project(_)
                    | ActivePage::ProjectAgent(_)
                    | ActivePage::Request(_)
                    | ActivePage::Notes
                    | ActivePage::Saved
                    | ActivePage::Note(_)) => p.clone(),
                    _ => ActivePage::Profile,
                };
                self.active_page = target;
                cx.notify();
                return;
            }
            ActivePage::AgentView => {
                self.active_page = if self.gallery.return_to_gallery && self.page.has_photos() {
                    ActivePage::Gallery
                } else {
                    ActivePage::Profile
                };
                cx.notify();
                return;
            }
            ActivePage::NewProject => {
                self.go_home(cx);
                return;
            }
            ActivePage::Home => return,
            ActivePage::Project(_) | ActivePage::ProjectAgent(_) | ActivePage::Request(_) => {
                self.go_home(cx);
                return;
            }
            ActivePage::Notes | ActivePage::Saved => {
                self.go_home(cx);
                return;
            }
            ActivePage::Note(_) => {
                self.note_back(cx);
                return;
            }
            ActivePage::Workflows => {
                self.active_page = ActivePage::Profile;
                cx.notify();
                return;
            }
            ActivePage::Profile | ActivePage::Gallery => {}
        }
        if let Some(prev) = self.history.pop() {
            self.navigate_to(&prev, false, cx);
        } else {
            self.go_home(cx);
        }
    }

    fn toggle_item(&mut self, id: &str, cx: &mut Context<Self>) {
        self.confirm_remove = None;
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
                .timer(Duration::from_millis(theme::T_OPEN_MS))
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
        if self.block_for_project_editor(cx) {
            return;
        }
        self.menu_open = !self.menu_open;
        if self.menu_open {
            self.search_open = false;
            self.profile_add_open = false;
            self.inbox_open = false;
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
        if self.active_page == ActivePage::AgentView {
            self.active_page = if self.gallery.return_to_workflows
                && (self.page.has_workflows || self.workflows.has_draft())
            {
                ActivePage::Workflows
            } else if self.gallery.return_to_gallery && self.page.has_photos() {
                ActivePage::Gallery
            } else {
                ActivePage::Profile
            };
        } else {
            self.gallery.return_to_gallery = self.active_page == ActivePage::Gallery;
            self.gallery.return_to_workflows = self.active_page == ActivePage::Workflows;
            self.active_page = ActivePage::AgentView;
            self.gallery.selected_id = None;
        }
        self.menu_open = false;
        self.search_open = false;
        self.inbox_open = false;
        self.profile_add_open = false;
        self.copied = false;
        cx.notify();
    }

    fn load_local_search(&mut self, cx: &mut Context<Self>) {
        if self.local_search.is_some() || self.local_search_pending {
            return;
        }
        self.local_search_pending = true;
        let revision = self.local_search_revision;
        let vault = self.vault.clone();
        cx.spawn(async move |this, cx| {
            let entries = cx
                .background_executor()
                .spawn(async move { vault.local_note_search_snapshot() })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.local_search_revision == revision {
                    view.local_search = Some(entries);
                    view.local_search_pending = false;
                    if view.search_open {
                        view.refresh_search(cx);
                    }
                }
            });
        })
        .detach();
    }

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.block_for_project_editor(cx) {
            return;
        }
        self.search_open = true;
        self.profile_add_open = false;
        self.inbox_open = false;
        self.load_local_search(cx);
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
        let mut hits: Vec<SearchRow> = if query.trim().is_empty() {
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
            if self.search_snapshot.is_none() {
                self.search_snapshot = self.vault.search_snapshot().ok();
            }
            let raw_hits = match &self.search_snapshot {
                Some(snap) => snap.query(&query),
                None => self.vault.search_filtered(&query).unwrap_or_default(),
            };
            raw_hits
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
        if let Some(local) = &self.local_search
            && !query.trim().is_empty()
        {
            let profile_titles: std::collections::HashMap<&str, &str> = self
                .page
                .switcher
                .iter()
                .map(|e| (e.name.as_str(), e.title.as_str()))
                .collect();
            hits.extend(local.query(&query).into_iter().map(|hit| {
                let page = if matches!(hit.section.as_str(), "Website" | "Saved picture") {
                    "saved:"
                } else {
                    "note:"
                };
                let label = profile_titles
                    .get(hit.profile.as_str())
                    .map(|t| (*t).to_string())
                    .or_else(|| {
                        self.projects_cache
                            .iter()
                            .find(|p| p.name == hit.profile)
                            .map(|p| p.title())
                    })
                    .unwrap_or(hit.profile);
                SearchRow {
                    profile: page.into(),
                    profile_title: label,
                    section: hit.section,
                    item_id: hit.id,
                    text: hit.text,
                }
            }));
        }
        self.search_rows = hits;
        self.search_selected = 0;
        cx.notify();
    }

    fn pick_search_row(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.search_rows.get(idx).cloned() else {
            return;
        };
        self.search_open = false;
        if let Some(id) = &row.item_id {
            match row.profile.as_str() {
                "saved:" => {
                    self.open_saved_tab(Some(id), cx);
                    return;
                }
                "note:" => {
                    self.open_note(id, window, cx);
                    return;
                }
                _ => {}
            }
        }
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
        self.start_editor(
            EditTarget::When {
                expected: initial.clone(),
            },
            initial,
            false,
            window,
            cx,
        );
    }

    fn begin_edit_row(
        &mut self,
        row_id: String,
        source: RowSource,
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_editor(
            EditTarget::Row {
                row_id,
                source,
                expected: initial.clone(),
            },
            initial,
            false,
            window,
            cx,
        );
    }

    fn start_editor(
        &mut self,
        target: EditTarget,
        initial: String,
        multi_line: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial = if self.edit_conflict {
            self.edit_input
                .as_ref()
                .map_or(initial, |input| input.read(cx).value().to_string())
        } else {
            initial
        };
        let input = cx.new(|cx| {
            let mut s = InputState::new(window, cx);
            if multi_line {
                s = s.auto_grow(2, theme::NOTES_MAX_ROWS * 2);
            }
            s.set_value(initial, window, cx);
            s
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        let sub = cx.subscribe_in(&input, window, |this, _, ev, window, cx| match ev {
            InputEvent::PressEnter { secondary: true } => this.save_edit(window, cx),
            // A note's title saves on Enter.
            InputEvent::PressEnter { secondary: false }
                if matches!(this.edit_target, Some(EditTarget::NoteTitle { .. })) =>
            {
                this.save_edit(window, cx)
            }
            InputEvent::Change if this.edit_error.is_some() && !this.edit_conflict => {
                this.edit_error = None;
                cx.notify();
            }
            _ => {}
        });
        self.edit_target = Some(target);
        self.edit_input = Some(input);
        self.edit_error = None;
        self.edit_conflict = false;
        self._edit_sub = Some(sub);
        self.confirm_remove = None;
        self.move_picker_id = None;
        cx.notify();
    }

    fn inline_editor(
        &self,
        id: impl Into<gpui::SharedString>,
        input: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) -> InlineEditor {
        let mut editor = InlineEditor::new(id, self.theme_mode.palette(), input.clone())
            .error(self.edit_error.clone())
            .on_save(cx.listener(|this, _, window, cx| this.save_edit(window, cx)))
            .on_cancel(cx.listener(|this, _, window, cx| this.cancel_edit(window, cx)));
        if self.edit_conflict {
            let current = match &self.edit_target {
                Some(EditTarget::When { .. }) => Some(self.page.when.clone()),
                Some(EditTarget::NoteTitle { id, .. }) => self
                    .notes
                    .page
                    .as_ref()
                    .filter(|note| &note.id == id)
                    .map(|note| note.title.clone()),
                _ => None,
            };
            if let Some(current) = current {
                let reviewed = current.clone();
                editor = editor
                    .conflict(current)
                    .on_review(cx.listener(move |this, _, _, cx| {
                        match this.edit_target.as_mut() {
                            Some(EditTarget::When { expected }) => {
                                expected.clone_from(&reviewed);
                            }
                            Some(EditTarget::NoteTitle { id, expected }) => {
                                if let Some(note) = &this.notes.page
                                    && &note.id == id
                                {
                                    expected.clone_from(&reviewed);
                                } else {
                                    return;
                                }
                            }
                            _ => return,
                        }
                        this.edit_conflict = false;
                        this.edit_error = None;
                        cx.notify();
                    }));
            } else {
                editor = editor.detached();
            }
        }
        editor
    }

    fn cancel_edit_silent(&mut self) {
        self.edit_target = None;
        self.edit_input = None;
        self.edit_error = None;
        self.edit_conflict = false;
        self._edit_sub = None;
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_edit_silent();
        self.focus_handle.focus(window);
        cx.notify();
    }

    fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit_conflict {
            return;
        }
        let (Some(target), Some(input)) = (self.edit_target.clone(), self.edit_input.clone())
        else {
            return;
        };
        let value = input.read(cx).value().to_string();
        let result = match target {
            EditTarget::When { expected } => {
                self.vault
                    .edit_profile_when_checked(&self.page.profile_name, &expected, &value)
            }
            EditTarget::Row {
                source, expected, ..
            } => match source {
                RowSource::Item { id, .. } => self.vault.edit_item_checked(&id, &expected, &value),
                RowSource::ProfileBullet {
                    profile,
                    section,
                    index,
                    expected_text,
                    expected_section,
                    ..
                } => self.vault.edit_profile_bullet_in_section_checked(
                    &profile,
                    &section,
                    index,
                    &expected_text,
                    &expected_section,
                    Some(&value),
                ),
                RowSource::ProfileLink { .. } => return,
            },
            EditTarget::NoteTitle { id, expected } => {
                self.vault
                    .set_note_title_checked(&format!("id:{id}"), &expected, &value)
            }
            EditTarget::NotePart {
                id,
                index,
                expected,
            } => self
                .vault
                .edit_note_part_checked(&format!("id:{id}"), index, &expected, &value),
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
            Err(inline_core::Error::Conflict(msg) | inline_core::Error::NotFound(msg)) => {
                self.edit_error = Some(msg);
                self.edit_conflict = true;
                self.reload_from_vault(cx);
                cx.notify();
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
            Err(inline_core::Error::Conflict(msg)) => {
                self.reload_from_vault(cx);
                self.push_toast(msg, None, None, cx);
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
            Err(inline_core::Error::Conflict(msg)) => {
                self.reload_from_vault(cx);
                self.push_toast(msg, None, None, cx);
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
            Err(inline_core::Error::Conflict(msg)) => {
                self.reload_from_vault(cx);
                self.push_toast(msg, None, None, cx);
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
            Err(inline_core::Error::Conflict(msg)) => {
                self.reload_from_vault(cx);
                self.push_toast(msg, None, None, cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    fn handle_remove_click(&mut self, row_id: &str, source: &RowSource, cx: &mut Context<Self>) {
        let original = self
            .confirm_remove
            .take()
            .filter(|confirm| confirm.matches(row_id, source));
        let Some(original) = original else {
            let confirm = RemoveConfirmation {
                row_id: row_id.to_string(),
                source: source.clone(),
                started: Instant::now(),
            };
            self.confirm_remove = Some(confirm.clone());
            cx.notify();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(theme::REMOVE_CONFIRM_MS))
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view.confirm_remove.as_ref() == Some(&confirm) {
                        view.confirm_remove = None;
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        };

        let result = remove_confirmed(&self.vault, &original.source);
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
            Err(inline_core::Error::Conflict(msg)) => {
                self.reload_from_vault(cx);
                self.push_toast(msg, None, None, cx);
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
            Err(inline_core::Error::Conflict(msg)) => {
                self.reload_from_vault(cx);
                self.push_toast(msg, None, None, cx);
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

    fn hotkey_spec(&self, slot: HotkeySlot) -> Option<String> {
        match slot {
            HotkeySlot::Show => Some(self.settings.hotkey.clone()),
            HotkeySlot::Snip => self.settings.snip_hotkey.clone(),
        }
    }

    /// Starts recording a hotkey: both hotkeys pause, so pressing the current one doesn't
    /// fire, and the next key pressed in this window is caught before GPUI sees it.
    /// Clicking the same recorder again cancels.
    fn start_recording(&mut self, slot: HotkeySlot, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            let same = self.recording == Some(slot);
            self.cancel_recording(cx);
            if same {
                return;
            }
        }
        let Some(hwnd) = self.hwnd else {
            return;
        };
        if let Some(ref h) = self.hotkey_handle {
            let _ = h.set(HotkeySlot::Show, None);
            let _ = h.set(HotkeySlot::Snip, None);
        }
        if !platform::start_key_capture(hwnd, self.event_tx.clone()) {
            platform::stop_key_capture(hwnd);
            self.resume_hotkeys();
            self.hotkey_notes[note_index(slot)] = Some(HotkeyNote::error(
                "Inline couldn't listen for keys. Try again.".to_string(),
            ));
            cx.notify();
            return;
        }
        self.recording = Some(slot);
        self.hotkey_notes[note_index(slot)] = None;
        cx.notify();
    }

    fn cancel_recording(&mut self, cx: &mut Context<Self>) {
        if self.recording.take().is_none() {
            return;
        }
        if let Some(hwnd) = self.hwnd {
            platform::stop_key_capture(hwnd);
        }
        self.resume_hotkeys();
        cx.notify();
    }

    /// Registers both hotkeys from settings again.
    fn resume_hotkeys(&mut self) {
        let Some(h) = self.hotkey_handle.clone() else {
            return;
        };
        for slot in [HotkeySlot::Show, HotkeySlot::Snip] {
            if let Err(e) = h.set(slot, self.hotkey_spec(slot)) {
                self.hotkey_notes[note_index(slot)] =
                    Some(HotkeyNote::error(format!("{e} Record another.")));
            }
        }
    }

    /// The key the recorder caught. A good key is saved at once; a typing key is saved with
    /// a warning; a reserved or taken key is refused, and the old hotkey stays.
    pub fn on_key_recorded(&mut self, vk: u16, mods: Mods, cx: &mut Context<Self>) {
        let Some(slot) = self.recording.take() else {
            return;
        };
        if let Some(hwnd) = self.hwnd {
            platform::stop_key_capture(hwnd);
        }
        let kept = match self.hotkey_spec(slot) {
            Some(old) => format!("Kept {old}."),
            None => "The snip hotkey stays off.".to_string(),
        };
        let note = match self.try_hotkey(slot, vk, mods) {
            Ok(warning) => warning.map(HotkeyNote::warning),
            Err(e) => Some(HotkeyNote::error(format!("{e} {kept}"))),
        };
        self.resume_hotkeys();
        self.hotkey_notes[note_index(slot)] = note;
        cx.notify();
    }

    fn try_hotkey(
        &mut self,
        slot: HotkeySlot,
        vk: u16,
        mods: Mods,
    ) -> Result<Option<String>, String> {
        let hk = Hotkey::from_vk(vk, mods).ok_or("Inline can't use that key as a hotkey.")?;
        let spec = hk.spec();
        if hk.is_reserved() {
            return Err(format!(
                "Windows keeps {spec} for debuggers, so it can't be a hotkey."
            ));
        }
        let other = match slot {
            HotkeySlot::Show => HotkeySlot::Snip,
            HotkeySlot::Snip => HotkeySlot::Show,
        };
        if self
            .hotkey_spec(other)
            .is_some_and(|o| o.eq_ignore_ascii_case(&spec))
        {
            return Err(match other {
                HotkeySlot::Show => format!("{spec} already shows and hides Inline."),
                HotkeySlot::Snip => format!("{spec} is already your snip hotkey."),
            });
        }
        if let Some(ref h) = self.hotkey_handle {
            h.set(slot, Some(spec.clone()))?;
        }
        match slot {
            HotkeySlot::Show => self.settings.hotkey = spec.clone(),
            HotkeySlot::Snip => self.settings.snip_hotkey = Some(spec.clone()),
        }
        self.persist_settings();
        Ok(hk.is_typing_key().then(|| {
            format!(
                "You type with {spec}, so while Inline runs it won't type anywhere. Ctrl+Alt+{} would leave it free.",
                hk.key.name
            )
        }))
    }

    fn turn_off_snip_hotkey(&mut self, cx: &mut Context<Self>) {
        self.cancel_recording(cx);
        if let Some(ref h) = self.hotkey_handle {
            let _ = h.set(HotkeySlot::Snip, None);
        }
        self.settings.snip_hotkey = None;
        self.hotkey_notes[note_index(HotkeySlot::Snip)] = None;
        self.persist_settings();
        cx.notify();
    }

    fn set_start_at_login(&mut self, next: bool, cx: &mut Context<Self>) {
        if next == self.settings.start_at_login {
            return;
        }
        match platform::set_start_at_login(next) {
            Ok(()) => {
                self.settings.start_at_login = next;
                self.persist_settings();
                cx.notify();
            }
            Err(e) => self.push_toast(e, None, None, cx),
        }
    }

    /// Overview / Agent view on a project page.
    fn toggle_project_agent(&mut self, cx: &mut Context<Self>) {
        self.active_page = match self.active_page.clone() {
            ActivePage::Project(n) => ActivePage::ProjectAgent(n),
            ActivePage::ProjectAgent(n) => ActivePage::Project(n),
            other => other,
        };
        self.copied = false;
        cx.notify();
    }

    fn copy_project_text(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.project.as_ref().map(|m| m.agent_text.clone()) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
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
        if matches!(
            self.active_page,
            ActivePage::Project(_) | ActivePage::ProjectAgent(_)
        ) && let Some(text) = self.project_start_text()
        {
            let title = self
                .project
                .as_ref()
                .map(|m| m.title.clone())
                .unwrap_or_default();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.push_toast(format!("Copied Main and {title}"), None, None, cx);
            return;
        }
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
        let page_file = match &self.active_page {
            ActivePage::Project(_) | ActivePage::ProjectAgent(_) => {
                self.project.as_ref().map(|m| m.path.clone())
            }
            ActivePage::Request(_) => self.request.as_ref().map(|m| m.path.clone()),
            ActivePage::Note(_) => self.notes.page.as_ref().map(|m| m.path.clone()),
            _ => None,
        };
        if let Some(path) = page_file {
            if let Err(e) = platform::open_in_external_editor(&path) {
                self.push_toast(e, None, None, cx);
            }
            return;
        }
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
        if self.profile_add_open && key == "escape" {
            self.profile_add_open = false;
            cx.notify();
            return;
        }
        if self.project_editor.is_some()
            && matches!(
                self.active_page,
                ActivePage::Project(_) | ActivePage::NewProject
            )
        {
            if key == "escape" {
                self.cancel_project_edit(cx);
                return;
            }
            if key == "enter" && mods.control {
                self.save_project_editor(cx);
                return;
            }
        }
        if key == "tab"
            && !mods.control
            && !mods.alt
            && !self.search_open
            && (self.inbox_open
                || matches!(
                    self.active_page,
                    ActivePage::Home
                        | ActivePage::Project(_)
                        | ActivePage::NewProject
                        | ActivePage::Saved
                        | ActivePage::Workflows
                        | ActivePage::Profile
                        | ActivePage::Gallery
                ))
        {
            self.keyboard_focus = true;
            if mods.shift {
                window.focus_prev();
            } else {
                window.focus_next();
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if key == "escape" && self.active_page == ActivePage::Saved {
            if !self.dismiss_saved(cx) {
                self.go_back(cx);
            }
            return;
        }
        if key == "enter"
            && mods.control
            && self.active_page == ActivePage::Saved
            && self.saved.has_draft()
        {
            self.save_from_editor(cx);
            return;
        }
        if key == "escape" && self.active_page == ActivePage::Workflows {
            if !self.dismiss_workflows(cx) {
                self.go_back(cx);
            }
            return;
        }
        if key == "enter"
            && mods.control
            && self.active_page == ActivePage::Workflows
            && self.workflows.has_draft()
        {
            self.save_workflow(cx);
            return;
        }
        if self.inbox_open && key == "escape" {
            self.inbox_open = false;
            cx.notify();
            return;
        }

        // The `Link…` panel and the note's `…` menu take their keys first.
        if self.notes.link_open {
            match key {
                "escape" => self.close_link_panel(window, cx),
                "down" => self.move_link_selection(true, cx),
                "up" => self.move_link_selection(false, cx),
                _ => {}
            }
            return;
        }
        if self.notes.float_open() && key == "escape" {
            self.notes_escape(window, cx);
            return;
        }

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

        // While the in-place add photo card is open, Esc cancels and Ctrl+Enter saves.
        if self.gallery.add_image.is_some() {
            if key == "escape" {
                self.cancel_add_photo(window, cx);
            } else if key == "enter" && mods.control {
                self.save_add_photo(window, cx);
            }
            return;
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
                    self.open_capture_here(cx);
                    return;
                }
                "b" | "B" => {
                    if matches!(
                        self.active_page,
                        ActivePage::Profile
                            | ActivePage::Gallery
                            | ActivePage::Workflows
                            | ActivePage::AgentView
                    ) {
                        self.keyboard_focus = true;
                        self.toggle_agent_view(cx);
                    } else {
                        self.toggle_project_agent(cx);
                    }
                    return;
                }
                "v" | "V" => {
                    if self.clipboard_allowed && self.can_paste_saved() {
                        self.paste_saved(window, cx);
                        return;
                    }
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

        // Single-key Delete in Gallery removes the selected photo (with click/press-again confirm).
        if !mods.control
            && !mods.alt
            && self.active_page == ActivePage::Gallery
            && !self.menu_open
            && key == "delete"
            && self.gallery.selected_id.is_some()
        {
            self.remove_selected_photo(cx);
            return;
        }
        // Single-key Delete in Saved removes the selected item (with click/press-again confirm).
        if !mods.control
            && !mods.alt
            && self.active_page == ActivePage::Saved
            && !self.menu_open
            && !self.saved.has_draft()
            && key == "delete"
            && let Some(id) = self.saved.selected_id().map(str::to_owned)
        {
            self.remove_saved_click(&id, cx);
            return;
        }

        match key {
            "escape" => {
                self.keyboard_focus = true;
                if self.menu_open {
                    self.menu_open = false;
                    cx.notify();
                } else if self.active_page == ActivePage::Gallery {
                    if self.gallery.selected_id.is_some() {
                        self.close_photo_panel(cx);
                    } else {
                        self.go_back(cx);
                    }
                } else if matches!(
                    self.active_page,
                    ActivePage::Settings
                        | ActivePage::Plugin(_)
                        | ActivePage::AgentView
                        | ActivePage::Project(_)
                        | ActivePage::ProjectAgent(_)
                        | ActivePage::Request(_)
                        | ActivePage::Notes
                        | ActivePage::Note(_)
                ) {
                    self.go_back(cx);
                } else if self.review_mode {
                    self.toggle_review(cx);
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
                } else if self.active_page == ActivePage::Gallery
                    && key == "right"
                    && !self.menu_open
                    && !self.page.photos.is_empty()
                {
                    self.step_photo(1, cx);
                } else if self.active_page == ActivePage::Saved
                    && key == "right"
                    && !self.menu_open
                    && !self.saved.has_draft()
                {
                    self.step_saved(1, cx);
                } else if self.active_page == ActivePage::Home {
                    self.move_home_focus(key, window, cx);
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
                } else if self.active_page == ActivePage::Gallery
                    && key == "left"
                    && !self.menu_open
                    && !self.page.photos.is_empty()
                {
                    self.step_photo(-1, cx);
                } else if self.active_page == ActivePage::Saved
                    && key == "left"
                    && !self.menu_open
                    && !self.saved.has_draft()
                {
                    self.step_saved(-1, cx);
                } else if self.active_page == ActivePage::Home {
                    self.move_home_focus(key, window, cx);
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
                    if let Some(idx) = self.home_focused {
                        let cards = self.home.cards.len();
                        if let Some(card) = self.home.cards.get(idx).cloned() {
                            self.open_profile_from_home(&card.name, cx);
                        } else if let Some(p) = self.home.plugins.get(idx - cards).cloned() {
                            self.open_plugin(&p.id, cx);
                        }
                    }
                } else if self.active_page == ActivePage::AgentView {
                    self.copy_agent_text(cx);
                } else if let ActivePage::ProjectAgent(_) = self.active_page {
                    self.copy_project_text(cx);
                } else if self.active_page == ActivePage::Profile
                    && let Some(idx) = self.focused_row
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

    /// Home keyboard: ←/→ walk every card and plugin in order; ↑/↓ move between card rows
    /// and down into the plugins.
    fn move_home_focus(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let cards = self.home.cards.len();
        let total = cards + self.home.plugins.len();
        if total == 0 {
            return;
        }
        let per_row = HomePage::per_row(window).max(1);
        let Some(i) = self.home_focused else {
            self.home_focused = Some(0);
            cx.notify();
            return;
        };
        let next = match key {
            "right" => (i + 1).min(total - 1),
            "left" => i.saturating_sub(1),
            "down" if i < cards => {
                let row = i / per_row;
                let last_row = cards.saturating_sub(1) / per_row;
                if row < last_row {
                    (i + per_row).min(cards - 1)
                } else if total > cards {
                    cards
                } else {
                    i
                }
            }
            "down" => (i + 1).min(total - 1),
            "up" if i < cards => i.checked_sub(per_row).unwrap_or(i),
            "up" if i == cards => (cards.saturating_sub(1) / per_row) * per_row,
            "up" => i - 1,
            _ => i,
        };
        self.home_focused = Some(next);
        cx.notify();
    }

    /// A key for the page as it stands, so the page fade runs when it changes.
    fn page_key(&self) -> u64 {
        let mut h = DefaultHasher::new();
        format!("{:?}", self.active_page).hash(&mut h);
        self.page.profile_name.hash(&mut h);
        self.review_mode.hash(&mut h);
        self.plugin_view.hash(&mut h);
        self.notes.view.hash(&mut h);
        self.notes.letter_view.hash(&mut h);
        h.finish()
    }

    fn render_row(
        &self,
        row: &RowData,
        flat_index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let pal = self.theme_mode.palette();

        // A row being edited turns into its editor, same size.
        if let Some(EditTarget::Row { row_id, .. }) = &self.edit_target
            && !self.edit_conflict
            && row_id == &row.id
            && let Some(input) = &self.edit_input
        {
            return self
                .inline_editor(row.id.clone(), input, cx)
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

            let mut el = OpenedRule::new(row.id.clone(), pal, row.who.clone())
                .exact_time(row.exact_time.clone())
                .said(row.user_said.clone())
                .why(row.why.clone())
                .screenshot(row.screenshot.clone())
                .actions(row.review_actions(self.review_mode))
                .can_move(row.can_move())
                .confirming_remove(
                    self.confirm_remove
                        .as_ref()
                        .is_some_and(|confirm| confirm.matches(&row.id, &row.source)),
                )
                .move_targets(move_targets)
                .notes(
                    self.item_notes(&row.id)
                        .into_iter()
                        .map(|n| (n.id, n.title))
                        .collect(),
                )
                .on_open_note(Rc::new(cx.listener(|this, id: &str, window, cx| {
                    this.keyboard_focus = false;
                    this.open_note(id, window, cx);
                })))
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
                .on_move_to(cx.listener(move |this, target: &str, _, cx| {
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
                el = el.on_open_screenshot(cx.listener(move |this, _, _, cx| {
                    if let Err(e) = platform::open_in_external_editor(&shot_path) {
                        this.push_toast(e, None, None, cx);
                    }
                }));
            }
            Some(el.into_any_element())
        } else {
            None
        };

        let link_target = row.link_target.clone();
        let row_id = row.id.clone();
        RuleRow::new(
            format!("rule-row-{}", row.id),
            pal,
            row.lead.clone(),
            row.text.clone(),
        )
        .on_shell(true)
        .open(is_open)
        .focused(is_focused)
        .opened(opened)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.keyboard_focus = false;
            this.focused_row = Some(flat_index);
            if let Some(target) = &link_target {
                this.navigate_to(target, true, cx);
            } else if !this.review_mode {
                this.toggle_item(&row_id, cx);
            }
        }))
        .into_any_element()
    }

    fn render_profile(&self, window: &Window, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let pal = self.theme_mode.palette();
        let agent_view = self.active_page == ActivePage::AgentView;
        let gallery_view = self.active_page == ActivePage::Gallery;
        let workflows_view = self.active_page == ActivePage::Workflows;
        let has_photos = self.page.has_photos();
        let show_workflows = self.page.has_workflows || workflows_view;
        let editing_when = matches!(self.edit_target, Some(EditTarget::When { .. }));
        let when_editor = if editing_when && let Some(input) = &self.edit_input {
            Some(
                self.inline_editor("when-editor", input, cx)
                    .into_any_element(),
            )
        } else {
            None
        };
        let on_edit_when = (!editing_when && !agent_view).then(|| {
            Box::new(cx.listener(|this, _, window, cx| this.begin_edit_when(window, cx)))
                as crate::components::ClickHandler
        });

        let mut mode_pages = vec![ActivePage::Profile];
        let mut mode_labels: Vec<gpui::SharedString> = vec!["Rules".into()];
        if has_photos {
            mode_pages.push(ActivePage::Gallery);
            mode_labels.push("Gallery".into());
        }
        if show_workflows {
            mode_pages.push(ActivePage::Workflows);
            mode_labels.push("Workflows".into());
        }
        mode_pages.push(ActivePage::AgentView);
        mode_labels.push("Agent view".into());
        let selected = mode_pages
            .iter()
            .position(|p| p == &self.active_page)
            .unwrap_or(0);
        let modes = Segmented::new("profile-modes", mode_labels, selected, pal).on_select(
            cx.listener(move |this, i: &usize, _, cx| {
                this.keyboard_focus = false;
                let Some(target) = mode_pages.get(*i) else {
                    return;
                };
                match target {
                    ActivePage::Profile => {
                        this.active_page = ActivePage::Profile;
                        this.gallery.selected_id = None;
                        this.gallery.move_picker_open = false;
                        this.gallery.confirm_remove = false;
                        this.copied = false;
                        this.scroll_handle.set_offset(gpui::Point::default());
                        cx.notify();
                    }
                    ActivePage::Gallery => this.open_gallery(cx),
                    ActivePage::Workflows => this.open_workflows(cx),
                    ActivePage::AgentView if this.active_page != ActivePage::AgentView => {
                        this.toggle_agent_view(cx);
                    }
                    _ => {}
                }
            }),
        );
        let add = crate::components::anchored(
            self.profile_add_anchor.clone(),
            Button::new("profile-add", "Add", pal)
                .kind(ButtonKind::Main)
                .keyboard()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.profile_add_open = !this.profile_add_open;
                    this.menu_open = false;
                    this.inbox_open = false;
                    this.search_open = false;
                    if this.profile_add_open {
                        this.focus_handle.focus(window);
                    }
                    cx.notify();
                })),
        );

        let mut header = PageHeader::new(pal, self.page.title.clone())
            .parent_prefix(self.page.parent_prefix.clone())
            .when_editor(when_editor)
            .on_edit_when(on_edit_when)
            .trailing(modes)
            .trailing(add);
        if !editing_when {
            header = header.when(self.page.when.clone());
        }
        let mut out = vec![header.into_any_element()];

        if let Some(err) = &self.page.load_error {
            out.push(empty_state(
                format!("Inline couldn't read this profile: {err}"),
                pal,
            ));
            return out;
        }

        if workflows_view {
            out.extend(self.render_workflows_body(cx));
            return out;
        }

        if agent_view {
            out.push(
                AgentLine::new(
                    pal,
                    self.page.profile_name.clone(),
                    self.page.tokens,
                    self.page.budget,
                    self.copied,
                )
                .focused(self.keyboard_focus && !self.menu_open && !self.search_open)
                .on_copy(cx.listener(|this, _, _, cx| {
                    this.keyboard_focus = false;
                    this.copy_agent_text(cx);
                }))
                .into_any_element(),
            );
            out.push(AgentSheet::new(pal, self.page.rendered_text.clone()).into_any_element());
            return out;
        }

        if let Some(card) = self.render_add_photo_card(cx) {
            out.push(card);
        }

        if gallery_view {
            let narrow = theme::layout_width(window) < theme::PANEL_BREAKPOINT;
            if narrow && let Some(panel) = self.render_photo_panel(true, cx) {
                out.push(panel);
            } else {
                let panel_open = !narrow && self.gallery.selected_id.is_some();
                out.push(self.render_gallery_grid(panel_open, cx));
            }
            return out;
        }

        if self.review_mode {
            let n = self.page.review_count();
            let noun = if n == 1 { "new rule" } else { "new rules" };
            out.push(
                WaitingLine::new(pal, format!("Reviewing {} {noun}.", count_word(n)), "Done")
                    .accent(false)
                    .on_action(cx.listener(|this, _, _, cx| {
                        this.keyboard_focus = false;
                        this.toggle_review(cx);
                    }))
                    .into_any_element(),
            );
        } else if let Some(sentence) = &self.page.waiting {
            out.push(
                WaitingLine::new(pal, sentence_case(sentence), "Review them")
                    .on_action(cx.listener(|this, _, _, cx| {
                        this.keyboard_focus = false;
                        this.toggle_review(cx);
                    }))
                    .into_any_element(),
            );
        }

        let editing_row_id = match &self.edit_target {
            Some(EditTarget::Row { row_id, .. }) => Some(row_id.as_str()),
            _ => None,
        };
        let mut rendered_edit_row = false;

        if self.page.sections.is_empty() {
            if let (Some(row_id), Some(input)) = (editing_row_id, &self.edit_input) {
                let editor = self
                    .inline_editor(format!("orphan-{row_id}"), input, cx)
                    .into_any_element();
                out.push(
                    ProfileSection::new(pal, "Unsaved edit".to_string(), vec![editor])
                        .into_any_element(),
                );
            }
            out.push(empty_state(
                format!(
                    "Nothing in {} yet. Tell an agent \u{201c}add this as a rule\u{201d}, or use Add rule.",
                    self.page.title
                ),
                pal,
            ));
            return out;
        }

        let mut flat_idx = 0usize;
        for sec in &self.page.sections {
            let mut rows = Vec::with_capacity(sec.rows.len());
            for row in &sec.rows {
                if !self.review_mode || row.needs_review() {
                    if !self.edit_conflict && editing_row_id == Some(row.id.as_str()) {
                        rendered_edit_row = true;
                    }
                    rows.push(self.render_row(row, flat_idx, cx));
                }
                flat_idx += 1;
            }
            if !rows.is_empty() {
                out.push(ProfileSection::new(pal, sec.label.clone(), rows).into_any_element());
            }
        }
        if !rendered_edit_row
            && let (Some(row_id), Some(input)) = (editing_row_id, &self.edit_input)
        {
            let editor = self
                .inline_editor(format!("orphan-{row_id}"), input, cx)
                .into_any_element();
            out.push(
                ProfileSection::new(pal, "Unsaved edit".to_string(), vec![editor])
                    .into_any_element(),
            );
        }
        if !self.review_mode {
            let target = inline_core::Target::Profile(self.page.profile_name.clone());
            out.extend(self.render_about(&target, cx));
        }
        out
    }
}

impl MainWindow {
    /// The project page: header with Overview | Agent view and Edit, then
    /// the Overview or exactly what `start` adds after Main.
    fn render_project(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let pal = self.theme_mode.palette();
        let Some(m) = self.project.clone() else {
            return vec![empty_state("This project isn't there any more.", pal)];
        };
        let agent = matches!(self.active_page, ActivePage::ProjectAgent(_));
        let name = m.name.clone();
        let modes = Segmented::new(
            "project-modes",
            vec!["Overview".into(), "Agent view".into()],
            usize::from(agent),
            pal,
        )
        .on_select(cx.listener(|this, i: &usize, _, cx| {
            this.keyboard_focus = false;
            let want_agent = *i == 1;
            if want_agent != matches!(this.active_page, ActivePage::ProjectAgent(_)) {
                this.toggle_project_agent(cx);
            }
        }));
        let mut header = PageHeader::new(pal, m.title.clone());
        if self.project_editor.is_none() {
            header = header.trailing(modes);
            if !agent {
                header = header.trailing(
                    Button::new("project-edit", "Edit project", pal)
                        .keyboard()
                        .on_click(
                            cx.listener(|this, _, window, cx| this.begin_project_edit(window, cx)),
                        ),
                );
            }
        }
        if let Some(p) = &m.purpose {
            header = header.when(p.clone());
        }
        let mut out = vec![header.into_any_element()];

        if !agent && let Some(editor) = self.render_project_editor(cx) {
            out.push(editor);
            return out;
        }

        if agent {
            out.push(
                AgentLine::new(pal, m.name.clone(), m.tokens, None, self.copied)
                    .intro(
                        "Sent by start() after Main, in this project's folders and any clone of its repo. ",
                    )
                    .focused(self.keyboard_focus && !self.menu_open && !self.search_open)
                    .on_copy(cx.listener(|this, _, _, cx| {
                        this.keyboard_focus = false;
                        this.copy_project_text(cx);
                    }))
                    .into_any_element(),
            );
            let danger = m.danger_lines();
            out.push(
                AgentSheet::new(pal, m.agent_text.clone())
                    .danger_lines(danger)
                    .into_any_element(),
            );
            return out;
        }

        let fix_open = self.open_fix.as_deref() == Some("project");
        out.push(
            ProjectOverview::new(pal, m, fix_open)
                .on_toggle_fix(Box::new(cx.listener(|this, _, _, cx| {
                    this.keyboard_focus = false;
                    this.open_fix = if this.open_fix.as_deref() == Some("project") {
                        None
                    } else {
                        Some("project".into())
                    };
                    cx.notify();
                })))
                .on_copy(Box::new(cx.listener(|this, _, _, cx| {
                    let cmds = this
                        .project
                        .as_ref()
                        .and_then(|m| m.check.as_ref())
                        .map(|c| c.commands.clone())
                        .unwrap_or_default();
                    this.copy_commands(&cmds, cx);
                })))
                .on_open_profile(Rc::new(cx.listener(|this, name: &str, _, cx| {
                    this.keyboard_focus = false;
                    this.navigate_to(name, false, cx);
                })))
                .into_any_element(),
        );
        let target = inline_core::Target::Project(name);
        out.extend(self.render_about(&target, cx));
        let saved: Vec<_> = self
            .home
            .saved
            .iter()
            .filter(|note| note.about().as_ref() == Some(&target))
            .map(|note| crate::components::TitleListRow::plain(note.id.clone(), note.title()))
            .collect();
        if !saved.is_empty() {
            let open: StrHandler =
                Rc::new(cx.listener(|this, id: &str, _, cx| this.open_saved_tab(Some(id), cx)));
            out.push(
                crate::components::TitleList::new("project-saved-items", pal, saved)
                    .heading("Saved")
                    .on_open(open)
                    .into_any_element(),
            );
        }
        out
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.note_stopped_plugins(cx);
        if let Some(said) = crate::first_party::voice::take_said(cx) {
            self.push_toast(said, None, None, cx);
        }
        self.tools.knock_waiting = cx
            .try_global::<crate::first_party::knock_tab::KnockWaiting>()
            .and_then(|w| w.0.clone());
        if let Some(page) = crate::first_party::take_page(cx) {
            if self.tier2.iter().any(|r| r.info().id == page) {
                self.open_plugin(&page, cx);
            } else {
                crate::first_party::take_picture(cx);
                self.push_toast(
                    "Snip & mark up is off. Turn it on in Settings › Plugins, then open Inline again."
                        .into(),
                    None,
                    None,
                    cx,
                );
            }
        }
        // Leaving Settings while recording a hotkey cancels it.
        if self.active_page != ActivePage::Settings {
            self.cancel_recording(cx);
        }
        let pal = self.theme_mode.palette();
        let on_profile = matches!(
            self.active_page,
            ActivePage::Profile
                | ActivePage::Gallery
                | ActivePage::Workflows
                | ActivePage::AgentView
        );

        // Tabs: Home, the profile tab (its chevron opens the profile menu), then plugins.
        let mut tabs = vec![
            TopBarTab {
                id: "home".to_string(),
                label: "Home".to_string(),
                active: self.active_page == ActivePage::Home,
                menu: false,
                focused: false,
            },
            TopBarTab {
                id: "notes".to_string(),
                label: "Notes".to_string(),
                active: matches!(self.active_page, ActivePage::Notes | ActivePage::Note(_)),
                menu: false,
                focused: false,
            },
            TopBarTab {
                id: "saved".into(),
                label: "Saved".into(),
                active: self.active_page == ActivePage::Saved,
                menu: false,
                focused: false,
            },
            TopBarTab {
                id: "profile".to_string(),
                label: self.page.title.clone(),
                active: on_profile,
                menu: true,
                focused: false,
            },
        ];
        let mut off = self.settings.plugins_off.clone();
        // Knock's tab shows once Inline knows where knock.exe is.
        if cx
            .try_global::<crate::first_party::knock_tab::KnockPath>()
            .is_none_or(|p| p.0.is_none())
        {
            off.push(crate::first_party::knock_tab::ID.to_string());
        }
        tabs.extend(
            self.tier2
                .iter()
                .filter(|r| {
                    let id = r.info().id;
                    !off.iter().any(|o| o == id)
                        && !crate::tier2::IN_THE_MENU.contains(&id)
                        && !crate::tier2::NO_PAGE.contains(&id)
                })
                .map(|r| {
                    let info = r.info();
                    TopBarTab {
                        id: info.id.to_string(),
                        label: info.name.to_string(),
                        active: self.active_page == ActivePage::Plugin(info.id.to_string()),
                        menu: false,
                        focused: false,
                    }
                }),
        );
        let menu_plugins = self.menu_plugins();
        if !self.tools.tools().is_empty() || !menu_plugins.is_empty() {
            let label = match self.tools.last.as_deref() {
                Some(id) if id.starts_with("t2:") => menu_plugins
                    .iter()
                    .find(|(i, _)| Some(*i) == id.strip_prefix("t2:"))
                    .map(|(_, n)| n.to_string()),
                Some(_) => self.tools.open_name(),
                None => None,
            };
            let on_menu_page = match &self.active_page {
                ActivePage::Tool => true,
                ActivePage::Plugin(id) => menu_plugins.iter().any(|(i, _)| i == id),
                _ => false,
            };
            tabs.push(TopBarTab {
                id: "tools".to_string(),
                label: label.unwrap_or_else(|| "Plugins".into()),
                active: on_menu_page,
                menu: true,
                focused: false,
            });
        }
        // The old sample prototype (`--sample-plugins`) steps aside for a real plugin.
        let real: Vec<&str> = self.tier2.iter().map(|r| r.info().id).collect();
        tabs.extend(self.home.plugins.iter().filter_map(|p| {
            if real.contains(&p.id.as_str()) {
                return None;
            }
            let t = p.tab.as_ref()?;
            Some(TopBarTab {
                id: p.id.clone(),
                label: t.label.clone(),
                active: self.active_page == ActivePage::Plugin(p.id.clone()),
                menu: false,
                focused: false,
            })
        }));

        let top_bar = TopBar::new(pal, self.anchors.clone())
            .tabs(tabs)
            .settings_open(self.active_page == ActivePage::Settings)
            .menu_open(self.menu_open)
            .inbox_open(self.inbox_open)
            .on_select_tab(cx.listener(|this, tab_id: &str, window, cx| {
                this.keyboard_focus = false;
                if this.block_for_project_editor(cx) {
                    return;
                }
                this.profile_add_open = false;
                this.inbox_open = false;
                match tab_id {
                    "home" => this.go_home(cx),
                    "notes" => this.open_notes_tab(None, cx),
                    "saved" => this.open_saved_tab(None, cx),
                    "profile" => {
                        let name = this.page.profile_name.clone();
                        let on_prof = matches!(
                            this.active_page,
                            ActivePage::Profile
                                | ActivePage::Gallery
                                | ActivePage::Workflows
                                | ActivePage::AgentView
                        );
                        if !on_prof && this.page.has_photos() {
                            this.open_profile_from_home(&name, cx);
                        } else {
                            this.active_page = ActivePage::AgentView;
                            this.navigate_to(&name, false, cx);
                        }
                    }
                    "tools" => match this.tools.last.clone() {
                        Some(id) => this.open_menu_pick(&id, window, cx),
                        None => this.toggle_tools_menu(cx),
                    },
                    id => this.open_plugin(id, cx),
                }
            }))
            .live(self.live_controls(window, cx))
            .on_tools_menu(cx.listener(|this, _, _, cx| {
                this.keyboard_focus = false;
                this.toggle_tools_menu(cx);
            }))
            .tools_menu_open(self.tools.menu_open)
            .on_profile_menu(cx.listener(|this, _, _, cx| {
                this.keyboard_focus = false;
                this.toggle_menu(cx);
            }))
            .on_search(cx.listener(|this, _, window, cx| {
                this.keyboard_focus = false;
                this.open_search(window, cx);
            }))
            .inbox(
                self.inbox_count(),
                cx.listener(|this, _, _, cx| {
                    if this.block_for_project_editor(cx) {
                        return;
                    }
                    this.inbox_open = !this.inbox_open;
                    this.menu_open = false;
                    this.search_open = false;
                    this.profile_add_open = false;
                    cx.notify();
                }),
            )
            .on_settings(cx.listener(|this, _, _, cx| {
                this.keyboard_focus = false;
                if this.active_page == ActivePage::Settings {
                    this.go_back(cx);
                } else {
                    this.open_settings(cx);
                }
            }));

        let frame = PageFrame::new(self.scroll_handle.clone(), self.page_key());
        let content = match &self.active_page {
            ActivePage::Home => {
                let focused = (self.keyboard_focus && !self.menu_open && !self.search_open)
                    .then_some(self.home_focused)
                    .flatten();
                let open_profile: StrHandler = Rc::new(cx.listener(|this, name: &str, _, cx| {
                    this.keyboard_focus = false;
                    this.open_profile_from_home(name, cx);
                }));
                let open_plugin: StrHandler = Rc::new(cx.listener(|this, id: &str, _, cx| {
                    this.keyboard_focus = false;
                    this.open_plugin(id, cx);
                }));
                let mut home =
                    HomePage::new(pal, self.home.cards.clone(), self.home.plugins.clone())
                        .focused(focused)
                        .on_open_profile(open_profile)
                        .on_open_plugin(open_plugin);
                if !self.recent.is_empty() {
                    let rows = self
                        .recent
                        .iter()
                        .map(|note| {
                            crate::components::TitleListRow::plain(
                                format!(
                                    "{}:{}",
                                    if note.saved_kind().is_some() {
                                        "saved"
                                    } else {
                                        "note"
                                    },
                                    note.id
                                ),
                                note.title(),
                            )
                        })
                        .collect();
                    let open: StrHandler = Rc::new(cx.listener(|this, key: &str, window, cx| {
                        if let Some(id) = key.strip_prefix("saved:") {
                            this.open_saved_tab(Some(id), cx);
                        } else if let Some(id) = key.strip_prefix("note:") {
                            this.open_note(id, window, cx);
                        }
                    }));
                    home = home.after(
                        crate::components::TitleList::new("home-recent", pal, rows)
                            .keyboard()
                            .heading("Recent")
                            .on_open(open),
                    );
                }
                let open_project: StrHandler = Rc::new(cx.listener(|this, name: &str, _, cx| {
                    this.keyboard_focus = false;
                    this.open_project(name, cx);
                }));
                home = home.after(
                    ProjectList::new(pal, self.home.projects.clone())
                        .problems(self.home.project_problems.clone())
                        .on_open(open_project)
                        .on_add(Box::new(cx.listener(|this, _, window, cx| {
                            this.browse_project_folders(window, cx)
                        }))),
                );
                frame.child(home)
            }

            ActivePage::NewProject => frame.children(self.render_project_editor(cx)),

            ActivePage::Project(_) | ActivePage::ProjectAgent(_) => {
                frame.children(self.render_project(cx))
            }

            ActivePage::Request(_) => match self.request.clone() {
                Some(m) => {
                    let show: IndexHandler = Rc::new(cx.listener(|this, line: &usize, _, cx| {
                        this.keyboard_focus = false;
                        this.show_in_plan(*line, cx);
                    }));
                    let open_file: StrHandler = Rc::new(cx.listener(|this, path: &str, _, cx| {
                        if let Err(e) =
                            platform::open_in_external_editor(std::path::Path::new(path))
                        {
                            this.push_toast(e, None, None, cx);
                        }
                    }));
                    frame.child(
                        RequestPage::new(
                            pal,
                            m,
                            self.notes_input.clone(),
                            self.line_anchors.clone(),
                        )
                        .hot_line(self.hot_line)
                        .on_back(Box::new(cx.listener(|this, _, _, cx| {
                            this.keyboard_focus = false;
                            this.go_home(cx);
                        })))
                        .on_show(show)
                        .on_open_file(open_file)
                        .on_send_back(Box::new(cx.listener(|this, _, window, cx| {
                            this.keyboard_focus = false;
                            this.answer_request(ReviewStatus::SentBack, window, cx);
                        })))
                        .on_approve(Box::new(cx.listener(
                            |this, _, window, cx| {
                                this.keyboard_focus = false;
                                this.answer_request(ReviewStatus::Approved, window, cx);
                            },
                        ))),
                    )
                }
                None => frame.child(empty_state("This request isn't there any more.", pal)),
            },

            ActivePage::Tool => frame.child(self.render_tool(cx)),

            ActivePage::Plugin(plugin_id)
                if self.tier2.iter().any(|r| r.info().id == plugin_id.as_str()) =>
            {
                let running = self
                    .tier2
                    .iter()
                    .find(|r| r.info().id == plugin_id.as_str());
                match running.map(|r| (r.info().name, r.page(window, cx))) {
                    Some((_, Ok(page))) => frame.child(page),
                    Some((name, Err(why))) => {
                        // Once more, so the frame after the crash turns it off and says so.
                        // Asking every time would redraw this page for ever.
                        if !self.settings.plugins_off.contains(plugin_id) {
                            cx.notify();
                        }
                        frame.child(empty_state(format!("{name}: {why}"), pal))
                    }
                    None => frame.child(empty_state("This plugin isn't loaded.", pal)),
                }
            }

            ActivePage::Plugin(plugin_id) => {
                match self
                    .home
                    .plugins
                    .iter()
                    .find(|p| &p.id == plugin_id)
                    .cloned()
                {
                    Some(p) => frame.child(
                        PluginPage::new(pal, p, self.plugin_view)
                            .on_view(cx.listener(|this, i: &usize, _, cx| {
                                this.keyboard_focus = false;
                                this.plugin_view = *i;
                                cx.notify();
                            }))
                            .on_action(cx.listener(|this, payload: &(String, String), _, cx| {
                                this.keyboard_focus = false;
                                this.handle_plugin_action(&payload.0, &payload.1, cx);
                            })),
                    ),
                    None => frame.child(empty_state("This plugin isn't loaded.", pal)),
                }
            }

            ActivePage::Settings => {
                let data = SettingsViewData {
                    hotkey: self.settings.hotkey.clone(),
                    snip_hotkey: self.settings.snip_hotkey.clone(),
                    recording: self.recording,
                    hotkey_notes: self.hotkey_notes.clone(),
                    start_at_login: self.settings.start_at_login,
                    appearance: self.settings.appearance,
                    ui_scale: self.settings.ui_scale,
                    vault_path: self.vault.root().display().to_string(),
                    claude_connected: self.claude_connected,
                    claude_preview: self.claude_preview.clone(),
                    claude_error: self.claude_error.clone(),
                    plugins: self.plugin_settings(),
                };
                frame.child(
                    SettingsPage::new(pal, data)
                        .on_plugin(cx.listener(|this, p: &(String, bool), _, cx| {
                            this.set_plugin_on(&p.0, p.1, cx);
                        }))
                        .on_plugin_action(cx.listener(|this, id: &str, window, cx| {
                            this.plugin_action(id, window, cx);
                        }))
                        .on_record(cx.listener(|this, slot: &HotkeySlot, _, cx| {
                            this.start_recording(*slot, cx);
                        }))
                        .on_cancel_record(cx.listener(|this, _, _, cx| this.cancel_recording(cx)))
                        .on_snip_off(cx.listener(|this, _, _, cx| this.turn_off_snip_hotkey(cx)))
                        .on_login(cx.listener(|this, on: &bool, _, cx| {
                            this.set_start_at_login(*on, cx);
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
                                this.claude_error = Some(INSTALL_INL_FIRST.to_string());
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
                                this.claude_error = Some(INSTALL_INL_FIRST.to_string());
                                cx.notify();
                                return;
                            };
                            match setup::claude_code(&paths, &exe, true).and_then(|p| p.apply()) {
                                Ok(_) => {
                                    this.claude_connected = true;
                                    this.claude_preview = None;
                                    this.claude_error = None;
                                    this.push_toast(
                                        "Claude Code is connected. The old files are in backups."
                                            .into(),
                                        None,
                                        None,
                                        cx,
                                    );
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
                            let snippet = setup::mcp_snippet(&inl_exe_for_snippets());
                            cx.write_to_clipboard(ClipboardItem::new_string(snippet));
                            this.push_toast("Copied the MCP snippet.".into(), None, None, cx);
                        }))
                        .on_copy_agents(cx.listener(|this, _, _, cx| {
                            let block =
                                setup::agents_block(&setup::inl_command(&inl_exe_for_snippets()));
                            cx.write_to_clipboard(ClipboardItem::new_string(block));
                            this.push_toast("Copied the AGENTS.md block.".into(), None, None, cx);
                        })),
                )
            }

            ActivePage::Profile
            | ActivePage::Gallery
            | ActivePage::Workflows
            | ActivePage::AgentView => frame.children(self.render_profile(window, cx)),
            ActivePage::Notes => frame.children(self.render_notes_tab(cx)),
            ActivePage::Saved => frame.children(
                self.render_saved(theme::layout_width(window) >= theme::PANEL_BREAKPOINT, cx),
            ),
            ActivePage::Note(_) => frame.children(self.render_note_page(cx)),
        };

        let wide_photo_panel = (self.active_page == ActivePage::Gallery
            && theme::layout_width(window) >= theme::PANEL_BREAKPOINT)
            .then(|| self.render_photo_panel(false, cx))
            .flatten()
            .or_else(|| {
                if self.active_page == ActivePage::Saved
                    && theme::layout_width(window) >= theme::PANEL_BREAKPOINT
                {
                    self.render_saved_detail(true, cx)
                } else {
                    None
                }
            });

        let query_empty = self.search_input.read(cx).value().trim().is_empty();

        // `track_focus` sits on the content under the top bar, so GPUI's focus handling never
        // eats the bar's window drags and double-clicks. Keys still bubble to `on_key_down`.
        let body = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_row()
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            // Images dropped on a profile page open the add photo card; everything else links.
            .on_drop(
                cx.listener(|this, paths: &gpui::ExternalPaths, window, cx| {
                    if this.active_page == ActivePage::Tool
                        && let Some(p) = paths.paths().first()
                        && this.drop_tool_file(p, cx)
                    {
                        return;
                    }
                    this.handle_drop_paths(paths, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                if this.active_page == ActivePage::Tool && ev.dragging() {
                    this.strip_move(&ev.position, cx);
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| this.strip_up()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(content),
            )
            .when_some(wide_photo_panel, |el, panel| el.child(panel));

        let menu = self.menu_open.then(|| {
            let highlighted = self.keyboard_focus.then_some(self.menu_focused);
            let menu = ProfileMenu::new(pal, self.page.switcher.clone(), highlighted)
                .on_select(cx.listener(|this, name: &str, _, cx| {
                    this.keyboard_focus = false;
                    this.navigate_to(name, true, cx);
                }))
                .into_any_element();
            let placed = float_at(
                "profile-menu-float",
                self.anchors.profile_tab.get(),
                FloatAlign::Left,
                menu,
                window,
                cx,
            );
            dismiss_layer(
                "profile-menu-layer",
                placed,
                cx.listener(|this, _, _, cx| {
                    this.menu_open = false;
                    cx.notify();
                }),
            )
        });

        let tools_menu = self.tools.menu_open.then(|| {
            let last = self.tools.last.clone();
            let mut entries: Vec<SwitcherEntry> = self
                .menu_plugins()
                .into_iter()
                .map(|(id, name)| {
                    let key = format!("t2:{id}");
                    SwitcherEntry {
                        is_current: last.as_deref() == Some(key.as_str()),
                        name: key,
                        title: name.to_string(),
                        depth: 0,
                    }
                })
                .collect();
            entries.extend(self.tools.tools().into_iter().map(|p| SwitcherEntry {
                name: p.id.clone(),
                title: p.name.clone(),
                depth: 0,
                is_current: last.as_deref() == Some(p.id.as_str()),
            }));
            entries.push(SwitcherEntry {
                name: String::new(),
                title: "Manage plugins…".into(),
                depth: 0,
                is_current: false,
            });
            let menu = ProfileMenu::new(pal, entries, None)
                .on_select(cx.listener(|this, id: &str, window, cx| {
                    this.keyboard_focus = false;
                    if id.is_empty() {
                        this.tools.menu_open = false;
                        this.open_settings(cx);
                    } else {
                        this.open_menu_pick(id, window, cx);
                    }
                }))
                .into_any_element();
            let placed = float_at(
                "tools-menu-float",
                self.anchors.tools_tab.get(),
                FloatAlign::Left,
                menu,
                window,
                cx,
            );
            dismiss_layer(
                "tools-menu-layer",
                placed,
                cx.listener(|this, _, _, cx| {
                    this.tools.menu_open = false;
                    cx.notify();
                }),
            )
        });

        let profile_add = (self.profile_add_open
            && matches!(
                self.active_page,
                ActivePage::Profile
                    | ActivePage::Gallery
                    | ActivePage::Workflows
                    | ActivePage::AgentView
            ))
        .then(|| {
            let menu = crate::components::ActionMenu::new(
                "profile-add-items",
                pal,
                ["Rule", "Workflow", "Prompt", "Photo"]
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            )
            .keyboard()
            .on_select(Rc::new(cx.listener(|this, index: &usize, window, cx| {
                this.profile_add_open = false;
                match *index {
                    0 => {
                        if let Some(ref capture) = this.on_open_capture {
                            capture(
                                CaptureStart {
                                    profile: Some(this.page.profile_name.clone()),
                                    rule: true,
                                    ..Default::default()
                                },
                                cx,
                            );
                        }
                    }
                    1 => {
                        this.open_workflows(cx);
                        this.edit_workflow(
                            inline_core::ProfileTextKind::Workflow,
                            None,
                            window,
                            cx,
                        );
                    }
                    2 => {
                        this.open_workflows(cx);
                        this.edit_workflow(inline_core::ProfileTextKind::Prompt, None, window, cx);
                    }
                    3 => this.browse_profile_photo(window, cx),
                    _ => {}
                }
                cx.notify();
            })))
            .into_any_element();
            let placed = float_at(
                "profile-add-float",
                self.profile_add_anchor.get(),
                FloatAlign::Right,
                menu,
                window,
                cx,
            );
            dismiss_layer(
                "profile-add-layer",
                placed,
                cx.listener(|this, _, _, cx| {
                    this.profile_add_open = false;
                    cx.notify();
                }),
            )
        });
        let inbox = self.inbox_open.then(|| self.render_inbox(window, cx));
        let note_float = self.render_note_floats(window, cx);

        div()
            .relative()
            .size_full()
            .bg(pal.shell)
            .text_color(pal.text)
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_key_down(cx.listener(Self::on_key_down))
            .child(top_bar)
            .child(body)
            .when_some(menu, |el, m| el.child(m))
            .when_some(tools_menu, |el, m| el.child(m))
            .when_some(profile_add, |el, m| el.child(m))
            .when_some(inbox, |el, inbox| el.child(inbox))
            .when_some(note_float, |el, m| el.child(m))
            .when(self.search_open, |el| {
                el.child(
                    SearchPanel::new(
                        pal,
                        self.search_input.clone(),
                        self.anchors.search.get(),
                        query_empty,
                        self.search_rows.clone(),
                        self.search_selected,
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
                    ToastStack::new(pal, self.toasts.clone()).on_action(cx.listener(
                        |this, payload: &(u64, String), _, cx| {
                            this.handle_toast_undo(payload.0, &payload.1, cx);
                        },
                    )),
                )
            })
    }
}

const INSTALL_INL_FIRST: &str = "Install inl first (cargo install --path crates/inl). Inline won't point Claude Code at a Cargo target folder.";

/// The `inl` path to put in copied snippets: the hooked one, an installed one, or plain `inl`.
fn inl_exe_for_snippets() -> PathBuf {
    setup::claude_code_hook_exe(&ClaudePaths::default_paths())
        .filter(|p| !setup::is_cargo_target_path(p))
        .or_else(find_stable_inl_exe)
        .unwrap_or_else(|| PathBuf::from("inl"))
}

/// Lets activation detect external changes even before the watcher fires: a change-journal
/// mark where the volume has one (exact, and no file is touched), else every file's stamp.
#[derive(Debug, Clone)]
struct VaultStamp {
    journal: Option<inline_core::ContentMark>,
    notes: Vec<ContentStamp>,
    other: Vec<ContentStamp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ContentStamp {
    path: PathBuf,
    size: u64,
    modified: std::time::SystemTime,
    created: Option<std::time::SystemTime>,
}

impl VaultStamp {
    fn capture(vault: &Vault) -> Option<Self> {
        if let Some(mark) = vault.content_mark() {
            return Some(Self {
                journal: Some(mark),
                notes: Vec::new(),
                other: Vec::new(),
            });
        }
        Self::capture_files(vault)
    }

    /// Every content file's size and times, for volumes without a change journal.
    fn capture_files(vault: &Vault) -> Option<Self> {
        let mut notes = Vec::new();
        let mut other = Vec::new();
        Self::collect(&vault.root().join("notes"), &mut notes).ok()?;
        for folder in ["profiles", "projects", "reviews"] {
            Self::collect(&vault.root().join(folder), &mut other).ok()?;
        }
        for entries in [&mut notes, &mut other] {
            entries.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        }
        Some(Self {
            journal: None,
            notes,
            other,
        })
    }

    /// What changed since this stamp. With a journal mark the journal answers (up to now);
    /// file stamps compare with `current`, a fresh capture. Unsure means changed.
    fn change(&mut self, vault: &Vault, current: Option<&Self>) -> ContentChange {
        if let Some(mark) = &mut self.journal {
            return vault
                .content_changes_since(mark)
                .unwrap_or(ContentChange::Other);
        }
        match current.filter(|current| current.journal.is_none()) {
            Some(current) if self.other != current.other => ContentChange::Other,
            Some(current) if self.notes != current.notes => ContentChange::NotesOnly,
            Some(_) => ContentChange::Nothing,
            None => ContentChange::Other,
        }
    }

    fn collect(dir: &std::path::Path, entries: &mut Vec<ContentStamp>) -> std::io::Result<()> {
        let children = match std::fs::read_dir(dir) {
            Ok(children) => children,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        for child in children {
            let child = child?;
            if child.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let kind = child.file_type()?;
            if kind.is_dir() {
                Self::collect(&child.path(), entries)?;
                continue;
            }
            let meta = child.metadata()?;
            entries.push(ContentStamp {
                path: child.path(),
                size: meta.len(),
                modified: meta.modified()?,
                created: meta.created().ok(),
            });
        }
        Ok(())
    }
}

fn inbox_row_count(
    needs: &[NeedItem],
    rules: &std::collections::HashMap<String, Vec<InboxRuleRow>>,
) -> usize {
    needs
        .iter()
        .map(|item| match &item.target {
            NeedTarget::Rules(profile) => rules.get(profile).map_or(1, |group| group.len().max(1)),
            _ => 1,
        })
        .sum()
}

fn inbox_rules(
    profiles: &[inline_core::Profile],
) -> std::collections::HashMap<String, Vec<InboxRuleRow>> {
    profiles
        .iter()
        .filter_map(|profile| {
            let profile_title = profile.title();
            let rows: Vec<_> = crate::model::review_items(profile)
                .into_iter()
                .map(|item| InboxRuleRow {
                    id: item.id.clone(),
                    profile_title: profile_title.clone(),
                    by: crate::model::display_author(item.doc.get_str("by")),
                    text: item.text(),
                    is_proposed: item.is_proposed(),
                })
                .collect();
            (!rows.is_empty()).then(|| (profile.name.clone(), rows))
        })
        .collect()
}

fn remove_confirmed(vault: &Vault, source: &RowSource) -> inline_core::Result<Saved> {
    match source {
        RowSource::Item { id, .. } => vault.remove_item(id),
        RowSource::ProfileBullet {
            profile,
            section,
            index,
            expected_text,
            expected_section,
            ..
        } => vault.edit_profile_bullet_in_section_checked(
            profile,
            section,
            *index,
            expected_text,
            expected_section,
            None,
        ),
        RowSource::ProfileLink { .. } => Err(inline_core::Error::Invalid(
            "This row cannot be removed.".into(),
        )),
    }
}

fn note_index(slot: HotkeySlot) -> usize {
    match slot {
        HotkeySlot::Show => 0,
        HotkeySlot::Snip => 1,
    }
}

/// Whether saving a note or letter in Quick Capture should navigate the main window to it.
/// Never replaces an already-open note (which would wipe drafts) and never navigates away
/// from a note that has unfinished draft text, an attached image, or an active inline edit.
fn should_open_note_after_capture(
    active: &ActivePage,
    saved_kind: &str,
    saved_id: &str,
    has_active_note_draft: bool,
) -> bool {
    if !matches!(saved_kind, "note" | "letter") {
        return false;
    }
    match active {
        ActivePage::Notes => true,
        ActivePage::Note(cur) => cur != saved_id && !has_active_note_draft,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reload_does_not_transfer_profile_remove_confirmation() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = Vault::open(tmp.path()).unwrap();
        let profile = vault.profile_file_path("main").unwrap();
        let initial = "## How to work\n- First bullet\n- Confirmed bullet\n- Third bullet\n\n## Skills\n- Other skill\n";
        for updated in [
            initial.replace("- First bullet", "- Insertion\n- First bullet"),
            initial.replace("- First bullet\n", ""),
            initial.replace("Confirmed bullet", "Replacement bullet"),
            initial.replace("Other skill", "Updated unrelated skill"),
        ] {
            let rows = || {
                PageModel::load(&vault, "main")
                    .sections
                    .into_iter()
                    .find(|section| section.label == "How to work")
                    .unwrap()
                    .rows
            };
            std::fs::write(&profile, initial).unwrap();
            let first_click = rows().remove(1);
            let confirm = RemoveConfirmation {
                row_id: first_click.id,
                source: first_click.source,
                started: Instant::now(),
            };
            std::fs::write(&profile, &updated).unwrap();
            let new_row = rows().remove(1);
            if updated.contains("Updated unrelated skill") {
                assert!(confirm.matches(&new_row.id, &new_row.source));
                remove_confirmed(&vault, &confirm.source).unwrap();
                let result = std::fs::read_to_string(&profile).unwrap();
                assert!(!result.contains("Confirmed bullet"));
                assert!(result.contains("Updated unrelated skill"));
            } else {
                assert!(!confirm.matches(&new_row.id, &new_row.source));
                assert!(matches!(
                    remove_confirmed(&vault, &confirm.source),
                    Err(inline_core::Error::Conflict(_))
                ));
                assert_eq!(std::fs::read_to_string(&profile).unwrap(), updated);
            }
        }
    }

    #[test]
    fn activation_stamp_ignores_reads_and_detects_nested_external_changes() {
        // Both kinds of stamp: the journal mark (where the volume has one) and file stamps.
        for capture in [VaultStamp::capture, VaultStamp::capture_files] {
            let tmp = tempfile::tempdir().unwrap();
            let vault = Vault::open(tmp.path())
                .unwrap()
                .with_git_env(Default::default());
            vault.start().unwrap();
            std::fs::create_dir_all(tmp.path().join("notes")).unwrap();
            let before = capture(&vault).unwrap();
            vault.start().unwrap();
            vault.load_profile("ui").unwrap();
            vault.search("typography", None).unwrap();
            let now = capture(&vault).unwrap();
            assert_eq!(
                before.clone().change(&vault, Some(&now)),
                ContentChange::Nothing
            );
            vault
                .add_note(inline_core::NewNote {
                    body: "New note".into(),
                    ..Default::default()
                })
                .unwrap();
            let after_note = capture(&vault).unwrap();
            assert_eq!(
                before.clone().change(&vault, Some(&after_note)),
                ContentChange::NotesOnly
            );
            let profile = vault.profile_file_path("ui").unwrap();
            let contents = std::fs::read_to_string(&profile).unwrap();
            std::fs::write(&profile, format!("{contents}\nNew guide\n")).unwrap();
            let after_profile = capture(&vault).unwrap();
            assert_eq!(
                after_note.clone().change(&vault, Some(&after_profile)),
                ContentChange::Other
            );
        }
    }

    #[test]
    fn capture_save_preserves_open_note_draft_and_same_note_state() {
        // Adding to the currently open note reloads in place without calling open_note.
        assert!(!should_open_note_after_capture(
            &ActivePage::Note("n1".into()),
            "note",
            "n1",
            false,
        ));
        assert!(!should_open_note_after_capture(
            &ActivePage::Note("n1".into()),
            "note",
            "n1",
            true,
        ));
        // Saving a different note while a draft/image/edit is active keeps the user's draft.
        assert!(!should_open_note_after_capture(
            &ActivePage::Note("n1".into()),
            "note",
            "n2",
            true,
        ));
        // Saving a different note with no active draft navigates to the new note.
        assert!(should_open_note_after_capture(
            &ActivePage::Note("n1".into()),
            "note",
            "n2",
            false,
        ));
        // From the Notes list, saving a note or letter opens it.
        assert!(should_open_note_after_capture(
            &ActivePage::Notes,
            "letter",
            "l1",
            false,
        ));
        // Saving a rule/memory/reference never navigates away.
        assert!(!should_open_note_after_capture(
            &ActivePage::Notes,
            "rule",
            "r1",
            false,
        ));
        assert!(!should_open_note_after_capture(
            &ActivePage::Profile,
            "note",
            "n2",
            false,
        ));
    }

    #[test]
    fn inbox_rules_include_proposed_and_live_unreviewed_and_count_matches_rows() {
        let tmp = tempfile::tempdir().unwrap();
        let user = Vault::open(tmp.path())
            .unwrap()
            .with_agent("you")
            .with_git_env(Default::default());
        let agent = user.clone().with_agent("claude-code");
        agent
            .add_rule(inline_core::AddRule {
                profile: "ui".into(),
                level: inline_core::Level::Prefer,
                text: "First proposed rule.".into(),
                why: None,
                user_said: None,
                screenshot: None,
            })
            .unwrap();
        agent
            .add_rule(inline_core::AddRule {
                profile: "ui".into(),
                level: inline_core::Level::Avoid,
                text: "Second proposed rule.".into(),
                why: None,
                user_said: None,
                screenshot: None,
            })
            .unwrap();
        agent
            .add_rule(inline_core::AddRule {
                profile: "ui".into(),
                level: inline_core::Level::Prefer,
                text: "Live unreviewed rule.".into(),
                why: None,
                user_said: Some("I like this spacing".into()),
                screenshot: None,
            })
            .unwrap();
        let (home, profiles, _) =
            HomeModel::load_with_data(&user, &ThumbCache::default(), false, &[]);
        let rules = inbox_rules(&profiles);
        let ui_rows = rules.get("ui").expect("ui inbox rows");
        assert_eq!(ui_rows.len(), 3);
        assert_eq!(ui_rows.iter().filter(|r| r.is_proposed).count(), 2);
        assert_eq!(ui_rows.iter().filter(|r| !r.is_proposed).count(), 1);
        assert!(ui_rows.iter().all(|r| r.profile_title == "UI"));
        // Even though home.needs collapses UI rules into 1 NeedItem, inbox_row_count counts all 3 rows.
        assert_eq!(home.needs.len(), 1);
        assert_eq!(inbox_row_count(&home.needs, &rules), 3);
    }

    #[test]
    fn home_cards_and_page_model_integrate_saved_pictures_and_workflows() {
        const TINY_PNG: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99,
            0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        let tmp = tempfile::tempdir().unwrap();
        let vault = Vault::open(tmp.path())
            .unwrap()
            .with_agent("you")
            .with_git_env(Default::default());
        let saved_pic = vault
            .save_item(inline_core::NewSaved {
                title: Some("Warm card".into()),
                body: "Nice contrast".into(),
                about: Some("profile:ui".into()),
                share: Some(false),
                image: Some(inline_core::ImageInput::Bytes(TINY_PNG.to_vec())),
                url: None,
            })
            .unwrap();
        let thumb_dir = tempfile::tempdir().unwrap();
        let thumbs = ThumbCache::new(thumb_dir.path().to_path_buf());
        let (home, profiles, _) = HomeModel::load_with_data(&vault, &thumbs, false, &[]);
        let ui_card = home.cards.iter().find(|c| c.name == "ui").unwrap();
        assert_eq!(ui_card.photos.len(), 1);
        let ui_page = PageModel::from_loaded_profiles_with_saved(
            &vault,
            "ui",
            &thumbs,
            &profiles,
            Some(&home.saved),
        );
        assert!(ui_page.has_workflows);
        assert!(ui_page.has_photos());
        let pic = ui_page
            .photos
            .iter()
            .find(|p| p.item_id == saved_pic.id)
            .expect("saved picture in gallery");
        assert!(pic.is_saved);
        assert!(!ui_page.rendered_text.contains(&saved_pic.id));
        let main_page = PageModel::from_loaded_profiles_with_saved(
            &vault,
            "main",
            &thumbs,
            &profiles,
            Some(&home.saved),
        );
        assert!(!main_page.has_workflows);
    }
}
