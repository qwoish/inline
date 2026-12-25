//! Main window view: Home, profile pages (Rules, Review, Agent view), plugin tabs, Search,
//! Settings and toasts, in the "Type" look.
//!
//! Composes only `crate::components` and `crate::theme`.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, ScrollHandle, Styled, Subscription, Window,
    div, prelude::FluentBuilder,
};
use gpui_component::WindowExt as _;
use gpui_component::input::{InputEvent, InputState};
use inline_core::setup::{self, ClaudePaths};
use inline_core::{ContentChange, ReviewStatus, Saved, Vault};

use crate::assets;
use crate::clipboard::ClipboardTracker;
use crate::components::settings_page::{self, BrokenTheme, ThemeChoice};
use crate::components::{
    AgentLine, AgentSheet, Button, ButtonKind, CaptureKind, Cover, FloatAlign, GuideRule,
    HotkeyNote, IndexHandler, InlineEditor, LineAnchors, MotionPrefs, NOTES_PLACEHOLDER,
    OpenedRule, PageFrame, PlaceTabs, PluginPage, ProfileSection, ProjectOverview, RequestPage,
    RuleRow, RuleShape, Segmented, SettingsPage, SettingsViewData, Steps, StrHandler,
    TitleBarAnchors, ToastItem, ToastStack, Vow, WaitingLine, Wall, count_word, dismiss_layer,
    empty_state, float_at, guide_column, guide_part, guide_width, page_stack, reading_column,
    reading_width, said_stack, sentence_case, side_by_side, sync_component_theme, vow_lines,
};
use crate::hotkey_tray::{AppEvent, HotkeySlot, HotkeyTrayHandle, SLOTS};
use crate::keys::{self, Hotkey, Mods};
use crate::model::{HomeModel, PageModel, RowData, RowSource};
use crate::needs::{NeedItem, NeedTarget, ProjectModel, RequestModel};
use crate::platform;
use crate::settings::{AppSettings, Appearance};
use crate::theme::{self, ThemeMode};
use crate::thumbs::ThumbCache;
use crate::views::capture_window::CaptureStart;
use crate::window_keys::{self, WindowKey};

mod actions;
mod boards;
mod categories;
pub(crate) mod clips;
mod drive;
mod find;
mod gallery;
mod history;
mod home;
mod items;
mod knock;
mod lead;
mod leaving;
mod links;
mod lookout;
mod make;
mod messages;
mod note_body;
mod notes;
mod picks;
mod places;
mod projects;
mod saved;
mod shell;
mod spellbook;
mod tools;
mod tour;
pub(crate) mod undo;
mod workflows;

/// How many notes and saved things Inline remembers as touched last.
const RECENT: usize = 16;

const SCALE_STEPS: [f32; 4] = [0.90, 1.0, 1.25, 1.5];

#[derive(Debug, Clone)]
pub struct LaunchOptions {
    pub profile: String,
    pub start_home: bool,
    /// Opens this address (`--at`), such as `note:01J…` or `tools` (tabs.rs).
    pub start_at: Option<String>,
    pub sample_plugins: bool,
    /// Starts with every Tier 2 plugin off (`--no-plugins`).
    pub no_plugins: bool,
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
    /// Inline stopped unexpectedly last time, and this is what it wrote (crash.rs).
    pub crash_log: Option<PathBuf>,
    /// Starts the tour at this step (`--tour <step>`), for pictures of it.
    pub start_tour: Option<usize>,
    /// Part of settings.toml couldn't be read at start, and what was done about it.
    pub settings_problem: Option<String>,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            profile: "main".to_string(),
            start_home: true,
            start_at: None,
            sample_plugins: false,
            no_plugins: false,
            start_plugin_tab: None,
            start_tool: None,
            start_tool_file: None,
            start_markup: None,
            appearance_override: None,
            scale_override: None,
            open_index: None,
            start_edit_index: None,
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
            crash_log: None,
            start_tour: None,
            settings_problem: None,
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
    /// The boards that belong to a profile.
    ProfileBoards,
    AgentView,
    /// Every profile.
    Profiles,
    /// Every project.
    Projects,
    /// A project's Overview, by name.
    Project(String),
    NewProject,
    /// A project's Agent view.
    ProjectAgent(String),
    /// A request for review, by id.
    Request(String),
    /// The Notes tab.
    Notes,
    /// Messages, with a conversation open by its id.
    Messages(Option<String>),
    Saved,
    /// A recording that plays (`self.player`), by its file's name.
    Recording(String),
    /// A note or letter, by id.
    Note(String),
    /// The open Tier 1 tool (`tools.open`).
    Tool,
    /// The shelf of every tool.
    Tools,
    /// What happened, what was deleted, what was declined.
    History,
    /// Words for prompting, and one of them by its id. Empty: one you're adding.
    Spellbook,
    Spell(String),
    /// The Boards page with nothing picked, and a board by its file name.
    Boards,
    Board(String),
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
    said: Option<String>,
    is_proposed: bool,
    stance: Option<crate::components::inbox::Stance>,
    kind: inline_core::Kind,
}

/// What a toast's button carries when it goes to Settings › About instead of undoing.
const SHOW_ABOUT: &str = "show:about";

pub type AppearanceSyncCallback = Rc<dyn Fn(ThemeMode, f32, &mut App) + 'static>;
pub type OpenCaptureCallback = Rc<dyn Fn(CaptureStart, &mut App) + 'static>;

pub struct MainWindow {
    vault: Vault,
    settings: AppSettings,
    settings_path: PathBuf,
    hotkey_handle: Option<Rc<HotkeyTrayHandle>>,
    /// A sentence under each hotkey's recorder: Show, then Snip.
    hotkey_notes: [Option<HotkeyNote>; SLOTS],
    /// The hotkey being recorded; Settings shows "Press a key".
    recording: Option<HotkeySlot>,
    event_tx: async_channel::Sender<AppEvent>,
    hwnd: Option<isize>,
    /// In the tray or minimised for a while: drawn with small copies only (`leaving.rs`).
    out_of_sight: bool,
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
    /// Note files already reported as unreadable (`tell_unreadable_notes`).
    told_unreadable: Vec<String>,
    /// The first-start tour, when it's showing.
    tour: tour::TourUi,
    /// Why settings.toml couldn't be saved, said once at the next frame.
    save_problem: std::cell::Cell<Option<String>>,
    /// What the update folder holds.
    updates: tour::UpdateUi,
    home: HomeModel,
    page: PageModel,
    thumbs: ThumbCache,
    active_page: ActivePage,
    saved: saved::SavedUi,
    clips: clips::ClipsUi,
    /// Several picked in Saved or References.
    picks: picks::PicksUi,
    /// The recording that's open, while its page is.
    player: Option<Entity<crate::player::PlayerView>>,
    faces: home::FacesUi,
    history: history::HistoryUi,
    /// Ctrl+F's bar while it's open.
    find: Option<find::Find>,
    clipboard_allowed: bool,
    file_picker_allowed: bool,
    project_editor: Option<projects::ProjectEditor>,
    project_browse_pending: bool,
    workflows: workflows::WorkflowsUi,
    profile_add_anchor: crate::components::Anchor,
    profile_add_open: bool,
    recent: Vec<inline_core::Note>,
    shell: shell::ShellUi,
    closing: Closing,
    /// Home's box that keeps whatever you put in it.
    catch_input: Entity<InputState>,
    /// Writes down what's typed on Home once you stop.
    draft_soon: Option<gpui::Task<()>>,
    _catch_sub: Subscription,
    _focus_sub: Subscription,
    /// Whether Home's Needs you list is expanded below the slim banner.
    inbox_open: bool,
    inbox_rules: std::collections::HashMap<String, Vec<InboxRuleRow>>,
    /// Places whose things all show in the Inbox, past the first few.
    inbox_all: std::collections::HashSet<String>,
    profiles_cache: Vec<inline_core::Profile>,
    plugin_view: usize,
    /// A plugin has something over the window (`Plugin::over`): it has the keys.
    plugin_over: bool,
    /// What agents saved that Windows hasn't said yet.
    news: crate::notices::Watch,
    anchors: Rc<TitleBarAnchors>,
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
    search_open: bool,
    search_input: Entity<InputState>,
    local_search: Option<inline_core::SearchSnapshot>,
    local_search_pending: bool,
    local_search_revision: u64,
    search_selected: usize,
    search_snapshot: Option<inline_core::SearchSnapshot>,
    _search_sub: Subscription,
    /// Cached project list and lightweight vault directory stamp for fast window activation.
    projects_cache: Vec<inline_core::Project>,
    vault_stamp: Option<VaultStamp>,
    /// The day and time reminders were last looked at, and when the next one comes, once
    /// that's been looked up.
    reminder_date: String,
    reminder_next: Option<Option<String>>,
    /// The weekly copy of the vault.
    copies: tour::Copies,
    reload_pending: bool,
    theme_mode: ThemeMode,
    reduce_motion: bool,
    focused_row: Option<usize>,
    keyboard_focus: bool,
    /// The list's edge is being dragged: where the press was, and the width then.
    list_drag: Option<(gpui::Pixels, f32)>,
    /// Settings floats over the page, which stays as it was underneath.
    settings_open: bool,
    /// The group Settings shows, its search, and the themes there are to pick.
    settings_group: crate::settings::Group,
    /// The day this version came onto this PC, for Settings › About.
    installed_on: Option<String>,
    settings_search: Entity<InputState>,
    _settings_search_sub: Subscription,
    settings_themes: Vec<inline_core::ThemeEntry>,
    settings_scroll: gpui::ScrollHandle,
    make: make::MakeUi,
    copied: bool,
    toasts: Vec<ToastItem>,
    /// Settings › About shows what older versions brought too.
    earlier_versions: bool,
    toast_pointed: bool,
    /// Something being given another name.
    renaming: Option<places::Renaming>,
    /// Changes with a later id were made since the window opened.
    started_at: String,
    next_toast_id: u64,
    claude_connected: bool,
    claude_older: bool,
    others_connected: Vec<setup::Tool>,
    claude_connecting: bool,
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
    boards: boards::BoardsUi,
    spells: spellbook::SpellbookUi,
    lead: lead::LeadUi,
    messages: messages::MessagesUi,
}

pub use leaving::Closing;

pub struct MainWindowInit {
    pub closing: Closing,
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

/// What a profile's Add offers, and what each is to `add_to_profile`.
const ADD_TO_PROFILE: [(&str, usize); 5] = [
    ("Reference", 3),
    ("Rule", 0),
    ("Workflow", 1),
    ("Prompt", 2),
    ("Board", 4),
];

/// How long after the last letter what's typed on Home is written down.
const DRAFT_AFTER: std::time::Duration = std::time::Duration::from_secs(1);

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
        let reduce_motion = settings.motion.reduce(platform::reduce_motion_enabled());
        cx.set_global(capture_settings(&settings, &settings_path));
        cx.set_global(MotionPrefs {
            reduce: reduce_motion,
        });

        theme::apply_ui_scale(window, settings.ui_scale);
        sync_component_theme(theme_mode.palette(), settings.ui_scale, cx);
        crate::note_editor::apply(theme_mode.palette(), cx);

        cx.set_global(crate::first_party::knock_tab::KnockPath(
            inline_core::knock_exe(settings.knock_exe.as_deref()),
        ));
        cx.set_global(crate::first_party::Allowed {
            clipboard: init.clipboard_allowed,
            file_picker: init.file_picker_allowed,
            // A test run off the screen never captures it.
            screen: init.file_picker_allowed,
        });
        let tier2 = crate::tier2::start(&vault, &mut settings, &settings_path, opts.no_plugins, cx);
        let weak = cx.weak_entity();
        // Tab is handled as an action before any key listener sees it, so it's watched
        // here: from then on focus rings show, until the mouse is pressed.
        // No light frame from Windows round the window: its edge is the app's own colour.
        colour_window_frame(crate::platform::hwnd_of(window), theme_mode);
        let tabs_watched = cx.observe_keystrokes(|this: &mut Self, ev, _, cx| {
            if ev.keystroke.key == "tab" && !this.keyboard_focus {
                this.keyboard_focus = true;
                cx.notify();
            }
        });
        Self::watch_out_of_sight(window, cx);
        let mut tier2_subscriptions: Vec<gpui::Subscription> = vec![tabs_watched];
        let tier2_subscriptions_more = tier2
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
            .collect::<Vec<_>>();
        tier2_subscriptions.extend(tier2_subscriptions_more);
        // A note's writing saves a moment after the last key. Quitting or closing the window
        // inside that moment saves it there and then.
        // What Knock's bar says is followed as it changes, outside drawing.
        tier2_subscriptions.push(
            cx.observe_global::<crate::first_party::knock_tab::KnockLive>(|this: &mut Self, cx| {
                this.sync_knock_live(cx)
            }),
        );
        tier2_subscriptions.push(cx.on_app_quit(|this: &mut Self, cx| {
            this.save_note_body(cx);
            this.keep_for_next_time(cx);
            async {}
        }));
        let me = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            me.update(cx, |this, cx| this.close_asked(window, cx))
                .unwrap_or(true)
        });

        let thumbs = ThumbCache::default();
        let load_t0 = std::time::Instant::now();
        // Startup builds Home, the page and its lists from one read of the notes folder.
        let startup_batch = vault.read_batch();
        let vault_stamp = VaultStamp::capture(&vault);
        let reminder_date = crate::notes_model::local_moment();
        let (home, loaded_profiles, projects_cache) =
            HomeModel::load_with_data(&vault, opts.sample_plugins, &[]);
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
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Go to anything"));
        let search_sub =
            cx.subscribe_in(&search_input, window, |this, _, ev, window, cx| match ev {
                InputEvent::Change => this.refresh_search(cx),
                InputEvent::PressEnter { .. } => {
                    this.pick_found(this.search_selected, false, window, cx)
                }
                _ => {}
            });

        let settings_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
        let settings_search_sub = cx.subscribe_in(&settings_search, window, |_, _, ev, _, cx| {
            if let InputEvent::Change = ev {
                cx.notify();
            }
        });
        let settings_themes = inline_core::all_themes(&crate::settings::themes_dir(&settings_path));

        let draft = std::mem::take(&mut settings.home_draft);
        let catch_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Write a note, or paste a link")
                .default_value(draft)
        });
        let catch_sub = cx.subscribe_in(&catch_input, window, |this, _, ev, window, cx| {
            match ev {
                InputEvent::PressEnter { .. } => this.catch(window, cx),
                // Written down a moment after you stop, so a crash doesn't lose it.
                InputEvent::Change => {
                    this.draft_soon = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(DRAFT_AFTER).await;
                        let _ = this.update(cx, |this, cx| this.keep_for_next_time(cx));
                    }));
                }
                _ => {}
            }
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

        let active_page = if let Some(ref tab_id) = opts.start_plugin_tab {
            ActivePage::Plugin(tab_id.clone())
        } else if opts.start_agent_view {
            ActivePage::AgentView
        } else if opts.start_gallery || opts.start_photo.is_some() {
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
        let hotkey_notes = hotkey_handle
            .as_ref()
            .map(|h| h.initial_errors.clone().map(|e| e.map(HotkeyNote::error)))
            .unwrap_or_default();
        // A key another app has already does nothing here, so it's said at the start and not
        // only in Settings.
        let hotkey_troubles: Vec<String> = hotkey_handle
            .as_ref()
            .map(|h| {
                h.initial_errors
                    .iter()
                    .flatten()
                    .map(|e| format!("{e} Pick another in Settings."))
                    .collect()
            })
            .unwrap_or_default();
        let claude_connected = check_claude_connected();

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window);
        // Clicking a card focuses it, and opening it often takes the card away. Without this
        // the next key, Escape or Ctrl+K, would have nowhere to go.
        let focus_sub = cx.on_focus_lost(window, |this: &mut Self, window, _| {
            this.focus_handle.focus(window);
        });
        let gallery = gallery::GalleryUi::new(window, cx);
        let notes = notes::NotesUi::new(window, cx);

        let recent = vault.recent_notes(RECENT);
        crate::marks::set_vault(&vault);
        let shell = shell::ShellUi::new(&settings);
        let mut this = Self {
            vault,
            settings,
            settings_path,
            hotkey_handle,
            hotkey_notes,
            recording: None,
            event_tx: init.event_tx,
            hwnd: platform::hwnd_of(window),
            out_of_sight: false,
            on_appearance_changed,
            on_open_capture,
            sample_plugins: opts.sample_plugins,
            accepted_plugin_ids: Vec::new(),
            tier2: tier2.running,
            tools: tools::ToolsUi::default(),
            _tier2_subscriptions: tier2_subscriptions,
            startup_notes: opts
                .crash_log
                .iter()
                .map(|log| {
                    format!(
                        "Inline stopped unexpectedly last time. What happened is written in {}.",
                        log.display()
                    )
                })
                .chain(opts.settings_problem.clone())
                .chain(tier2.notes)
                .chain(hotkey_troubles)
                .collect(),
            told_unreadable: Vec::new(),
            tour: tour::TourUi::default(),
            save_problem: std::cell::Cell::new(None),
            updates: tour::UpdateUi::default(),
            home,
            page,
            thumbs,
            active_page,
            saved: saved::SavedUi::default(),
            clips: clips::ClipsUi::default(),
            picks: picks::PicksUi::default(),
            player: None,
            faces: home::FacesUi::default(),
            history: history::HistoryUi::default(),
            find: None,
            clipboard_allowed: init.clipboard_allowed,
            file_picker_allowed: init.file_picker_allowed,
            project_editor: None,
            project_browse_pending: false,
            workflows: workflows::WorkflowsUi::default(),
            profile_add_anchor: Rc::new(std::cell::Cell::new(None)),
            profile_add_open: false,
            recent,
            shell,
            closing: init.closing,
            catch_input,
            draft_soon: None,
            _catch_sub: catch_sub,
            _focus_sub: focus_sub,
            inbox_open: opts.start_needs_expanded,
            inbox_rules: inbox_rules(&loaded_profiles),
            inbox_all: Default::default(),
            profiles_cache: loaded_profiles,
            plugin_view: 0,
            plugin_over: false,
            news: Default::default(),
            anchors: Rc::new(TitleBarAnchors::default()),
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
            search_open: opts.start_search_open,
            search_input,
            local_search: None,
            local_search_pending: false,
            local_search_revision: 0,
            search_selected: 0,
            search_snapshot,
            _search_sub: search_sub,
            projects_cache,
            vault_stamp,
            reminder_date,
            reminder_next: None,
            copies: tour::Copies::default(),
            reload_pending: false,
            theme_mode,
            reduce_motion,
            focused_row: None,
            keyboard_focus: false,
            list_drag: None,
            settings_open: opts.start_settings_open,
            settings_group: crate::settings::Group::General,
            installed_on: tour::installed_on(),
            settings_search,
            _settings_search_sub: settings_search_sub,
            settings_themes,
            settings_scroll: gpui::ScrollHandle::new(),
            make: Default::default(),
            copied: false,
            toasts: Vec::new(),
            earlier_versions: false,
            toast_pointed: false,
            renaming: None,
            started_at: inline_core::new_change_id(),
            next_toast_id: 1,
            claude_connected,
            claude_older: !claude_connected && claude_hook_there(),
            others_connected: Vec::new(),
            claude_connecting: false,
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
            boards: boards::BoardsUi::default(),
            spells: Default::default(),
            lead: Default::default(),
            messages: messages::MessagesUi::default(),
        };
        this.refresh_board_list();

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

        this.tell_news(cx);
        this.rebuild_saved_entries();
        if opts.start_gallery {
            this.active_page = ActivePage::Gallery;
        }
        if let Some(pic) = opts.start_markup.clone() {
            crate::first_party::open_in_markup(&pic, cx);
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
            this.drive(&sequence, window, cx);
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
        // Launch flags open a page of their own. Otherwise the tabs from last time come back.
        if let Some(at) = opts.start_at.as_deref() {
            if let Some(address) = crate::tabs::Address::parse(at) {
                this.open_address(&address, window, cx);
            }
        } else if this.active_page == ActivePage::Home && !opts.bench_4c {
            this.show_tab(window, cx);
        }
        drop(startup_batch);

        this.give_copies_their_own_ids(cx);
        this.tell_unreadable_notes(cx);
        this.watch_for_updates(cx);
        this.watch_for_copies(cx);
        this.say_what_s_new();
        // The tour shows on the first start, and at a step for pictures (`--tour <step>`).
        let tour_at = opts.start_tour.or((!this.settings.tour_seen).then_some(0));
        if let Some(step) = tour_at {
            this.start_tour(window, cx);
            if step > 0 {
                this.tour_go(step, window, cx);
            }
        }

        if opts.start_review && this.active_page == ActivePage::Profile {
            this.review_mode = this.page.review_count() > 0;
        }

        if opts.start_search_open {
            let typed = opts.start_search_query.clone().unwrap_or_default();
            this.open_go(&typed, false, window, cx);
        }

        if opts.start_recording {
            this.start_recording(HotkeySlot::Show, cx);
            if let Some(spec) = opts.press_hotkey.as_deref()
                && let Ok(hk) = keys::parse(spec)
            {
                this.on_key_recorded(hk.key.vk, hk.mods, cx);
            }
        }

        this.remember_covers();
        this.find_covers(cx);
        // Saved's small pictures load in the background once Inline has settled, so Saved
        // opens with every picture already there.
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            let _ = this.update(cx, |view, cx| view.warm_saved(cx));
        })
        .detach();

        // Conversations everyone answered longer ago than Settings keeps them are cleared,
        // once a start, off the window's thread.
        {
            let vault = this.vault.clone();
            let keep_days = u64::from(this.settings.keep_days);
            cx.background_executor()
                .spawn(async move {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0);
                    let _ = vault.clear_messages_after(now, keep_days);
                })
                .detach();
        }
        // Messages and previews are read once the window is up, and again when they change.
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            let _ = this.update(cx, |view, cx| {
                view.refresh_activity(cx);
                // Projects from before boards came with them get one, once: a board you
                // remove stays gone.
                if !view.settings.project_boards {
                    view.settings.project_boards = true;
                    view.persist_settings();
                    if view.vault.give_projects_boards() > 0 {
                        view.reload_from_vault(cx);
                    }
                }
            });
        })
        .detach();

        if let Some(ms) = opts.undo_after_ms {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(ms))
                    .await;
                let _ = this.update_in(cx, |view, window, cx| {
                    let last = view
                        .toasts
                        .iter()
                        .rev()
                        .filter(|t| t.undo_op.as_deref() != Some(SHOW_ABOUT))
                        .find_map(|t| t.undo_op.clone().map(|op| (t.id, op)));
                    if let Some((id, op)) = last {
                        view.handle_toast_undo(id, &op, window, cx);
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
            if opts.start_paste_liked {
                this.gallery.add_kind = inline_core::PhotoKind::Liked;
            }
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
                        view.refresh_reminders_on(crate::notes_model::local_moment(), cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        this.start_lookout(cx);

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
        self.reload_themes(cx);
        if self.active_page == ActivePage::Saved {
            self.read_clips(cx);
        }
        // What a plugin left off while the window was away starts again.
        cx.notify();
        self.say_new_version(cx);
        self.activate_on(crate::notes_model::local_moment(), cx);
    }

    /// Reads the themes folder again and draws in the chosen themes, if anything changed.
    pub(super) fn reload_themes(&mut self, cx: &mut Context<Self>) {
        let before: Vec<_> = [ThemeMode::Night, ThemeMode::Day]
            .map(|m| m.palette().colours())
            .into();
        self.settings_themes = crate::settings::apply_themes(
            &self.settings,
            &crate::settings::themes_dir(&self.settings_path),
        );
        let after: Vec<_> = [ThemeMode::Night, ThemeMode::Day]
            .map(|m| m.palette().colours())
            .into();
        if before != after {
            self.redraw_in_theme(cx);
        }
    }

    /// Everything that keeps its own copy of the colours takes them again.
    fn redraw_in_theme(&mut self, cx: &mut Context<Self>) {
        colour_window_frame(self.hwnd, self.theme_mode);
        sync_component_theme(self.theme_mode.palette(), self.settings.ui_scale, cx);
        crate::note_editor::apply(self.theme_mode.palette(), cx);
        if let Some(ref cb) = self.on_appearance_changed {
            cb(self.theme_mode, self.settings.ui_scale, cx);
        }
        cx.notify();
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
        let new_day = date.get(..10) != self.reminder_date.get(..10);
        let next = self
            .reminder_next
            .get_or_insert_with(|| self.vault.next_reminder(&self.reminder_date));
        if new_day || next.as_ref().is_some_and(|n| *n <= date) {
            crate::needs::refresh_reminder_needs(&self.vault, &date, &mut self.home.needs);
            self.reminder_date = date;
            self.reminder_next = None;
            self.tell_news(cx);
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
        self.navigate_to("ui", cx);
        let cold_nav = t.elapsed().as_secs_f64() * 1000.0;
        let mut warm_nav = Vec::new();
        for i in 0..10 {
            let target = if i % 2 == 0 { "main" } else { "ui" };
            let t = std::time::Instant::now();
            self.navigate_to(target, cx);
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
            let _profiles = PageModel::switcher_only(&self.vault);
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
    /// A note file copied in Explorer or by a sync tool shares its original's id: it gets
    /// its own, so both open. Writing it brings one more vault change.
    fn give_copies_their_own_ids(&mut self, cx: &mut Context<Self>) {
        match self.vault.give_copies_their_own_ids() {
            Ok(0) => {}
            Ok(n) => {
                let what = if n == 1 {
                    "A copied note got its own id, so it opens on its own.".to_string()
                } else {
                    format!("{n} copied notes got their own ids, so each opens on its own.")
                };
                self.push_toast(what, None, None, cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
        // Until this is done an agent gets such a rule twice, and it can't be removed.
        match self.vault.sort_out_copied_items() {
            Ok(0) => {}
            Ok(n) => {
                let what = if n == 1 {
                    "A rule or reference was there twice, as a sync tool can do. An exact copy goes, a different one stays beside it."
                        .to_string()
                } else {
                    format!(
                        "{n} rules or references were there twice, as a sync tool can do. Exact copies go, different ones stay beside them."
                    )
                };
                self.push_toast(what, None, None, cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    /// Says once which note files couldn't be read, so a note damaged by a sync or an
    /// editor doesn't look deleted.
    fn tell_unreadable_notes(&mut self, cx: &mut Context<Self>) {
        let files = self.vault.unreadable_notes();
        let new: Vec<&String> = files
            .iter()
            .filter(|f| !self.told_unreadable.contains(f))
            .collect();
        if !new.is_empty() {
            let what = match new.as_slice() {
                [one] => format!(
                    "Inline couldn't read {one}, so it isn't in Notes. Open it in a text editor to fix it."
                ),
                many => format!(
                    "Inline couldn't read {} note files, so they aren't in Notes: {}. Open them in a text editor to fix them.",
                    many.len(),
                    many.iter()
                        .map(|f| f.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            };
            self.push_toast(what, None, None, cx);
        }
        self.told_unreadable = files;
    }

    pub fn reload_from_vault(&mut self, cx: &mut Context<Self>) {
        self.give_copies_their_own_ids(cx);
        self.tell_unreadable_notes(cx);
        let g = cx
            .try_global::<crate::first_party::clipboard_view::VaultGeneration>()
            .copied()
            .unwrap_or_default();
        cx.set_global(crate::first_party::clipboard_view::VaultGeneration(g.0 + 1));
        crate::marks::forget();
        self.place_boards_stale();
        self.refresh_tools(cx);
        self.read_spells();
        self.reload_with_stamp(VaultStamp::capture(&self.vault), cx);
        self.read_history(cx);
        // Reviews and boards live outside activity/: who waits for what is read again too.
        self.recompute_agents();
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
        self.shell.notes_changed();
        self.local_search = None;
        self.local_search_pending = false;
        self.local_search_revision += 1;
        if self.search_open {
            self.load_local_search(cx);
        }
        let reminder_date = crate::notes_model::local_moment();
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
            if self.active_page == ActivePage::Gallery
                && let Some(ref sid) = self.gallery.selected_id
                && !self.page.photos.iter().any(|p| &p.id == sid)
            {
                self.gallery.selected_id = None;
            }
            self.reminder_date = reminder_date;
            self.reminder_next = None;
            self.vault_stamp = vault_stamp;
            if let ActivePage::Project(name) | ActivePage::ProjectAgent(name) = &self.active_page {
                self.project = ProjectModel::load(&self.vault, name).ok();
            }
            self.reload_notes(cx);
            self.refresh_saved_media(cx);
            self.reload_boards(cx);
            self.tell_news(cx);
            cx.notify();
            return;
        }
        let name = self.page.profile_name.clone();
        let vault = self.vault.clone();
        let _batch = vault.read_batch();
        let (home, loaded_profiles, projects) =
            HomeModel::load_with_data(&self.vault, self.sample_plugins, &self.accepted_plugin_ids);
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
        self.tell_news(cx);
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
            if let Some(ref sid) = self.gallery.selected_id
                && !self.page.photos.iter().any(|p| &p.id == sid)
            {
                self.gallery.selected_id = None;
            }
            self.ensure_gallery_thumbs(cx);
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
        self.reload_boards(cx);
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
        self.messages_waiting()
            + inbox_row_count(&self.needs_shown(), &self.inbox_rules)
            + self.tools.waiting().len()
            + usize::from(self.tools.knock_waiting.is_some())
    }

    fn render_inbox(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        use crate::components::inbox::{InboxLine, InboxRow, inbox_panel};
        let pal = self.theme_mode.palette();
        // What agents wrote to you comes first, newest first; Messages is at the foot.
        let mut said = self.message_inbox_rows(window, cx);
        let foot = said
            .last()
            .filter(|r| r.label == "Knock")
            .is_some()
            .then(|| said.pop())
            .flatten();
        let mut rows: Vec<InboxLine> = said.into_iter().map(InboxLine::Row).collect();
        for item in &self.needs_shown() {
            if let NeedTarget::Rules(profile) = &item.target
                && let Some(group) = self.inbox_rules.get(profile)
            {
                let together = group.len() > 1;
                if together && let Some(first) = group.first() {
                    let ids: Vec<String> = group.iter().map(|r| r.id.clone()).collect();
                    rows.push(InboxLine::Group {
                        title: first.profile_title.clone(),
                        what: what_waits(group),
                        button: (
                            format!("Accept all {}", group.len()),
                            Box::new(cx.listener(move |this, _, _, cx| {
                                let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
                                let kept = this.vault.keep_these(&ids);
                                this.finish_inbox_write(kept, cx);
                            })),
                        ),
                    });
                }
                let most = if self.inbox_all.contains(profile) || group.len() <= INBOX_FEW + 1 {
                    group.len()
                } else {
                    INBOX_FEW
                };
                for rule in &group[..most] {
                    let keep = rule.id.clone();
                    let second = rule.id.clone();
                    let kind = match rule.kind {
                        inline_core::Kind::Rule => "",
                        inline_core::Kind::Reference => "Reference · ",
                        inline_core::Kind::Memory => "Memory · ",
                    };
                    rows.push(InboxLine::Row(InboxRow {
                        stance: rule.stance,
                        label: if together {
                            format!("{kind}{}", rule.by)
                        } else {
                            format!("{kind}{} · {}", rule.by, rule.profile_title)
                        },
                        text: rule.text.clone(),
                        said: rule.said.clone(),
                        extra: None,
                        buttons: vec![
                            (
                                "Accept".into(),
                                Box::new(
                                    cx.listener(move |this, _, _, cx| this.handle_keep(&keep, cx)),
                                ),
                            ),
                            (
                                "Decline".into(),
                                Box::new(cx.listener(move |this, _, _, cx| {
                                    this.handle_discard(&second, cx)
                                })),
                            ),
                        ],
                    }));
                }
                if most < group.len() {
                    let profile = profile.clone();
                    rows.push(InboxLine::More(
                        format!("Show {} more", group.len() - most),
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.inbox_all.insert(profile.clone());
                            cx.notify();
                        })),
                    ));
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
                        let id = format!("id:{tomorrow}");
                        let date = crate::notes_model::local_date_in(1);
                        // At the same time, when it had one.
                        let at = this.vault.find_note(&id).ok().and_then(|n| n.remind_at());
                        let when = at.map_or(date.clone(), |t| format!("{date} {t}"));
                        let result = this.vault.set_note_remind(&id, Some(&when));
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
            rows.push(InboxLine::Row(InboxRow {
                said: None,
                stance: None,
                label: item.heading.clone(),
                text: if account {
                    item.strip_sentence.clone()
                } else {
                    item.sentence.clone()
                },
                buttons,
                extra,
            }));
        }
        let rest = self.knock_inbox_row(cx).into_iter();
        let rest = rest.chain(self.plugin_inbox_rows(cx)).chain(foot);
        rows.extend(rest.map(InboxLine::Row));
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

    /// Copies a thing's short id, for you to give an agent. A picture only you see is shared
    /// then, or the agent couldn't open what you're pointing it at.
    pub(super) fn copy_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let code = inline_core::short_code(id);
        cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
        let private = self
            .vault
            .find_note(id)
            .is_ok_and(|n| n.saved_kind().is_some() && !n.is_shared());
        if !private {
            self.push_toast(
                format!("Copied {code}. Paste it to any agent."),
                None,
                None,
                cx,
            );
            return;
        }
        match self.vault.set_note_share(&format!("id:{id}"), true) {
            Ok(saved) => {
                self.reload_from_vault(cx);
                self.push_toast(
                    format!("Copied {code}. Agents can open this picture now."),
                    saved.op.as_ref().map(|_| "Keep private".into()),
                    saved.op,
                    cx,
                );
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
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
                self.shell
                    .tabs
                    .forget(&crate::tabs::Address::Request(m.id.clone()));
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
                kind: Some(if self.saved.index == 1 {
                    CaptureKind::SavedPicture
                } else {
                    CaptureKind::Website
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

    /// The themes to pick for Night or Day: the built-in one first, then every theme for it.
    fn theme_choices(&self, mode: ThemeMode) -> Vec<ThemeChoice> {
        let night = mode == ThemeMode::Night;
        let picked = if night {
            self.settings.theme_night.as_deref()
        } else {
            self.settings.theme_day.as_deref()
        };
        let warn = |p: theme::Palette| {
            let colours = p
                .colours()
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect();
            inline_core::theme_warnings(&colours).into_iter().next()
        };
        let mut out = Vec::new();
        let mut any = false;
        for t in self
            .settings_themes
            .iter()
            .filter_map(|e| e.theme.as_ref().ok())
            .filter(|t| t.night == night)
        {
            let palette = mode
                .built_in()
                .with_colours(t.colours.iter().map(|(k, v)| (k.as_str(), *v)));
            let chosen = picked.is_some_and(|n| n.eq_ignore_ascii_case(&t.name)) && !any;
            any |= chosen;
            out.push(ThemeChoice {
                name: Some(t.name.clone()),
                palette,
                chosen,
                warning: chosen.then(|| warn(palette)).flatten(),
            });
        }
        out.insert(
            0,
            ThemeChoice {
                name: None,
                palette: mode.built_in(),
                chosen: !any,
                warning: None,
            },
        );
        out
    }

    /// What Settings shows, for its floating panel: the group picked, or what the search finds.
    fn render_settings_page(
        &mut self,
        pal: theme::Palette,
        cx: &mut Context<Self>,
    ) -> SettingsPage {
        let query = self.settings_search.read(cx).value().to_string();
        let shown: Vec<&'static crate::settings::SettingInfo> = if query.trim().is_empty() {
            crate::settings::SETTINGS
                .iter()
                .filter(|s| s.group == self.settings_group)
                .collect()
        } else {
            crate::settings::find_settings(&query)
        };
        let broken_themes = self
            .settings_themes
            .iter()
            .filter_map(|e| {
                e.theme.as_ref().err().map(|err| BrokenTheme {
                    file: e
                        .path
                        .file_name()
                        .map(|f| f.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    error: err.clone(),
                    path: e.path.clone(),
                })
            })
            .collect();
        let data = SettingsViewData {
            hotkeys: HotkeySlot::ALL.map(|s| self.settings.hotkey_for(s)),
            recording: self.recording,
            hotkey_notes: self.hotkey_notes.clone(),
            start_at_login: self.settings.start_at_login,
            reopen_tabs: self.settings.reopen_tabs,
            attach_copied: self.settings.attach_copied,
            keep_copied: self.settings.keep_copied,
            earlier_versions: self.earlier_versions,
            snip_note: self.settings.snip_note,
            notices: self.settings.notices,
            note_size: self.settings.note_size,
            note_marks: self.settings.note_marks,
            appearance: self.settings.appearance,
            ui_scale: self.settings.ui_scale,
            sidebar_names: self.settings.sidebar_names,
            library_keys: self.settings.library_keys,
            dark_icon: self.settings.dark_icon,
            library: shell::LIBRARY
                .iter()
                .map(|a| {
                    let key = a.to_string();
                    let shown = !self.settings.hidden(&key);
                    (key, a.kind().label().into(), shown)
                })
                .collect(),
            motion: self.settings.motion,
            keep_days: self.settings.keep_days,
            earlier_after_hours: self.settings.earlier_after_hours,
            night_themes: self.theme_choices(ThemeMode::Night),
            day_themes: self.theme_choices(ThemeMode::Day),
            broken_themes,
            vault_path: self.vault.root().to_path_buf(),
            settings_path: self.settings_path.clone(),
            themes_dir: crate::settings::themes_dir(&self.settings_path),
            claude_connected: self.claude_connected,
            claude_older: self.claude_older,
            others_connected: self.others_connected.clone(),
            claude_connecting: self.claude_connecting,
            claude_preview: self.claude_preview.clone(),
            claude_error: self.claude_error.clone(),
            plugins: self.plugin_settings(),
            version: tour::VERSION.to_string(),
            installed: self.installed_on.clone(),
            program_dir: std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(PathBuf::from)),
            update_from: self.settings.updates_from(),
            update_folder: self.settings.update_folder.as_ref().map(PathBuf::from),
            portable: inline_core::portable_root().is_some(),
            update: self
                .updates
                .line
                .clone()
                .unwrap_or(settings_page::UpdateLine::Unknown),
            copies_dir: inline_core::copies::default_copies_dir(self.vault.root()),
            newest_copy: shown
                .iter()
                .any(|s| s.id == "copies")
                .then(|| self.newest_copy())
                .flatten(),
            weekly_copy: self.settings.weekly_copy,
            weekly_folder: self.settings.weekly_folder.as_ref().map(PathBuf::from),
            weekly_said: self.weekly_said(),
        };
        let on_change: settings_page::ChangeHandler =
            Rc::new(cx.listener(|this, c: &settings_page::Change, window, cx| {
                this.settings_change(c.clone(), window, cx)
            }));
        SettingsPage::new(pal, data, shown)
            .on_change(on_change)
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
            .on_hotkey_off(
                cx.listener(|this, slot: &HotkeySlot, _, cx| this.turn_off_hotkey(*slot, cx)),
            )
            .on_login(cx.listener(|this, on: &bool, _, cx| {
                this.set_start_at_login(*on, cx);
            }))
            .on_appearance(cx.listener(|this, app: &Appearance, window, cx| {
                this.set_appearance(*app, window, cx);
            }))
            .on_scale(cx.listener(|this, sc: &f32, window, cx| {
                this.set_scale(*sc, window, cx);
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
                if std::mem::replace(&mut this.claude_connecting, true) {
                    return;
                }
                this.claude_error = None;
                cx.notify();
                // `claude mcp add` can take a while, so the window doesn't wait for it.
                cx.spawn(async move |this, cx| {
                    let done = cx
                        .background_executor()
                        .spawn(async move {
                            setup::claude_code(&paths, &exe, true).and_then(|p| p.apply())
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.claude_connecting = false;
                        match done {
                            Ok(_) => {
                                this.claude_connected = true;
                                this.claude_preview = None;
                                this.push_toast(
                                    "Claude Code is connected. The old files are in backups."
                                        .into(),
                                    None,
                                    None,
                                    cx,
                                );
                            }
                            Err(e) => this.claude_error = Some(e.to_string()),
                        }
                        cx.notify();
                    });
                })
                .detach();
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
                let block = setup::agents_block(&setup::inl_command(&inl_exe_for_snippets()));
                cx.write_to_clipboard(ClipboardItem::new_string(block));
                this.push_toast("Copied the AGENTS.md block.".into(), None, None, cx);
            }))
    }

    pub fn open_settings(&mut self, cx: &mut Context<Self>) {
        if self.block_for_project_editor(cx) {
            return;
        }
        self.close_floats();
        self.settings_open = true;
        self.look_who_is_connected();
        self.reload_themes(cx);
        cx.notify();
    }

    fn look_who_is_connected(&mut self) {
        self.claude_connected = check_claude_connected();
        self.claude_older = !self.claude_connected && claude_hook_there();
        let home = inline_core::home();
        self.others_connected = [setup::Tool::Codex, setup::Tool::Cursor]
            .into_iter()
            .filter(|t| t.connected(&home))
            .collect();
    }

    /// Takes Inline out of an AI tool. `claude mcp remove` can take a while, so the window
    /// doesn't wait for it.
    fn disconnect_tool(&mut self, tool: setup::Tool, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move { tool.remove(&inline_core::home()).and_then(|p| p.apply()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.look_who_is_connected();
                this.push_toast(
                    match done {
                        Ok(_) => format!(
                            "{} is disconnected. The old files are in backups.",
                            tool.name()
                        ),
                        Err(e) => format!("{} is still connected: {e}", tool.name()),
                    },
                    None,
                    None,
                    cx,
                );
            });
        })
        .detach();
    }

    /// One change made in Settings, saved at once.
    fn settings_change(
        &mut self,
        change: settings_page::Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use settings_page::Change;
        match change {
            Change::Group(g) => {
                // A recorder that's listening goes out of sight, so it stops listening.
                self.cancel_recording(cx);
                self.settings_group = g;
                self.settings_search
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.settings_scroll.set_offset(gpui::Point::default());
                cx.notify();
                // Only where you are in Settings: nothing to save.
                return;
            }
            Change::ReopenTabs(on) => self.settings.reopen_tabs = on,
            Change::AttachCopied(on) => {
                self.settings.attach_copied = on;
                cx.set_global(capture_settings(&self.settings, &self.settings_path));
            }
            Change::Disconnect(tool) => {
                self.disconnect_tool(tool, cx);
                return;
            }
            Change::KeepCopied(on) => self.keep_copied(on),
            Change::EarlierVersions(on) => {
                self.earlier_versions = on;
                cx.notify();
                return;
            }
            Change::SnipNote(on) => {
                self.settings.snip_note = on;
                cx.set_global(capture_settings(&self.settings, &self.settings_path));
            }
            Change::Notices(on) => self.settings.notices = on,
            Change::NoteMarks(on) => self.set_note_marks(on, cx),
            Change::NoteSize(px) => {
                self.settings.note_size = px.clamp(theme::READ_MIN_PX, theme::READ_MAX_PX);
            }
            Change::KeepDays(days) => {
                self.settings.keep_days = days;
                // Older answered conversations go now, as they would at the next start.
                let vault = self.vault.clone();
                cx.background_executor()
                    .spawn(async move {
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis() as u64)
                            .unwrap_or(0);
                        let _ = vault.clear_messages_after(now, u64::from(days));
                    })
                    .detach();
            }
            Change::EarlierAfter(hours) => {
                self.settings.earlier_after_hours = hours;
                self.recompute_agents();
            }
            Change::Motion(m) => {
                self.settings.motion = m;
                self.reduce_motion = m.reduce(platform::reduce_motion_enabled());
                cx.set_global(MotionPrefs {
                    reduce: self.reduce_motion,
                });
            }
            Change::SidebarNames(on) => {
                if self.settings.sidebar_names != on {
                    self.toggle_names(window, cx);
                }
            }
            Change::LibraryKeys(on) => self.settings.library_keys = on,
            Change::DarkIcon(on) => {
                self.settings.dark_icon = on;
                crate::app_icon::change(on, self.hotkey_handle.as_deref());
            }
            Change::Hidden(key, on) => {
                self.set_side_hidden(&key, on, cx);
            }
            Change::Theme { night, name } => {
                if night {
                    self.settings.theme_night = name;
                } else {
                    self.settings.theme_day = name;
                }
                self.reload_themes(cx);
                cx.set_global(capture_settings(&self.settings, &self.settings_path));
            }
            Change::OpenFile(path) => {
                if let Err(e) = platform::open_in_external_editor(&path) {
                    self.push_toast(e, None, None, cx);
                }
                return;
            }
            Change::OpenFolder(path) => {
                let _ = std::fs::create_dir_all(&path);
                if let Err(e) = platform::reveal_in_explorer(&path) {
                    self.push_toast(e, None, None, cx);
                }
                return;
            }
            Change::UpdateFrom(from) => {
                self.set_updates_from(from, window, cx);
                return;
            }
            Change::OpenReleases => {
                if let Err(e) = platform::open_url(inline_core::updates::NEWEST_PAGE) {
                    self.push_toast(e, None, None, cx);
                }
                return;
            }
            Change::PickUpdateFolder => {
                self.pick_update_folder(window, cx);
                return;
            }
            Change::CheckUpdates => {
                self.check_updates(false, cx);
                return;
            }
            Change::UpdateNow => {
                self.update_now(cx);
                return;
            }
            Change::ShowTour => {
                self.start_tour(window, cx);
                return;
            }
            Change::WeeklyCopy(on) => {
                self.settings.weekly_copy = on;
                self.copies.problem = None;
                if on && self.settings.weekly_folder.is_none() {
                    self.pick_copy_folder(window, cx);
                } else if on {
                    self.copy_when_due(cx);
                }
            }
            Change::PickCopyFolder => {
                self.pick_copy_folder(window, cx);
                return;
            }
            Change::MakeCopy => {
                self.make_copy_now(cx);
                return;
            }
            Change::CopyVersion => {
                if self.clipboard_allowed {
                    let words = format!("Inline {}", tour::VERSION);
                    cx.write_to_clipboard(ClipboardItem::new_string(words.clone()));
                    self.push_toast(format!("Copied \u{201c}{words}\u{201d}."), None, None, cx);
                }
                return;
            }
            Change::MakeTheme => match self.make_theme() {
                Ok(path) => {
                    self.reload_themes(cx);
                    if let Err(e) = platform::open_in_external_editor(&path) {
                        self.push_toast(e, None, None, cx);
                    }
                    self.push_toast(
                        "Your theme is in use. Change its colours, save, and come back.".into(),
                        None,
                        None,
                        cx,
                    );
                }
                Err(e) => self.push_toast(e, None, None, cx),
            },
        }
        self.persist_settings();
        cx.notify();
    }

    /// Copies the theme in use now into a new file in the themes folder and picks it.
    fn make_theme(&mut self) -> Result<std::path::PathBuf, String> {
        let night = self.theme_mode == ThemeMode::Night;
        let taken: Vec<String> = self.settings_themes.iter().map(|e| e.name()).collect();
        let (name, path) = inline_core::make_theme_file(
            &crate::settings::themes_dir(&self.settings_path),
            night,
            &self.theme_mode.palette().colours(),
            &taken,
        )
        .map_err(|e| e.to_string())?;
        if night {
            self.settings.theme_night = Some(name);
        } else {
            self.settings.theme_day = Some(name);
        }
        Ok(path)
    }

    /// Settings over the page: a card in the middle, the page dimmed behind it. A click
    /// outside it, Esc, its close button or the gear again puts it away.
    fn render_settings_float(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        use crate::components::motion;
        use crate::theme::TextStyled as _;
        use gpui::StatefulInteractiveElement as _;
        let dur = motion::duration(140, cx);
        let (t, _) = motion::use_tween(
            "settings-float",
            || motion::Tween::new(false),
            dur,
            window,
            cx,
        );
        let open = self.settings_open;
        let (shown, running) = t.update(cx, |t, _| {
            t.set(open, dur);
            (t.value(dur), t.is_running(dur))
        });
        if running {
            window.request_animation_frame();
        }
        if shown <= 0.001 {
            return None;
        }
        let pal = self.theme_mode.palette();
        let ww = theme::window_width(window);
        let wh = f32::from(window.viewport_size().height)
            / (f32::from(window.rem_size()) / theme::BASE_REM_PX);
        let w = (ww - 48.0).clamp(320.0, theme::SETTINGS_MAX_PX);
        let h = (wh - 96.0).clamp(280.0, 820.0);
        let searching = !self.settings_search.read(cx).value().trim().is_empty();
        let on_change: settings_page::ChangeHandler =
            Rc::new(cx.listener(|this, c: &settings_page::Change, window, cx| {
                this.settings_change(c.clone(), window, cx)
            }));
        let nav = settings_page::settings_nav(
            pal,
            (!searching).then_some(self.settings_group),
            on_change,
            window,
            cx,
        );
        let page = self.render_settings_page(pal, cx);
        let close =
            crate::components::icon_button("settings-close", assets::CLOSE, pal, window, cx)
                .tooltip(move |_, cx| {
                    crate::components::tooltip_view("Close", Some("Esc"), pal, cx)
                })
                .on_click(cx.listener(|this, _, _, cx| this.close_settings(cx)));
        let search = settings_page::search_field(
            pal,
            &self.settings_search,
            searching,
            Box::new(
                cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| this.cancel_recording(cx)),
            ),
            window,
        );
        let right = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_shrink_0()
                    .h(theme::r(52.0))
                    .pl(theme::s24())
                    .pr(theme::s12())
                    .flex()
                    .items_center()
                    .border_b(theme::hairline(window))
                    .border_color(pal.line)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_token(theme::BODY_STRONG)
                            .text_color(pal.text)
                            .child("Settings"),
                    )
                    .child(close),
            )
            .child(search)
            .child(
                div()
                    .id("settings-scroll")
                    .track_scroll(&self.settings_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pl(theme::s24())
                    .pr(theme::s24())
                    .pb(theme::s24())
                    .child(page),
            );
        let card = div()
            .id("settings-card")
            .occlude()
            .w(theme::r(w))
            .h(theme::r(h))
            .mt(theme::r(12.0 * (1.0 - shown)))
            .flex()
            .rounded(theme::r_card())
            .border(theme::hairline(window))
            .border_color(pal.edge)
            .bg(pal.shell)
            .shadow(pal.shadow_float(window))
            .overflow_hidden()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(nav)
            .child(right);
        Some(
            div()
                .id("settings-float")
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::black().opacity(
                    match self.theme_mode {
                        ThemeMode::Night => 0.45,
                        ThemeMode::Day => 0.22,
                    } * shown,
                ))
                .opacity(shown)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.close_settings(cx)),
                )
                .child(card)
                .into_any_element(),
        )
    }

    pub(super) fn close_settings(&mut self, cx: &mut Context<Self>) {
        if self.settings_open {
            self.settings_open = false;
            self.cancel_recording(cx);
            cx.notify();
        }
    }

    fn go_home(&mut self, cx: &mut Context<Self>) {
        let (home, loaded_profiles, projects) =
            HomeModel::load_with_data(&self.vault, self.sample_plugins, &self.accepted_plugin_ids);
        self.inbox_rules = inbox_rules(&loaded_profiles);
        self.profiles_cache = loaded_profiles;
        self.projects_cache = projects;
        self.home = home;
        self.recent = self.vault.recent_notes(RECENT);
        self.rebuild_saved_entries();
        self.active_page = ActivePage::Home;
        self.search_open = false;
        self.inbox_open = false;
        self.profile_add_open = false;
        self.review_mode = false;
        self.open_item_id = None;
        self.closing_item_id = None;
        self.cancel_edit_silent();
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
            self.home =
                HomeModel::load(&self.vault, self.sample_plugins, &self.accepted_plugin_ids);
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

    /// The plugin whose page is open.
    fn shown_plugin(&self) -> Option<&dyn inline_ui::plugin::Running> {
        let ActivePage::Plugin(id) = &self.active_page else {
            return None;
        };
        self.tier2
            .iter()
            .find(|r| r.info().id == id.as_str())
            .map(|r| r.as_ref())
    }

    pub(super) fn open_plugin(&mut self, plugin_id: &str, cx: &mut Context<Self>) {
        if self.active_page != ActivePage::Plugin(plugin_id.to_string()) {
            self.plugin_view = 0;
        }
        self.active_page = ActivePage::Plugin(plugin_id.to_string());
        self.search_open = false;
        self.scroll_handle.set_offset(gpui::Point::default());
        cx.notify();
    }

    fn review_profile_from_home(&mut self, profile_name: &str, cx: &mut Context<Self>) {
        self.navigate_to(profile_name, cx);
        self.review_mode = true;
        cx.notify();
    }

    fn apply_theme_everywhere(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        colour_window_frame(self.hwnd, self.theme_mode);
        theme::apply_ui_scale(window, self.settings.ui_scale);
        sync_component_theme(self.theme_mode.palette(), self.settings.ui_scale, cx);
        crate::note_editor::apply(self.theme_mode.palette(), cx);
        if let Some(ref cb) = self.on_appearance_changed {
            cb(self.theme_mode, self.settings.ui_scale, cx);
        }
        cx.notify();
    }

    fn persist_settings(&self) {
        if let Err(e) = self.settings.save(&self.settings_path) {
            self.save_problem.set(Some(e));
        }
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
        // Said again, it's said once, at the bottom.
        self.toasts
            .retain(|t| t.message != message || t.undo_op != undo_op);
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
            let mut wait = theme::TOAST_MS;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(wait))
                    .await;
                // Pointed at, it stays, and a moment longer once you're off it.
                let held = this.update(cx, |view, cx| {
                    let held = view.toast_pointed;
                    if !held {
                        view.close_toast(id, cx);
                    }
                    held
                });
                if !matches!(held, Ok(true)) {
                    return;
                }
                wait = theme::TOAST_MS / 4;
            }
        })
        .detach();
    }

    fn close_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        self.toasts.retain(|t| t.id != id);
        // One that's gone can't say you left it.
        if self.toasts.is_empty() {
            self.toast_pointed = false;
        }
        cx.notify();
    }

    fn navigate_to(&mut self, profile_name: &str, cx: &mut Context<Self>) {
        if profile_name == self.page.profile_name && self.active_page == ActivePage::Profile {
            cx.notify();
            return;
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

    fn toggle_agent_view(&mut self, cx: &mut Context<Self>) {
        if self.active_page == ActivePage::AgentView {
            self.active_page = if self.gallery.return_to_workflows
                && (self.page.has_workflows || self.workflows.has_draft())
            {
                ActivePage::Workflows
            } else if self.gallery.return_to_gallery {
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
        self.search_open = false;
        self.inbox_open = false;
        self.profile_add_open = false;
        self.copied = false;
        // Every view of a place opens at its top, so the cover is where it was on the last.
        self.scroll_handle.set_offset(gpui::Point::default());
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

    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = false;
        self.focus_handle.focus(window);
        cx.notify();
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
        let mut value = input.read(cx).value().to_string();
        let titled = matches!(target, EditTarget::NoteTitle { .. });
        // A new note left unnamed keeps the name it started with.
        if let EditTarget::NoteTitle { expected, .. } = &target
            && expected == notes::NEW_NOTE
            && value.trim().is_empty()
        {
            value.clone_from(expected);
        }
        // Naming a new note is part of writing it, not a change to tell you about.
        let fresh = matches!(&target, EditTarget::NoteTitle { expected, .. } if expected == notes::NEW_NOTE);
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
                // A new note is named first, then written.
                if titled
                    && self
                        .notes
                        .page
                        .as_ref()
                        .is_some_and(crate::notes_model::NotePage::is_blank)
                {
                    self.begin_edit_note_part(0, window, cx);
                }
                if !fresh {
                    self.push_toast(
                        saved.message.trim_end_matches('.').to_string(),
                        saved.op.as_ref().map(|_| "Undo".to_string()),
                        saved.op,
                        cx,
                    );
                }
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

    /// Has Windows say what agents saved since the last look, once they've been quiet a moment.
    fn tell_news(&mut self, cx: &mut Context<Self>) {
        let now = crate::notices::waiting(&self.vault, &self.profiles_cache, &self.needs_shown());
        let (gone, new) = self.news.look(now);
        if let Some(t) = cx.try_global::<crate::notices::Teller>() {
            t.take_back(gone);
        }
        if !new {
            return;
        }
        let there = self.news.pending();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::notices::QUIET).await;
            let _ = this.update(cx, |this, cx| {
                // More came meanwhile: its own wait says them all.
                if this.news.pending() != there {
                    return;
                }
                let notices = this.news.say();
                let on = this.settings.notices;
                if let Some(t) = cx.try_global::<crate::notices::Teller>() {
                    // You asked for a reminder: it's said even when agents aren't.
                    let said = notices.into_iter().filter(|n| on || n.is_reminder());
                    said.for_each(|n| t.show(n));
                }
            });
        })
        .detach();
    }

    /// Accept or Decline on a Windows notification, or a press on it.
    pub fn notice_answered(
        &mut self,
        answer: crate::notices::Answer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let crate::notices::Answer::Open(id) = &answer {
            self.open_note(id, window, cx);
            return;
        }
        if let crate::notices::Answer::Go(address) = &answer {
            crate::first_party::open_place(address.clone(), cx);
            return;
        }
        if answer == crate::notices::Answer::Look {
            self.inbox_open = true;
            cx.notify();
            return;
        }
        let wrong = crate::notices::answer(&self.vault, &answer);
        self.reload_from_vault(cx);
        for why in wrong {
            self.push_toast(why, None, None, cx);
        }
    }

    fn handle_discard(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.vault.decline(id) {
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

    fn handle_toast_undo(
        &mut self,
        toast_id: u64,
        op: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let toast = self.toasts.iter().find(|t| t.id == toast_id).cloned();
        self.close_toast(toast_id, cx);
        if self.quit_anyway_picked(op) || self.open_picked(op, window, cx) {
            return;
        }
        let again = said_again(&toast);
        self.take_back(op, again, window, cx);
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

    /// Starts recording a hotkey: every hotkey pauses, so pressing the current one doesn't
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
            for s in HotkeySlot::ALL {
                let _ = h.set(s, None);
            }
        }
        if !platform::start_key_capture(hwnd, self.event_tx.clone()) {
            platform::stop_key_capture(hwnd);
            self.resume_hotkeys();
            self.hotkey_notes[slot.index()] = Some(HotkeyNote::error(
                "Inline couldn't listen for keys. Try again.".to_string(),
            ));
            cx.notify();
            return;
        }
        self.recording = Some(slot);
        self.hotkey_notes[slot.index()] = None;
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

    /// Registers every hotkey from settings again.
    fn resume_hotkeys(&mut self) {
        let Some(h) = self.hotkey_handle.clone() else {
            return;
        };
        for slot in HotkeySlot::ALL {
            if let Err(e) = h.set(slot, self.settings.hotkey_for(slot)) {
                self.hotkey_notes[slot.index()] =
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
        let kept = match self.settings.hotkey_for(slot) {
            Some(old) => format!("Kept {old}."),
            None => "That hotkey stays off.".to_string(),
        };
        let note = match self.try_hotkey(slot, vk, mods) {
            Ok(warning) => warning.map(HotkeyNote::warning),
            Err(e) => Some(HotkeyNote::error(format!("{e} {kept}"))),
        };
        self.resume_hotkeys();
        self.hotkey_notes[slot.index()] = note;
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
        let taken = HotkeySlot::ALL.into_iter().find(|other| {
            *other != slot
                && self
                    .settings
                    .hotkey_for(*other)
                    .is_some_and(|o| o.eq_ignore_ascii_case(&spec))
        });
        if let Some(other) = taken {
            return Err(format!("{spec} already {}.", other.does()));
        }
        if let Some(ref h) = self.hotkey_handle {
            h.set(slot, Some(spec.clone()))?;
        }
        self.settings.set_hotkey(slot, Some(spec.clone()));
        self.persist_settings();
        Ok(hk.is_typing_key().then(|| {
            format!(
                "You type with {spec}, so while Inline runs it won't type anywhere. Ctrl+Alt+{} would leave it free.",
                hk.key.name
            )
        }))
    }

    fn turn_off_hotkey(&mut self, slot: HotkeySlot, cx: &mut Context<Self>) {
        self.cancel_recording(cx);
        if let Some(ref h) = self.hotkey_handle {
            let _ = h.set(slot, None);
        }
        self.settings.set_hotkey(slot, None);
        self.hotkey_notes[slot.index()] = None;
        self.persist_settings();
        cx.notify();
    }

    fn set_start_at_login(&mut self, next: bool, cx: &mut Context<Self>) {
        if next == self.settings.start_at_login {
            return;
        }
        // A portable copy may be on a drive that isn't there next time Windows starts.
        if next && inline_core::portable_root().is_some() {
            self.push_toast(
                "A portable copy can't start at login: its drive may not be there.".into(),
                None,
                None,
                cx,
            );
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
        let pressed = window_keys::pressed(&ev.keystroke);
        // An open preview has the keys: Esc closes it, and nothing else reaches the page.
        if self.messages.preview.is_some() {
            if key == "escape" {
                self.close_preview(window, cx);
            }
            return;
        }
        if self.profile_add_open && key == "escape" {
            self.profile_add_open = false;
            cx.notify();
            return;
        }
        if self.renaming.is_some() {
            if key == "escape" {
                self.finish_rename(false, window, cx);
            }
            return;
        }
        if key == "escape" && self.close_lead(window, cx) {
            return;
        }
        if key == "escape" && (self.stop_finding_hidden(cx) || self.stop_spell_edit(window, cx)) {
            return;
        }
        if self.plugin_over {
            if key == "escape"
                && let Some(r) = self.shown_plugin()
            {
                r.close_over(cx);
            }
            return;
        }
        if self.shell_key(ev, window, cx)
            || self.find_key(ev, window, cx)
            || self.pen_keys(ev, window, cx)
            || self.board_key(ev, window, cx)
        {
            return;
        }
        if let (ActivePage::Recording(_), Some(player), false) = (
            &self.active_page,
            self.player.clone(),
            self.search_open || self.inbox_open,
        ) && mods.control
            && player.update(cx, |p, cx| p.key(&ev.keystroke, cx))
        {
            cx.stop_propagation();
            return;
        }
        if mods.control
            && !mods.alt
            && !self.search_open
            && !self.settings_open
            && !window.has_focused_input(cx)
        {
            let plugin = match pressed {
                Some(WindowKey::Undo) => Some("ctrl-z"),
                Some(WindowKey::Redo) => Some("ctrl-shift-z"),
                _ => None,
            };
            if (plugin.is_some_and(|k| {
                !self.inbox_open && self.shown_plugin().is_some_and(|r| r.key(k, cx))
            })) || self.undo_key(pressed, window, cx)
            {
                cx.stop_propagation();
                return;
            }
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
        if !mods.control
            && !mods.alt
            && !self.search_open
            && !self.inbox_open
            && self.shown_plugin().is_some_and(|r| r.key(key, cx))
        {
            cx.stop_propagation();
            return;
        }
        if mods.control
            && !mods.alt
            && !mods.shift
            && key == "c"
            && !self.search_open
            && !self.inbox_open
            && self.shown_plugin().is_some_and(|r| r.key("ctrl-c", cx))
        {
            cx.stop_propagation();
            return;
        }
        if let (ActivePage::Recording(_), Some(player), false, false) = (
            &self.active_page,
            self.player.clone(),
            self.search_open,
            self.inbox_open,
        ) {
            if player.update(cx, |p, cx| p.key(&ev.keystroke, cx)) {
                cx.stop_propagation();
                return;
            }
            if key == "escape" {
                self.go_back(window, cx);
                return;
            }
        }
        if !mods.alt
            && !mods.shift
            && !self.search_open
            && !self.inbox_open
            && !window.has_focused_input(cx)
            && self.picks_key(key, mods.control, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        if key == "escape" && self.active_page == ActivePage::Saved {
            if !self.dismiss_saved(cx) {
                self.go_back(window, cx);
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
                self.go_back(window, cx);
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
                    self.move_found(true, cx);
                    return;
                }
                "up" => {
                    self.move_found(false, cx);
                    return;
                }
                "enter" => {
                    self.pick_found(self.search_selected, mods.control, window, cx);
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

        if pressed.is_some() {
            match pressed {
                Some(WindowKey::DayNight) => {
                    let next = match self.theme_mode {
                        ThemeMode::Day => Appearance::Night,
                        ThemeMode::Night => Appearance::Day,
                    };
                    self.set_appearance(next, window, cx);
                    return;
                }
                Some(WindowKey::CopyForAgents) => {
                    self.copy_main_and_current(cx);
                    return;
                }
                Some(WindowKey::OpenFile) => {
                    self.open_external_current(cx);
                    return;
                }
                Some(WindowKey::Capture) => {
                    self.open_capture_here(cx);
                    return;
                }
                Some(WindowKey::AgentView) => {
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
                Some(WindowKey::Settings) => {
                    self.open_settings(cx);
                    return;
                }
                Some(WindowKey::Bigger) => {
                    self.step_scale(1, window, cx);
                    return;
                }
                Some(WindowKey::Smaller) => {
                    self.step_scale(-1, window, cx);
                    return;
                }
                Some(WindowKey::NormalSize) => {
                    self.set_scale(1.0, window, cx);
                    return;
                }
                Some(WindowKey::Back) => {
                    self.keyboard_focus = true;
                    self.go_back(window, cx);
                    return;
                }
                Some(WindowKey::Forward) => {
                    self.keyboard_focus = true;
                    self.go_forward(window, cx);
                    return;
                }
                _ => {}
            }
        }

        if mods.control && !mods.alt && !mods.shift {
            match key {
                "v" | "V" => {
                    if self.paste_on_board(window, cx) {
                        return;
                    }
                    if self.clipboard_allowed && self.paste_on_spells(window, cx) {
                        return;
                    }
                    if self.clipboard_allowed && self.can_paste_saved() {
                        self.paste_saved(window, cx);
                        return;
                    }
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

        // Single-key shortcuts on the profile page.
        if !mods.control && !mods.alt && self.active_page == ActivePage::Profile {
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

        // Delete on an open note or board, while nothing is being typed, removes it. The toast
        // has Undo. Holding the key down never runs on from one thing to the next.
        if !mods.control
            && !mods.alt
            && !mods.shift
            && key == "delete"
            && !ev.is_held
            && !window.has_focused_input(cx)
        {
            match self.active_page.clone() {
                ActivePage::Note(id) => return self.delete_note(&id, window, cx),
                ActivePage::Board(slug) if self.delete_means_board(&slug, cx) => {
                    return self.board_pick(&slug, shell::MenuPick::Remove, window, cx);
                }
                _ => {}
            }
        }

        // Single-key Delete in Gallery removes the selected photo (with click/press-again confirm).
        if !mods.control
            && !mods.alt
            && self.active_page == ActivePage::Gallery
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
                if self.active_page == ActivePage::Profile && self.gallery.selected_id.is_some() {
                    self.close_photo_panel(cx);
                } else if self.active_page == ActivePage::Gallery {
                    if self.gallery.selected_id.is_some() {
                        self.close_photo_panel(cx);
                    } else {
                        self.go_back(window, cx);
                    }
                } else if matches!(
                    self.active_page,
                    ActivePage::Plugin(_)
                        | ActivePage::Tool
                        | ActivePage::Tools
                        | ActivePage::Projects
                        | ActivePage::Profiles
                        | ActivePage::AgentView
                        | ActivePage::Project(_)
                        | ActivePage::ProjectAgent(_)
                        | ActivePage::Request(_)
                        | ActivePage::Notes
                        | ActivePage::Note(_)
                ) {
                    self.go_back(window, cx);
                } else if self.review_mode {
                    self.toggle_review(cx);
                } else if self.open_item_id.is_some() {
                    self.close_open_item_animated(cx);
                } else if self.active_page == ActivePage::Profile {
                    self.go_back(window, cx);
                }
            }
            "right" | "down" => {
                self.keyboard_focus = true;
                if self.active_page == ActivePage::Gallery
                    && key == "right"
                    && !self.page.photos.is_empty()
                {
                    self.step_photo(1, cx);
                } else if self.active_page == ActivePage::Saved
                    && key == "right"
                    && !self.saved.has_draft()
                {
                    self.step_saved(1, cx);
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
                if self.active_page == ActivePage::Gallery
                    && key == "left"
                    && !self.page.photos.is_empty()
                {
                    self.step_photo(-1, cx);
                } else if self.active_page == ActivePage::Saved
                    && key == "left"
                    && !self.saved.has_draft()
                {
                    self.step_saved(-1, cx);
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
                if self.active_page == ActivePage::AgentView {
                    self.copy_agent_text(cx);
                } else if let ActivePage::ProjectAgent(_) = self.active_page {
                    self.copy_project_text(cx);
                } else if self.active_page == ActivePage::Profile
                    && let Some(idx) = self.focused_row
                    && let Some(row) = self.page.flat_rows().get(idx).copied()
                {
                    if let Some(target) = row.link_target.clone() {
                        self.navigate_to(&target, cx);
                    } else {
                        let id = row.id.clone();
                        self.toggle_item(&id, cx);
                    }
                }
            }
            _ => {}
        }
    }

    /// Whether a rule is open, and its details while they show. With `told`, the card already
    /// says your words and shows the picture.
    fn opened_rule(
        &self,
        row: &RowData,
        told: bool,
        cx: &mut Context<Self>,
    ) -> (bool, Option<gpui::AnyElement>) {
        let pal = self.theme_mode.palette();
        let is_open = self.open_item_id.as_deref() == Some(row.id.as_str())
            || (self.review_mode && row.needs_review());
        let is_closing = !is_open && self.closing_item_id.as_deref() == Some(row.id.as_str());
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
                .said(row.user_said.clone().filter(|_| !told))
                .why(row.why.clone())
                .screenshot(row.screenshot.clone().filter(|_| !told))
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
                    // Not wanted, wherever it is by now: undoing the change that saved it
                    // missed a rule that had been moved since.
                    this.handle_discard(&row_id_undo, cx);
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
        (is_open, opened)
    }

    /// A rule in its shape on the guide.
    fn render_row(
        &self,
        row: &RowData,
        flat_index: usize,
        shape: RuleShape,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let pal = self.theme_mode.palette();

        // A row being edited turns into its editor, same size. A step is too small for one.
        if !matches!(shape, RuleShape::Step(_))
            && let Some(editor) = self.row_editor(row, cx)
        {
            return editor;
        }
        let is_focused =
            self.keyboard_focus && !self.search_open && self.focused_row == Some(flat_index);
        let told = matches!(shape, RuleShape::Said { .. });
        let (is_open, opened) = self.opened_rule(row, told, cx);
        let link_target = row.link_target.clone();
        let row_id = row.id.clone();
        let on_click = cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
            this.keyboard_focus = false;
            this.focused_row = Some(flat_index);
            if let Some(target) = &link_target {
                this.navigate_to(target, cx);
            } else if !this.review_mode {
                this.toggle_item(&row_id, cx);
            }
        });
        let id = format!("rule-row-{}", row.id);
        if shape == RuleShape::Plain {
            return RuleRow::new(id, pal, row.lead.clone(), row.text.clone())
                .on_shell(true)
                .open(is_open)
                .focused(is_focused)
                .opened(opened)
                .on_click(on_click)
                .into_any_element();
        }
        GuideRule {
            id: id.into(),
            palette: pal,
            shape,
            text: row.text.clone().into(),
            said: row.user_said.clone().filter(|s| !s.trim().is_empty()),
            picture: row.screenshot.as_ref().map(|p| self.small_picture(p)),
            open: is_open,
            focused: is_focused,
            opened: opened.filter(|_| !matches!(shape, RuleShape::Step(_))),
            on_click: Box::new(on_click),
            on_picture: self.photo_of(row).map(|photo| {
                let f: crate::components::ClickHandler =
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.keyboard_focus = false;
                        // Over the guide when there's room; in a narrow window the picture
                        // opens among the references, where its details fit.
                        if theme::layout_width(window) < theme::PANEL_BREAKPOINT {
                            this.open_gallery(cx);
                        }
                        this.select_photo(&photo, cx);
                    }));
                f
            }),
        }
        .into_any_element()
    }

    /// The id of the picture a rule was made from, to open it large.
    fn photo_of(&self, row: &RowData) -> Option<String> {
        let shot = row.screenshot.as_ref()?;
        self.page
            .photos
            .iter()
            .find(|p| &p.image_path == shot)
            .map(|p| p.id.clone())
    }

    /// The small copy of a rule's picture, when it's made.
    fn small_picture(&self, path: &Path) -> PathBuf {
        self.page
            .photos
            .iter()
            .find(|p| p.image_path == path)
            .map_or_else(|| path.to_path_buf(), |p| p.thumb_path.clone())
    }

    fn row_editor(&self, row: &RowData, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        match (&self.edit_target, &self.edit_input) {
            (Some(EditTarget::Row { row_id, .. }), Some(input))
                if !self.edit_conflict && row_id == &row.id =>
            {
                Some(
                    self.inline_editor(row.id.clone(), input, cx)
                        .into_any_element(),
                )
            }
            _ => None,
        }
    }

    /// Add on a profile's and a project's cover: its menu hangs under it.
    fn add_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        crate::components::anchored(
            self.profile_add_anchor.clone(),
            Button::new("profile-add", "Add", self.theme_mode.palette())
                .kind(ButtonKind::Main)
                .keyboard()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.profile_add_open = !this.profile_add_open;
                    this.inbox_open = false;
                    this.search_open = false;
                    if this.profile_add_open {
                        this.focus_handle.focus(window);
                    }
                    cx.notify();
                })),
        )
    }

    fn render_profile(&self, window: &Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let pal = self.theme_mode.palette();
        let agent_view = self.active_page == ActivePage::AgentView;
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

        // References is always there: with none yet, it's where the first is added.
        let mut mode_pages = vec![ActivePage::Profile, ActivePage::Gallery];
        let mut mode_labels: Vec<gpui::SharedString> = vec!["Guide".into(), "References".into()];
        if show_workflows {
            mode_pages.push(ActivePage::Workflows);
            mode_labels.push("Workflows".into());
        }
        mode_pages.push(ActivePage::ProfileBoards);
        mode_labels.push("Boards".into());
        mode_pages.push(ActivePage::AgentView);
        mode_labels.push("What agents read".into());
        let selected = mode_pages
            .iter()
            .position(|p| p == &self.active_page)
            .unwrap_or(0);
        let modes = PlaceTabs::new("profile-modes", mode_labels, selected, pal).on_select(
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
                    ActivePage::ProfileBoards => this.open_profile_boards(cx),
                    ActivePage::AgentView if this.active_page != ActivePage::AgentView => {
                        this.toggle_agent_view(cx);
                    }
                    _ => {}
                }
            }),
        );
        let add = self.add_button(cx);

        let liked = self
            .page
            .photos
            .iter()
            .filter(|p| p.kind == inline_core::PhotoKind::Liked)
            .map(|p| (p.image_path.as_path(), p.thumb_path.as_path()));
        let liked = crate::thumbs::different(liked, 3);
        let cover = Cover::new(pal, self.page.title.clone(), self.page.when.clone())
            .prefix(self.page.parent_prefix.clone())
            .kind(assets::PROFILES, "Profile")
            .editor(when_editor)
            .on_edit(on_edit_when)
            .pictures(liked)
            .tabs(modes)
            .action(add);
        // References as a grid or as a board, remembered for each profile. After Add, so
        // nothing before it moves. The other views keep its room, drawn as nothing, so the
        // cover wraps at the same width and keeps one height on every view.
        let as_board = Segmented::new(
            "references-as",
            vec!["Grid".into(), "Board".into()],
            usize::from(self.place_shown().is_some()),
            pal,
        );
        let cover = if self.active_page == ActivePage::Gallery && has_photos {
            cover.action(as_board.on_select(cx.listener(|this, i: &usize, _, cx| {
                this.keyboard_focus = false;
                this.set_references_board(*i == 1, cx);
            })))
        } else if has_photos {
            cover.action_room(as_board)
        } else {
            cover
        };
        if self.place_shown().is_some() {
            return self.render_place_page(cover.into_any_element());
        }
        let body = self.profile_body(window, cx);
        // The guide's words read in one narrow column; the other views keep the wide one.
        if self.active_page == ActivePage::Profile {
            let about = self.profile_about(window, cx);
            let mut parts = vec![cover.into_any_element()];
            let inside = self.profiles_inside(window, cx);
            if !inside.is_empty() {
                parts.push(guide_column(inside));
            }
            parts.push(reading_column(body));
            if !about.is_empty() {
                parts.push(guide_column(about));
            }
            return page_stack(parts);
        }
        page_stack(vec![cover.into_any_element(), guide_column(body)])
    }

    /// Adds what its Add menu lists: a rule, a workflow, a prompt, a photo or a board.
    fn add_to_profile(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        use inline_core::ProfileTextKind;
        match index {
            0 => {
                if let Some(ref capture) = self.on_open_capture {
                    capture(
                        CaptureStart {
                            profile: Some(self.page.profile_name.clone()),
                            rule: true,
                            ..Default::default()
                        },
                        cx,
                    );
                }
            }
            1 | 2 => {
                let kind = if index == 1 {
                    ProfileTextKind::Workflow
                } else {
                    ProfileTextKind::Prompt
                };
                self.open_workflows(cx);
                self.edit_workflow(kind, None, window, cx);
            }
            3 => self.browse_profile_photo(window, cx),
            4 => {
                let about = format!("profile:{}", self.page.profile_name);
                self.new_board_for(Some(about), window, cx)
            }
            _ => {}
        }
        cx.notify();
    }

    /// A guide with nothing in it yet: what it's for, and ways to start it.
    fn empty_guide(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let pal = self.theme_mode.palette();
        let starts = [
            ("guide-add-rule", "Add a rule", 0),
            ("guide-add-photo", "Add a reference", 3),
            ("guide-add-board", "New board", 4),
        ]
        .map(|(id, says, index)| {
            Button::new(id, says, pal).on_click(cx.listener(move |this, _, window, cx| {
                this.keyboard_focus = false;
                this.add_to_profile(index, window, cx);
            }))
        });
        div()
            .flex()
            .flex_col()
            .gap(theme::s16())
            .child(empty_state(
                format!(
                    "Nothing in {} yet. Start it here, or tell an agent \u{201c}add this as a rule\u{201d}.",
                    self.page.title
                ),
                pal,
            ))
            .child(div().flex().gap(theme::s8()).children(starts))
            .into_any_element()
    }

    /// What's under a profile's cover.
    fn profile_body(&self, window: &Window, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let pal = self.theme_mode.palette();
        let agent_view = self.active_page == ActivePage::AgentView;
        let gallery_view = self.active_page == ActivePage::Gallery;
        let workflows_view = self.active_page == ActivePage::Workflows;
        let mut out = Vec::new();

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

        if self.active_page == ActivePage::ProfileBoards {
            return self.render_profile_boards(window, cx);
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
                .focused(self.keyboard_focus && !self.search_open)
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
                out.extend(self.render_gallery_walls(window, cx));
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
            out.push(self.empty_guide(cx));
            return out;
        }

        let mut flat_idx = 0usize;
        let room = reading_width(window);
        let (mut taste, mut vows, mut lists) = (Vec::new(), Vec::new(), Vec::new());
        let mut steps = None;
        let mut ask = None;
        for sec in &self.page.sections {
            let shape = match sec.label.as_str() {
                "How to work" => RuleShape::Step(0),
                "Likes" => RuleShape::Said { liked: true },
                "Dislikes" => RuleShape::Said { liked: false },
                "Always" => RuleShape::Vow(Vow::Always),
                "Never" => RuleShape::Vow(Vow::Never),
                "Ask me first" => RuleShape::Vow(Vow::Ask),
                _ => RuleShape::Plain,
            };
            let mut rows = Vec::with_capacity(sec.rows.len());
            let mut under = Vec::new();
            for (i, row) in sec.rows.iter().enumerate() {
                if !self.review_mode || row.needs_review() {
                    if !self.edit_conflict && editing_row_id == Some(row.id.as_str()) {
                        rendered_edit_row = true;
                    }
                    let shape = match shape {
                        RuleShape::Step(_) => RuleShape::Step(i + 1),
                        other => other,
                    };
                    if matches!(shape, RuleShape::Step(_)) {
                        under.extend(
                            self.row_editor(row, cx)
                                .or_else(|| self.opened_rule(row, false, cx).1),
                        );
                    }
                    rows.push(self.render_row(row, flat_idx, shape, cx));
                }
                flat_idx += 1;
            }
            if rows.is_empty() {
                continue;
            }
            match shape {
                RuleShape::Step(_) => {
                    let body = Steps::new(rows).under(under);
                    steps = Some(guide_part(sec.label.clone(), None, pal, body));
                }
                RuleShape::Said { liked } => taste.push(guide_part(
                    if liked { "You like" } else { "You don't" },
                    None,
                    pal,
                    said_stack(rows),
                )),
                // Always, Never, then Ask me first, one under another: each rule a line with
                // its mark, so the heading needs none.
                RuleShape::Vow(vow) => {
                    let part = guide_part(sec.label.clone(), None, pal, vow_lines(rows));
                    if vow == Vow::Ask {
                        ask = Some(part);
                    } else {
                        vows.push(part);
                    }
                }
                RuleShape::Plain => {
                    lists.push(ProfileSection::new(pal, sec.label.clone(), rows).into_any_element())
                }
            }
        }
        out.extend(steps);
        if !taste.is_empty() {
            out.push(side_by_side(taste, theme::TASTE_MIN_PX, room));
        }
        out.extend(vows);
        out.extend(ask);
        out.extend(lists);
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
        out
    }

    /// What's about this profile elsewhere in Inline, under its guide at full width.
    fn profile_about(&self, window: &Window, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        if self.review_mode
            || self.active_page != ActivePage::Profile
            || self.page.load_error.is_some()
        {
            return Vec::new();
        }
        let target = inline_core::Target::Profile(self.page.profile_name.clone());
        let mut about = Vec::from_iter(self.read_in_part(window, cx));
        about.extend(self.render_about(&target, window, cx));
        about
    }
}

impl MainWindow {
    /// The project page: its cover with Overview | What agents read and Edit,
    /// then where it stands or exactly what `start` adds after Main.
    fn render_project(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let pal = self.theme_mode.palette();
        let Some(m) = self.project.clone() else {
            return guide_column(vec![empty_state("This project isn't there any more.", pal)]);
        };
        let agent = matches!(self.active_page, ActivePage::ProjectAgent(_));
        let name = m.name.clone();
        let selected = if agent {
            2
        } else {
            usize::from(self.boards.project_board)
        };
        let modes = PlaceTabs::new(
            "project-modes",
            vec!["Overview".into(), "Board".into(), "What agents read".into()],
            selected,
            pal,
        )
        .on_select(cx.listener(|this, i: &usize, _, cx| {
            this.keyboard_focus = false;
            this.boards.project_board = *i == 1;
            let want_agent = *i == 2;
            if want_agent != matches!(this.active_page, ActivePage::ProjectAgent(_)) {
                this.toggle_project_agent(cx);
            }
            // Every view opens at its top, so the cover stays where it was.
            this.scroll_handle.set_offset(gpui::Point::default());
            cx.notify();
        }));
        let mut cover = Cover::new(pal, m.title.clone(), m.purpose.clone().unwrap_or_default())
            .kind(assets::PROJECTS, "Project")
            .low()
            .beside(self.lead_key(window, cx));
        if self.project_editor.is_some() {
            for button in self.project_editor_buttons("project-cover", cx) {
                cover = cover.action(button);
            }
        } else {
            // Edit stays on both views, so the switch beside it never moves. From What
            // agents read it goes back to the Overview to edit there.
            cover = cover.tabs(modes).action(self.add_button(cx)).action(
                Button::new("project-edit", "Edit project", pal)
                    .keyboard()
                    .on_click(cx.listener(|this, _, window, cx| {
                        if matches!(this.active_page, ActivePage::ProjectAgent(_)) {
                            this.toggle_project_agent(cx);
                        }
                        this.boards.project_board = false;
                        this.begin_project_edit(window, cx)
                    })),
            );
        }
        if self.place_shown().is_some() {
            return self.render_place_page(cover.into_any_element());
        }
        let body = self.project_body(m, name, agent, window, cx);
        page_stack(vec![cover.into_any_element(), guide_column(body)])
    }

    fn project_body(
        &self,
        m: crate::needs::ProjectModel,
        name: String,
        agent: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let pal = self.theme_mode.palette();
        let mut out = Vec::new();

        if !agent && self.project_editor.is_some() {
            return self.render_project_editor(window, cx);
        }

        if agent {
            out.push(
                AgentLine::new(pal, m.name.clone(), m.tokens, None, self.copied)
                    .intro(
                        "Sent by start() after Main, in this project's folders and any clone of its repo. ",
                    )
                    .focused(self.keyboard_focus && !self.search_open)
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
        let (hide_name, shown_name) = (name.clone(), name.clone());
        let target = inline_core::Target::Project(name);
        let (hero, saved) = self.saved_about(&target);
        // What agents read here besides this: the project's own profiles, then Main.
        let reads: Vec<gpui::AnyElement> = m
            .profiles
            .iter()
            .map(|p| (p.name.clone(), p.title.clone(), p.when.clone()))
            .chain(
                self.profiles_cache
                    .iter()
                    .filter(|p| p.name == "main" && m.profiles.iter().all(|x| x.name != "main"))
                    .map(|p| (p.name.clone(), p.title(), p.when())),
            )
            .map(|(name, title, when)| {
                let at = crate::tabs::Address::Profile(name, crate::tabs::ProfileView::Guide);
                self.place_card("project", at, title, when, cx)
            })
            .collect();
        let open_saved: StrHandler =
            Rc::new(cx.listener(|this, id: &str, _, cx| this.open_saved_tab(Some(id), cx)));
        let wide = crate::components::project_page::left_width(window);
        let tied = vec![
            self.reads_part(&hide_name, reads, wide, cx),
            self.boards_part(&hide_name, wide, cx),
        ];
        out.push(
            ProjectOverview::new(pal, m, hero, fix_open)
                .tied(tied)
                .no_pictures(self.no_project_pictures(cx))
                .hidden(self.boxes_hidden(&hide_name))
                .on_hide(Rc::new(cx.listener(
                    move |this, b: &(String, String), _, cx| {
                        this.hide_box(&hide_name, &b.0, &b.1, cx);
                    },
                )))
                .on_toggle_fix(Box::new(cx.listener(|this, _, _, cx| {
                    this.keyboard_focus = false;
                    this.open_fix = if this.open_fix.as_deref() == Some("project") {
                        None
                    } else {
                        Some("project".into())
                    };
                    cx.notify();
                })))
                .on_copy_fix(Box::new(cx.listener(|this, _, _, cx| {
                    let cmds = this
                        .project
                        .as_ref()
                        .and_then(|m| m.check.as_ref())
                        .map(|c| c.commands.clone())
                        .unwrap_or_default();
                    this.copy_commands(&cmds, cx);
                })))
                .on_copy(Rc::new(cx.listener(|this, words: &str, _, cx| {
                    this.copy_words(words.to_string(), "Copied the command", cx);
                })))
                .on_folder(Rc::new(cx.listener(|this, path: &str, _, cx| {
                    if let Err(e) = platform::open_in_external_editor(Path::new(path)) {
                        this.push_toast(e, None, None, cx);
                    }
                })))
                .on_hero(open_saved.clone())
                .into_any_element(),
        );
        out.extend(self.render_about(&target, window, cx));
        if !self.boxes_hidden(&shown_name).is_empty() {
            out.push(
                div()
                    .mx(-theme::s12())
                    .child(
                        Button::new("project-show-hidden", "Show what's hidden here", pal)
                            .kind(ButtonKind::Quiet)
                            .keyboard()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.unhide_boxes(&shown_name, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        if !saved.is_empty() {
            out.push(crate::components::kept_part(
                "More references",
                "Pictures and websites kept for this project.",
                Some(self.add_pictures_button(cx)),
                pal,
                Wall::new(pal, saved)
                    .within(guide_width(window))
                    .on_select(open_saved)
                    .on_menu(self.item_menu_handler(cx))
                    .into_any_element(),
            ));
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

/// Inline's hook is in Claude Code's settings, whatever else is or isn't.
fn claude_hook_there() -> bool {
    setup::claude_code_hook_exe(&ClaudePaths::default_paths()).is_some()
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
        crate::components::set_keyboard_focus(self.keyboard_focus);
        self.out_of_sight &= self.hwnd.is_some_and(|h| !platform::on_show(h));
        crate::pictures::drawing(window, self.out_of_sight, cx);
        if let Some(why) = self.save_problem.take() {
            cx.defer_in(window, move |this, _, cx| {
                this.push_toast(format!("Settings couldn't be saved: {why}"), None, None, cx)
            });
        }
        if self.place_shown().is_some() {
            cx.defer_in(window, |this, window, cx| this.ask_place_board(window, cx));
        }
        self.sync_describe(window, cx);
        self.note_stopped_plugins(cx);
        if let Some(said) = crate::first_party::voice::take_said(cx) {
            self.push_toast(said, None, None, cx);
        }
        for (said, undo) in crate::first_party::take_said(cx) {
            let action = undo.as_ref().map(|_| "Undo".to_string());
            self.push_toast(said, action, undo, cx);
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
        if !self.settings_open {
            self.cancel_recording(cx);
        }
        if self.active_page == ActivePage::Plugin(crate::first_party::recorder::ID.into()) {
            cx.set_global(crate::first_party::recorder::RecordKey(
                self.settings.hotkey_for(HotkeySlot::Record),
            ));
        }
        if matches!(self.active_page, ActivePage::Plugin(_)) {
            let keys = crate::first_party::Keys {
                colour: self.settings.hotkey_for(HotkeySlot::Colour),
                ghost: self.settings.hotkey_for(HotkeySlot::Ghost),
            };
            if cx.try_global() != Some(&keys) {
                cx.set_global(keys);
            }
        }
        if self.active_page == ActivePage::Saved {
            self.read_new_clips(cx);
        }
        // Left, it's closed: nothing plays that you can't see.
        if !matches!(self.active_page, ActivePage::Recording(_)) {
            self.player = None;
        }
        if let Some(clip) = crate::first_party::take_draw(cx) {
            cx.defer_in(window, move |this, window, cx| {
                let on = this.vault.draw_on_clip(&clip);
                this.draw_on(on, window, cx)
            });
        }
        if let Some(place) = crate::first_party::take_place(cx)
            && let Some(place) = crate::tabs::Address::parse(&place)
        {
            cx.defer_in(window, move |this, window, cx| {
                this.go_to(&place, crate::components::How::Here, window, cx)
            });
        }
        let pal = self.theme_mode.palette();
        self.sync_tabs();
        self.tidy_boards(window, cx);
        self.sync_note_body(window, cx);
        theme::set_beside_the_page(self.beside_the_page_px(window));
        let title_bar = self.render_title_bar(window, cx);
        let sidebar = self.render_sidebar(window, cx);
        let page_list = self.render_page_list(window, cx);

        let frame = PageFrame::new(self.scroll_handle.clone());
        // A plugin's page that takes the whole window and scrolls inside.
        let mut filled = None;
        let content = match &self.active_page {
            ActivePage::Board(_) => frame,
            ActivePage::Boards => frame
                .wide()
                .child(guide_column(self.render_boards_index(window, cx))),
            ActivePage::Home => frame.wide().child(self.render_home(window, cx)),

            ActivePage::NewProject => frame
                .wide()
                .child(guide_column(self.render_project_editor(window, cx))),

            ActivePage::Projects => frame.wide().child(guide_column(self.render_place_index(
                crate::tabs::Kind::Projects,
                window,
                cx,
            ))),
            ActivePage::Profiles => frame.wide().child(guide_column(self.render_place_index(
                crate::tabs::Kind::Profiles,
                window,
                cx,
            ))),

            ActivePage::Tools => frame.wide().child(self.render_shelf(window, cx)),
            ActivePage::History => frame
                .wide()
                .child(guide_column(self.render_history(window, cx))),
            ActivePage::Spellbook => frame
                .wide()
                .child(guide_column(self.render_spellbook(window, cx))),
            ActivePage::Spell(id) => {
                let id = id.clone();
                frame
                    .wide()
                    .child(guide_column(self.render_spell(&id, window, cx)))
            }

            // A place's own board takes the whole page under its cover, like a board.
            _ if self.place_shown().is_some() => frame,
            ActivePage::Project(_) | ActivePage::ProjectAgent(_) => {
                frame.wide().child(self.render_project(window, cx))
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
                        .on_back(Box::new(cx.listener(|this, _, window, cx| {
                            this.keyboard_focus = false;
                            this.go_back(window, cx);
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
                let fills = running.is_some_and(|r| r.fills());
                match running.map(|r| (r.info().name, r.wide(), r.page(window, cx))) {
                    Some((_, _, Ok(page))) if fills => {
                        filled = Some(page);
                        frame
                    }
                    Some((_, false, Ok(page))) => frame.child(page),
                    Some((_, true, Ok(page))) => frame.wide().child(
                        div()
                            .w_full()
                            .pt(theme::s8())
                            .child(crate::components::things::at_the_edges(page)),
                    ),
                    Some((name, _, Err(why))) => {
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

            ActivePage::Profile
            | ActivePage::Gallery
            | ActivePage::Workflows
            | ActivePage::ProfileBoards
            | ActivePage::AgentView => frame.wide().child(self.render_profile(window, cx)),
            ActivePage::Notes => frame
                .wide()
                .child(guide_column(self.render_notes_tab(window, cx))),
            ActivePage::Saved => frame.wide().child(
                self.render_saved(theme::layout_width(window) >= theme::PANEL_BREAKPOINT, cx),
            ),
            ActivePage::Note(_) if self.notes.page.as_ref().is_some_and(|p| !p.letter) => frame,
            ActivePage::Note(_) => frame.wide().child(self.render_note_page(window, cx)),
            // A conversation is a chat: it scrolls inside, with the box at its foot.
            ActivePage::Messages(_) | ActivePage::Recording(_) => frame,
        };
        // It stays in reach while the note scrolls under it.
        let page_bar = match &self.active_page {
            ActivePage::Note(_) => self.render_pen_bar(cx),
            ActivePage::Tool | ActivePage::Plugin(_) => {
                let name = self.page_name();
                Some(self.tool_top(name, window, cx))
            }
            _ => None,
        };

        // One open picture lies over the page. A narrow window shows it in place instead.
        let viewer = (matches!(
            self.active_page,
            ActivePage::Gallery | ActivePage::Saved | ActivePage::Profile
        ) && theme::layout_width(window) >= theme::PANEL_BREAKPOINT
            && !self.saved.has_draft())
        .then(|| self.render_viewer(cx))
        .flatten()
        .or_else(|| self.render_board_viewer(window, cx))
        .or_else(|| self.render_preview_view(cx));
        // A board fills the page itself: it has no column and doesn't scroll.
        let content = if matches!(self.active_page, ActivePage::Board(_)) {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .child(self.render_board_page())
                .into_any_element()
        } else if matches!(self.active_page, ActivePage::Note(_))
            && self.notes.page.as_ref().is_some_and(|p| !p.letter)
        {
            // A note is one sheet to the foot of the window; its text scrolls inside it.
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .child(self.render_note_page(window, cx))
                .into_any_element()
        } else if let Some(page) = filled {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(page)
                .into_any_element()
        } else if matches!(self.active_page, ActivePage::Recording(_)) {
            // As big as the window lets it: nothing here scrolls.
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .children(self.player.clone())
                .into_any_element()
        } else if let ActivePage::Messages(thread) = &self.active_page {
            let thread = thread.clone();
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .child(self.render_messages_page(thread, window, cx))
                .into_any_element()
        } else if self.place_shown().is_some() {
            let page = if matches!(self.active_page, ActivePage::Project(_)) {
                self.render_project(window, cx)
            } else {
                self.render_profile(window, cx)
            };
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .child(page)
                .into_any_element()
        } else {
            content.into_any_element()
        };

        // `track_focus` sits on the content under the top bar, so GPUI's focus handling never
        // eats the bar's window drags and double-clicks. Keys still bubble to `on_key_down`.
        let body = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_row()
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            // Images dropped on a profile page open the add photo card; everything else links.
            .on_drop(
                cx.listener(|this, paths: &gpui::ExternalPaths, window, cx| {
                    if crate::drag_out::is_out() {
                        return;
                    }
                    if this.active_page == ActivePage::Tool
                        && let Some(p) = paths.paths().first()
                        && this.drop_tool_file(p, cx)
                    {
                        return;
                    }
                    this.handle_drop_paths(paths, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, window, cx| {
                crate::drag_out::moved(ev, window, cx);
                if this.active_page == ActivePage::Tool && ev.dragging() {
                    this.strip_move(&ev.position, cx);
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| this.strip_up()),
            )
            // The list is part of the Notes or Boards page, so it sits inside the page's panel.
            .children(page_list)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .children(page_bar)
                    .child(content),
            )
            .children(viewer)
            .child(crate::components::tour::mark("page"))
            .bg(pal.shell)
            .rounded_tl(theme::r_page())
            .border_t(theme::hairline(window))
            .border_l(theme::hairline(window))
            .border_color(pal.line);
        let float = self
            .shown_plugin()
            .and_then(|r| r.float(window, cx))
            .or_else(|| self.render_picks(cx));
        let find = self.render_find(window, cx);
        let body = body.children(float).children(find);
        let under_the_bar = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .overflow_hidden()
            .child(sidebar)
            .child(body);

        let profile_add = (self.profile_add_open
            && matches!(
                self.active_page,
                ActivePage::Profile
                    | ActivePage::Gallery
                    | ActivePage::Workflows
                    | ActivePage::ProfileBoards
                    | ActivePage::AgentView
                    | ActivePage::Project(_)
                    | ActivePage::ProjectAgent(_)
            ))
        .then(|| {
            let project = matches!(
                self.active_page,
                ActivePage::Project(_) | ActivePage::ProjectAgent(_)
            );
            let says: Vec<String> = if project {
                links::ADD_TO_PROJECT.map(str::to_owned).into()
            } else {
                ADD_TO_PROFILE.map(|(says, _)| says.to_owned()).into()
            };
            let menu = crate::components::ActionMenu::new("profile-add-items", pal, says)
                .keyboard()
                .on_select(Rc::new(cx.listener(
                    move |this, index: &usize, window, cx| {
                        this.profile_add_open = false;
                        if project {
                            this.add_to_project(*index, window, cx);
                            return;
                        }
                        if let Some((_, what)) = ADD_TO_PROFILE.get(*index) {
                            this.add_to_profile(*what, window, cx);
                        }
                        cx.notify();
                    },
                )))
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
        let lead_float = self.render_lead(window, cx);
        let shell_menu = self.render_shell_menu(window, cx);
        let rename = self.render_rename(window, cx);
        let plugin_over = self.shown_plugin().and_then(|r| r.over(window, cx));
        if self.plugin_over && plugin_over.is_none() {
            // Its fields are gone, so the window has the keys again.
            self.focus_handle.focus(window);
        }
        self.plugin_over = plugin_over.is_some();

        div()
            .relative()
            .size_full()
            .bg(pal.bar)
            .text_color(pal.text)
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_key_down(cx.listener(Self::on_key_down))
            // A press is the mouse's: focus rings are for the keyboard only.
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| {
                if this.keyboard_focus {
                    this.keyboard_focus = false;
                    cx.notify();
                }
            }))
            // The mouse's side buttons go back and forward, as in a browser.
            .capture_any_mouse_down(cx.listener(|this, ev: &gpui::MouseDownEvent, window, cx| {
                use gpui::{MouseButton, NavigationDirection};
                match ev.button {
                    MouseButton::Navigate(NavigationDirection::Back) => {
                        cx.stop_propagation();
                        this.go_back(window, cx);
                    }
                    MouseButton::Navigate(NavigationDirection::Forward) => {
                        cx.stop_propagation();
                        this.go_forward(window, cx);
                    }
                    _ => {}
                }
            }))
            .child(title_bar)
            .child(under_the_bar)
            .when_some(profile_add, |el, m| el.child(m))
            .when_some(inbox, |el, inbox| el.child(inbox))
            .when_some(note_float, |el, m| el.child(m))
            .when_some(lead_float, |el, m| el.child(m))
            .when_some(shell_menu, |el, m| el.child(m))
            .when(self.search_open, |el| el.child(self.render_go(cx)))
            .when_some(rename, |el, m| el.child(m))
            .when_some(plugin_over, |el, m| el.child(m))
            .when_some(self.render_make_menu(window, cx), |el, m| el.child(m))
            .when_some(self.render_profile_naming(window, cx), |el, m| el.child(m))
            .when_some(self.render_settings_float(window, cx), |el, m| el.child(m))
            .when_some(self.render_tour(window, cx), |el, m| el.child(m))
            .when_some(self.render_list_drag(cx), |el, m| el.child(m))
            .when(!self.toasts.is_empty(), |el| {
                el.child(
                    ToastStack::new(pal, self.toasts.clone())
                        .on_action(cx.listener(|this, payload: &(u64, String), window, cx| {
                            if payload.1 == SHOW_ABOUT {
                                this.close_toast(payload.0, cx);
                                this.settings_group = crate::settings::Group::About;
                                this.open_settings(cx);
                                return;
                            }
                            this.handle_toast_undo(payload.0, &payload.1, window, cx);
                        }))
                        .on_close(cx.listener(|this, id: &u64, _, cx| {
                            this.close_toast(*id, cx);
                        }))
                        .on_point(cx.listener(|this, on: &bool, _, _| {
                            this.toast_pointed = *on;
                        })),
                )
            })
    }
}

const INSTALL_INL_FIRST: &str = "Inline can't find inl.exe beside it or on PATH. Install Inline with Inline-Setup.exe (or cargo install --path crates/inl), then try again.";

/// The `inl` path to put in copied snippets: the hooked one, an installed one, or plain `inl`.
fn inl_exe_for_snippets() -> PathBuf {
    setup::claude_code_hook_exe(&ClaudePaths::default_paths())
        .filter(|p| !setup::is_cargo_target_path(p))
        .or_else(find_stable_inl_exe)
        .unwrap_or_else(|| PathBuf::from("inl"))
}

/// What a toast's own Undo or Redo is about, from its words: `Deleted Shop.` after an Undo is
/// said as `Undone: deleted Shop`.
fn said_again(toast: &Option<ToastItem>) -> Option<(String, bool)> {
    let toast = toast.as_ref()?;
    let words = toast.message.trim_end_matches('.');
    for (before, back) in [("Undone: ", false), ("Done again: ", true)] {
        if let Some(what) = words.strip_prefix(before) {
            return Some((what.into(), back));
        }
    }
    Some((words.into(), true))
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

/// How many of one place's things show before "Show more".
const INBOX_FEW: usize = 3;

/// "8 rules, 2 references": what waits for one place.
fn what_waits(group: &[InboxRuleRow]) -> String {
    use inline_core::Kind;
    [
        (Kind::Rule, "rule", "rules"),
        (Kind::Reference, "reference", "references"),
        (Kind::Memory, "memory", "memories"),
    ]
    .iter()
    .filter_map(|(kind, one, many)| {
        let n = group.iter().filter(|r| r.kind == *kind).count();
        (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
    })
    .collect::<Vec<_>>()
    .join(", ")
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
                    text: match item.kind {
                        inline_core::Kind::Rule => item.text(),
                        _ => item.title(),
                    },
                    said: item
                        .doc
                        .get_str("user_said")
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .map(|s| format!("It says you said: \u{201c}{s}\u{201d}")),
                    stance: item.level().map(Into::into),
                    kind: item.kind,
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

/// What Quick capture needs from Settings.
fn capture_settings(
    settings: &AppSettings,
    settings_path: &std::path::Path,
) -> crate::views::capture_window::CaptureSettings {
    crate::views::capture_window::CaptureSettings {
        attach_copied: settings.attach_copied,
        snip_note: settings.snip_note,
        themes_dir: crate::settings::themes_dir(settings_path),
        theme_night: settings.theme_night.clone(),
        theme_day: settings.theme_day.clone(),
    }
}

/// Windows' thin frame round the window takes the title bar's colour, so the edge reads as the
/// app's own: no light grey line, and no black one where the frame would be left uncoloured.
fn colour_window_frame(hwnd: Option<isize>, mode: ThemeMode) {
    let Some(hwnd) = hwnd else {
        return;
    };
    frame_in(hwnd, mode.palette().bar);
}

/// Windows' thin frame round a window, in one of the app's colours.
pub fn frame_in(hwnd: isize, colour: gpui::Hsla) {
    let c = colour.to_rgb();
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    platform::set_frame_colour(hwnd, (byte(c.r) << 16) | (byte(c.g) << 8) | byte(c.b));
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
        // One from before 0.27, when an agent's rule with the user's words was live at once.
        let live = agent
            .add_rule(inline_core::AddRule {
                profile: "ui".into(),
                level: inline_core::Level::Prefer,
                text: "Live unreviewed rule.".into(),
                why: None,
                user_said: Some("I like this spacing".into()),
                screenshot: None,
            })
            .unwrap();
        let text = std::fs::read_to_string(&live.path).unwrap();
        std::fs::write(&live.path, text.replace("status: proposed\n", "")).unwrap();
        let (home, profiles, _) = HomeModel::load_with_data(&user, false, &[]);
        let rules = inbox_rules(&profiles);
        let ui_rows = rules.get("ui").expect("ui inbox rows");
        assert_eq!(ui_rows.len(), 3);
        assert_eq!(ui_rows.iter().filter(|r| r.is_proposed).count(), 2);
        assert_eq!(ui_rows.iter().filter(|r| !r.is_proposed).count(), 1);
        assert!(ui_rows.iter().all(|r| r.profile_title == "UI"));
        let said: Vec<&str> = ui_rows.iter().filter_map(|r| r.said.as_deref()).collect();
        assert_eq!(
            said,
            ["It says you said: \u{201c}I like this spacing\u{201d}"]
        );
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
        let (home, profiles, _) = HomeModel::load_with_data(&vault, false, &[]);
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
