//! Quick Capture floating window.
//! Pre-warmed at startup (`show: false`) and shown/hidden via Win32 for < 5 ms hotkey latency.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Styled, Subscription, Window, div,
};
use gpui_component::input::{self as input, InputEvent, InputState};
use inline_core::{AddRule, ImageInput, Level, NewNote, Saved, Target, Vault, secrets};

use crate::clipboard::{self, CapturedImage, ClipboardTracker};
use crate::components::{
    Anchor, CaptureKind, CaptureMenu, CapturePanelView, MenuRow, SwitcherEntry,
    sync_component_theme,
};
use crate::hotkey_tray::HotkeyTrayHandle;
use crate::model::{PageModel, suggest_profile};
use crate::notes_model::{self, Place, TitleRow};
use crate::platform;
use crate::snip::{self, Snip};
use crate::theme::{self, ThemeMode};

pub type SavedCallback = Rc<dyn Fn(Saved, &mut App) + 'static>;
/// Opens Snip & mark up in the main window on a picture kept in the vault.
pub type MarkUpCallback = Rc<dyn Fn(String, &mut App) + 'static>;
/// Offers a snip that came through; true if it was taken, so Quick capture stays away.
pub type SnipCallback = Rc<dyn Fn(&CapturedImage, &mut App) -> bool + 'static>;

/// Where Quick capture opens from, so its choices start there.
#[derive(Debug, Clone, Default)]
pub struct CaptureStart {
    pub profile: Option<String>,
    pub kind: Option<CaptureKind>,
    /// `project:<name>` or `profile:<name>`, for a Note or a Letter.
    pub about: Option<String>,
    /// A note's id, for Add to a note.
    pub note: Option<String>,
    /// From `Add rule`: a rule, so a Note or Letter picked last time goes back to Dislike.
    pub rule: bool,
}

/// What Settings says about Quick capture, kept current by the main window.
#[derive(Debug, Clone)]
pub struct CaptureSettings {
    /// Takes a picture you copied in the last 30 seconds.
    pub attach_copied: bool,
    /// It opens after a snip.
    pub snip_note: bool,
    /// Where the themes are and which are chosen, so Quick capture opened from the tray
    /// shows a theme file saved since.
    pub themes_dir: std::path::PathBuf,
    pub theme_night: Option<String>,
    pub theme_day: Option<String>,
}

impl gpui::Global for CaptureSettings {}

#[derive(Clone)]
pub struct CaptureInit {
    pub theme_mode: ThemeMode,
    pub ui_scale: f32,
    pub initial_title: Option<String>,
    pub initial_why: Option<String>,
    pub initial_image: Option<CapturedImage>,
    pub initial_profile: Option<String>,
    pub standalone: bool,
    /// A test run: the window stays cloaked off-screen and never takes focus.
    pub offscreen: bool,
    /// The Win32 thread the snip listens on.
    pub hotkeys: Option<Rc<HotkeyTrayHandle>>,
    /// Off in tests (`--no-screenclip`), so the real snip overlay never covers the screen.
    pub launch_screenclip: bool,
    /// Starts a snip as soon as the window opens (`--snip`, standalone test runs).
    pub start_snip: bool,
    /// Off in tests that mustn't touch the clipboard.
    pub clipboard_allowed: bool,
    /// What it starts as (`--capture-kind`).
    pub start: CaptureStart,
    /// Opens a menu at once (`--capture-menu`: Save as; `--capture-menu2`: the second).
    pub start_menu: Option<bool>,
    /// Saves at once (`--capture-save`), so a test run can check what gets written.
    pub start_save: bool,
}

impl Default for CaptureInit {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::Day,
            ui_scale: 1.0,
            initial_title: None,
            initial_why: None,
            initial_image: None,
            initial_profile: None,
            standalone: false,
            offscreen: false,
            hotkeys: None,
            launch_screenclip: true,
            start_snip: false,
            clipboard_allowed: true,
            start: CaptureStart::default(),
            start_menu: None,
            start_save: false,
        }
    }
}

/// How long a snip may take before Inline stops waiting for it.
const SNIP_TIMEOUT: Duration = Duration::from_secs(30);
/// How often a running snip checks whether you came back to Inline.
const SNIP_POLL: Duration = Duration::from_millis(250);
/// Shown when an image is attached and Save as is Memory (memories are text-only).
const MEMORY_IMAGE_NOTICE: &str = "Memories are text-only and can't keep the attached image. Click the image to remove it, or save as a Reference or Note.";

/// True when Quick Capture has an image attached while a text-only kind (Memory) is selected.
fn memory_image_conflict(kind: CaptureKind, has_image: bool) -> bool {
    kind == CaptureKind::Memory && has_image
}

/// What a menu row sets.
#[derive(Debug, Clone)]
enum Pick {
    Kind(CaptureKind),
    Profile(usize),
    /// A project that keeps the reference, instead of a profile.
    Project(String),
    /// A Note's subject; None for Loose.
    About(Option<String>),
    Letter(String),
    Note(String),
}

/// A snip in progress: waiting for a new image on the clipboard.
struct SnipWait {
    id: u64,
    /// The clipboard's sequence number when the snip started.
    seq: u32,
    started: Instant,
    /// Another app (the snip overlay) has been in front since the snip started, so Inline
    /// coming to the front again means you came back.
    left: bool,
    /// Started from the panel's Snip button, so a cancelled snip shows the panel again.
    from_panel: bool,
}

pub struct CaptureWindow {
    vault: Vault,
    clipboard: ClipboardTracker,
    title_input: Entity<InputState>,
    why_input: Entity<InputState>,
    screenshot: Option<CapturedImage>,
    kind: CaptureKind,
    profiles: Vec<SwitcherEntry>,
    profile_idx: usize,
    /// Projects, then profiles: what a Note can be about or a Letter can go to.
    places: Vec<Place>,
    /// Every non-letter note, newest first, for Add to a note (typing searches all of them).
    /// Read when Add to a note needs it, not on every open: it reads every note.
    all_notes: Option<Vec<TitleRow>>,
    note_search_input: Entity<InputState>,
    /// A Note's subject (None: Loose), a Letter's place, and the note to add to.
    about: Option<String>,
    letter_to: Option<String>,
    note_to: Option<String>,
    /// The project a Reference goes to; None: the profile picked.
    refer_to: Option<String>,
    menu: Option<CaptureMenu>,
    picks: Vec<Pick>,
    anchors: (Anchor, Anchor),
    error: Option<String>,
    theme_mode: ThemeMode,
    ui_scale: f32,
    hwnd: Option<isize>,
    standalone: bool,
    offscreen: bool,
    hotkeys: Option<Rc<HotkeyTrayHandle>>,
    launch_screenclip: bool,
    clipboard_allowed: bool,
    snip: Option<SnipWait>,
    snip_gen: u64,
    on_saved: Option<SavedCallback>,
    on_mark_up: Option<MarkUpCallback>,
    on_snip: Option<SnipCallback>,
    focus_handle: FocusHandle,
    _subs: Vec<Subscription>,
}

impl CaptureWindow {
    pub fn new(
        vault: Vault,
        clipboard: ClipboardTracker,
        init: CaptureInit,
        on_saved: Option<SavedCallback>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let theme_mode = init.theme_mode;
        let ui_scale = init.ui_scale;
        theme::apply_ui_scale(window, ui_scale);
        sync_component_theme(theme_mode.palette(), ui_scale, cx);
        crate::note_editor::apply(theme_mode.palette(), cx);

        let title_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("Rule or note…");
            if let Some(ref t) = init.initial_title {
                s.set_value(t.clone(), window, cx);
            }
            s
        });
        let why_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder("Why (optional)");
            if let Some(ref w) = init.initial_why {
                s.set_value(w.clone(), window, cx);
            }
            s
        });

        let profiles = PageModel::switcher_only(&vault);
        let has_img = init.initial_image.is_some();
        let suggested = init.initial_profile.unwrap_or_else(|| {
            suggest_profile(
                &profiles,
                None,
                init.initial_title.as_deref().unwrap_or(""),
                has_img,
            )
        });
        let profile_idx = profiles
            .iter()
            .position(|p| p.name == suggested)
            .unwrap_or(0);
        let places = notes_model::places(&vault);
        let note_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find a note…"));

        let sub_title = cx.subscribe_in(&title_input, window, |this, _, ev, window, cx| match ev {
            InputEvent::PressEnter { secondary: false } => {
                this.save(window, cx);
            }
            InputEvent::Change => {
                this.check_secrets(cx);
            }
            _ => {}
        });
        let sub_why = cx.subscribe_in(&why_input, window, |this, _, ev, window, cx| match ev {
            InputEvent::PressEnter { secondary: true } => {
                this.save(window, cx);
            }
            InputEvent::Change => {
                this.check_secrets(cx);
            }
            _ => {}
        });
        let sub_note_search = cx.subscribe_in(
            &note_search_input,
            window,
            |this, _, ev, window, cx| match ev {
                InputEvent::Change => this.refresh_note_menu(window, cx),
                InputEvent::PressEnter { .. } => {
                    if let Some(i) = this
                        .menu
                        .as_ref()
                        .filter(|m| !m.rows.is_empty())
                        .map(|m| m.highlighted)
                    {
                        this.pick(i, window, cx);
                    }
                }
                _ => {}
            },
        );

        if init.standalone {
            title_input.update(cx, |s, cx| s.focus(window, cx));
        }

        let hwnd = platform::hwnd_of(window);
        if let Some(hwnd) = hwnd.filter(|_| !init.offscreen) {
            platform::watch_window(hwnd, None);
        }
        // Alt+F4 puts it away as Escape does. Closed for good, Quick capture and Snip would
        // do nothing until Inline starts again.
        let me = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            me.update(cx, |this, cx| {
                if !this.standalone {
                    this.hide(window, cx);
                }
                this.standalone
            })
            .unwrap_or(true)
        });
        let focus_handle = cx.focus_handle();
        if init.start_snip {
            cx.defer_in(window, |this: &mut Self, window, cx| {
                this.start_snip(false, window, cx)
            });
        }
        let start = init.start.clone();
        let start_menu = init.start_menu;
        let start_save = init.start_save;
        cx.defer_in(window, move |this: &mut Self, window, cx| {
            this.apply_start(start, window, cx);
            if let Some(second) = start_menu {
                this.open_menu(second, window, cx);
            }
            if start_save {
                this.save(window, cx);
                if let Some(ref e) = this.error {
                    eprintln!("{e}");
                }
            }
        });

        Self {
            vault,
            clipboard,
            title_input,
            why_input,
            screenshot: init.initial_image,
            kind: CaptureKind::Dislike,
            profiles,
            profile_idx,
            places,
            all_notes: None,
            note_search_input,
            about: None,
            letter_to: None,
            note_to: None,
            refer_to: None,
            menu: None,
            picks: Vec::new(),
            anchors: (Anchor::default(), Anchor::default()),
            error: None,
            theme_mode,
            ui_scale,
            hwnd,
            standalone: init.standalone,
            offscreen: init.offscreen,
            hotkeys: init.hotkeys,
            launch_screenclip: init.launch_screenclip,
            clipboard_allowed: init.clipboard_allowed,
            snip: None,
            snip_gen: 0,
            on_saved,
            on_mark_up: None,
            on_snip: None,
            focus_handle,
            _subs: vec![sub_title, sub_why, sub_note_search],
        }
    }

    pub fn set_appearance(
        &mut self,
        mode: ThemeMode,
        ui_scale: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.theme_mode = mode;
        self.ui_scale = ui_scale;
        theme::apply_ui_scale(window, ui_scale);
        sync_component_theme(mode.palette(), ui_scale, cx);
        crate::note_editor::apply(mode.palette(), cx);
        cx.notify();
    }

    /// Opens the pre-warmed Capture window on the monitor under the cursor, attaching any
    /// clipboard image from the last 30 s and choosing a profile (the current profile when
    /// opened via `Ctrl+N` inside Inline, or suggested from the foreground app when opened
    /// from the tray).
    pub fn show_capture(
        &mut self,
        start: CaptureStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(c) = cx.try_global::<CaptureSettings>().cloned() {
            let themes = inline_core::all_themes(&c.themes_dir);
            theme::choose_palettes(
                crate::settings::theme_palette(&themes, c.theme_night.as_deref(), ThemeMode::Night),
                crate::settings::theme_palette(&themes, c.theme_day.as_deref(), ThemeMode::Day),
            );
            sync_component_theme(self.theme_mode.palette(), self.ui_scale, cx);
            crate::note_editor::apply(self.theme_mode.palette(), cx);
        }
        let preferred_profile = start.profile.clone();
        let fg_app = if preferred_profile.is_none() {
            platform::foreground_app_stem()
        } else {
            None
        };
        self.profiles = PageModel::switcher_only(&self.vault);
        self.places = notes_model::places(&self.vault);
        self.all_notes = None;
        self.close_menu(window, cx);
        let attach = cx
            .try_global::<CaptureSettings>()
            .is_none_or(|s| s.attach_copied);
        if self.screenshot.is_none()
            && attach
            && let Some(img) = self.clipboard.recent_image()
        {
            self.screenshot = Some(img);
            self.kind = CaptureKind::Dislike;
        }
        let title_now = self.title_input.read(cx).value().to_string();
        let target = preferred_profile.unwrap_or_else(|| {
            suggest_profile(
                &self.profiles,
                fg_app.as_deref(),
                &title_now,
                self.screenshot.is_some(),
            )
        });
        if let Some(idx) = self.profiles.iter().position(|p| p.name == target) {
            self.profile_idx = idx;
        }
        self.apply_start(start, window, cx);

        self.reveal(window, cx);
    }

    /// Starts the choices where Quick capture was opened: a Note about the page you were
    /// on, or Add to the note you were reading. Opened elsewhere, a Note or Letter keeps
    /// what you picked last.
    fn apply_start(&mut self, start: CaptureStart, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(about) = start.about {
            self.refer_to = about.strip_prefix("project:").map(Into::into);
            self.about = Some(about.clone());
            self.letter_to = Some(about);
        }
        if let Some(id) = start.note {
            self.note_to = Some(id);
        }
        if let Some(kind) = start.kind {
            self.set_kind(kind, window, cx);
        } else if start.rule && !self.kind.is_profile_item() {
            self.set_kind(CaptureKind::Dislike, window, cx);
        }
    }

    /// Changes `Save as`, filling in a second choice it hasn't had yet.
    fn set_kind(&mut self, kind: CaptureKind, window: &mut Window, cx: &mut Context<Self>) {
        self.kind = kind;
        let profile_place = self
            .profiles
            .get(self.profile_idx)
            .filter(|p| p.name != "main")
            .map(|p| format!("profile:{}", p.name));
        match kind {
            CaptureKind::Letter if self.letter_to.is_none() => {
                self.letter_to =
                    profile_place.or_else(|| self.places.first().map(|p| p.about.clone()));
            }
            CaptureKind::AddToNote => {
                let first = self.note_rows().first().map(|n| n.id.clone());
                if self.note_to.is_none() {
                    self.note_to = first;
                }
            }
            _ => {}
        }
        let title_hint = match kind {
            CaptureKind::Website => "Website address",
            CaptureKind::SavedPicture => "Title (optional)",
            _ => "What did you notice?",
        };
        self.title_input
            .update(cx, |s, cx| s.set_placeholder(title_hint, window, cx));
        let hint = if kind.is_profile_item() {
            "Why (optional)"
        } else {
            "More (optional)"
        };
        self.why_input
            .update(cx, |s, cx| s.set_placeholder(hint, window, cx));
        self.sync_memory_image_notice();
        cx.notify();
    }

    fn sync_memory_image_notice(&mut self) {
        if memory_image_conflict(self.kind, self.screenshot.is_some()) {
            if self.error.is_none() {
                self.error = Some(MEMORY_IMAGE_NOTICE.into());
            }
        } else if self.error.as_deref() == Some(MEMORY_IMAGE_NOTICE) {
            self.error = None;
        }
    }

    /// The second choice: its word and value.
    /// Every non-letter note for Add to a note, read on first use after each open.
    fn note_rows(&mut self) -> &[TitleRow] {
        self.all_notes
            .get_or_insert_with(|| notes_model::all_notes(&self.vault))
    }

    fn second(&self) -> (String, String) {
        let place = |about: &Option<String>| {
            about.as_ref().map(|a| {
                self.places
                    .iter()
                    .find(|p| &p.about == a)
                    .map(|p| p.label.clone())
                    .unwrap_or_else(|| a.split_once(':').map(|(_, n)| n).unwrap_or(a).to_string())
            })
        };
        match self.kind {
            CaptureKind::Note | CaptureKind::Website | CaptureKind::SavedPicture => {
                match place(&self.about) {
                    Some(l) => ("about".into(), l),
                    None => (String::new(), "Loose".into()),
                }
            }
            CaptureKind::Letter => (
                "to agents in".into(),
                place(&self.letter_to).unwrap_or_else(|| "a project".into()),
            ),
            CaptureKind::Reference if self.refer_to.is_some() => {
                let project = self.refer_to.as_ref().map(|p| format!("project:{p}"));
                ("in".into(), place(&project).unwrap_or_default())
            }
            CaptureKind::AddToNote => {
                let title = self.note_to.as_ref().map(|id| {
                    self.all_notes
                        .iter()
                        .flatten()
                        .find(|n| &n.id == id)
                        .map(|n| n.title.clone())
                        .or_else(|| {
                            self.vault
                                .find_note(&format!("id:{id}"))
                                .ok()
                                .map(|n| n.title())
                        })
                        .unwrap_or_else(|| "a note".into())
                });
                ("to".into(), title.unwrap_or_else(|| "No notes yet".into()))
            }
            _ => (
                "in".into(),
                self.profiles
                    .get(self.profile_idx)
                    .map(|p| p.title.clone())
                    .unwrap_or_else(|| "Main".to_string()),
            ),
        }
    }

    /// Opens `Save as` (`second` false) or the second choice's menu, upward from it, and
    /// grows the panel so it fits.
    fn open_menu(&mut self, second: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.as_ref().is_some_and(|m| m.second == second) {
            self.close_menu(window, cx);
            return;
        }
        let mut rows = Vec::new();
        let mut picks = Vec::new();
        let mut row =
            |label: String, depth: usize, current: bool, divider_before: bool, pick: Pick| {
                rows.push(MenuRow {
                    label,
                    depth,
                    current,
                    divider_before,
                });
                picks.push(pick);
            };
        let mut extra_px = 0.0f32;
        let mut search_input = None;
        if !second {
            for k in CaptureKind::ALL {
                row(
                    k.label().into(),
                    0,
                    k == self.kind,
                    k == CaptureKind::Note,
                    Pick::Kind(k),
                );
            }
            extra_px = theme::CAPTURE_MENU_DIVIDER_PX;
        } else {
            match self.kind {
                CaptureKind::Note | CaptureKind::Website | CaptureKind::SavedPicture => {
                    row(
                        "Loose".into(),
                        0,
                        self.about.is_none(),
                        false,
                        Pick::About(None),
                    );
                    for p in &self.places {
                        let cur = self.about.as_ref() == Some(&p.about);
                        row(
                            p.label.clone(),
                            p.depth,
                            cur,
                            false,
                            Pick::About(Some(p.about.clone())),
                        );
                    }
                }
                CaptureKind::Letter => {
                    for p in &self.places {
                        let cur = self.letter_to.as_ref() == Some(&p.about);
                        row(
                            p.label.clone(),
                            p.depth,
                            cur,
                            false,
                            Pick::Letter(p.about.clone()),
                        );
                    }
                }
                CaptureKind::AddToNote => {
                    if self.note_rows().is_empty() {
                        return;
                    }
                    self.note_search_input
                        .update(cx, |s, cx| s.set_value("", window, cx));
                    for n in
                        notes_model::filter_notes(self.note_rows(), "", notes_model::RECENT_NOTES)
                    {
                        let cur = self.note_to.as_ref() == Some(&n.id);
                        row(n.title, 0, cur, false, Pick::Note(n.id));
                    }
                    search_input = Some(self.note_search_input.clone());
                    extra_px = theme::CAPTURE_MENU_SEARCH_PX;
                }
                _ => {
                    let refer = self.kind == CaptureKind::Reference;
                    let to = self.refer_to.as_deref().filter(|_| refer);
                    let projects = self.places.iter().filter(|_| refer);
                    for (p, name) in
                        projects.filter_map(|p| Some((p, p.about.strip_prefix("project:")?)))
                    {
                        let cur = to == Some(name);
                        row(p.label.clone(), 0, cur, false, Pick::Project(name.into()));
                    }
                    for (i, p) in self.profiles.iter().enumerate() {
                        row(
                            p.title.clone(),
                            p.depth,
                            i == self.profile_idx && to.is_none(),
                            false,
                            Pick::Profile(i),
                        );
                    }
                }
            }
        }
        if rows.is_empty() && search_input.is_none() {
            return;
        }
        let highlighted = rows.iter().position(|r| r.current).unwrap_or(0);
        let n = rows.len();
        let focus_search = search_input.is_some();
        self.menu = Some(CaptureMenu {
            rows,
            highlighted,
            second,
            search_input,
        });
        self.picks = picks;
        self.resize(Some((n, extra_px)), window, cx);
        if focus_search {
            self.note_search_input
                .update(cx, |s, cx| s.focus(window, cx));
        }
        cx.notify();
    }

    /// Re-filters the open `Add to a note` menu across every note as you type.
    fn refresh_note_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self
            .menu
            .as_ref()
            .is_some_and(|m| m.second && m.search_input.is_some())
        {
            return;
        }
        let query = self.note_search_input.read(cx).value().to_string();
        let filtered =
            notes_model::filter_notes(self.note_rows(), &query, notes_model::RECENT_NOTES);
        let mut rows = Vec::with_capacity(filtered.len());
        let mut picks = Vec::with_capacity(filtered.len());
        for n in filtered {
            let cur = self.note_to.as_ref() == Some(&n.id);
            rows.push(MenuRow {
                label: n.title,
                depth: 0,
                current: cur,
                divider_before: false,
            });
            picks.push(Pick::Note(n.id));
        }
        let n = rows.len();
        if let Some(m) = self.menu.as_mut() {
            m.rows = rows;
            m.highlighted = 0;
        }
        self.picks = picks;
        self.resize(Some((n.max(1), theme::CAPTURE_MENU_SEARCH_PX)), window, cx);
        cx.notify();
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(prev) = self.menu.take() {
            self.picks.clear();
            self.resize(None, window, cx);
            if prev.search_input.is_some() {
                self.title_input.update(cx, |s, cx| s.focus(window, cx));
            }
            cx.notify();
        }
    }

    fn pick(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pick) = self.picks.get(i).cloned() else {
            return;
        };
        self.close_menu(window, cx);
        match pick {
            Pick::Kind(k) => self.set_kind(k, window, cx),
            Pick::Profile(i) => {
                self.profile_idx = i;
                self.refer_to = None;
            }
            Pick::Project(name) => self.refer_to = Some(name),
            Pick::About(a) => self.about = a,
            Pick::Letter(a) => self.letter_to = Some(a),
            Pick::Note(id) => self.note_to = Some(id),
        }
        self.title_input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn move_highlight(&mut self, down: bool, cx: &mut Context<Self>) -> bool {
        let Some(m) = self.menu.as_mut() else {
            return false;
        };
        let n = m.rows.len();
        if n == 0 {
            return true;
        }
        m.highlighted = if down {
            (m.highlighted + 1) % n
        } else {
            (m.highlighted + n - 1) % n
        };
        cx.notify();
        true
    }

    /// The panel's size for what it holds, taller while a menu of `(menu_rows, extra_px)` is open.
    fn resize(&self, menu_info: Option<(usize, f32)>, window: &mut Window, cx: &mut Context<Self>) {
        let has_image = self.screenshot.is_some();
        let sz = match menu_info {
            Some((n, extra)) => {
                theme::capture_window_size_with_menu(self.ui_scale, has_image, n, extra)
            }
            None => theme::capture_window_size(self.ui_scale, has_image),
        };
        self.set_size(sz, window, cx);
    }

    /// Resizes the panel. A test run's cloaked window is resized without activating it, on
    /// the executor: outside GPUI's message handling, so GPUI sees the new size, and after
    /// the launch has cloaked the window at its first size.
    fn set_size(
        &self,
        size: gpui::Size<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.hwnd.filter(|_| self.offscreen) {
            Some(hwnd) => {
                let scale = window.scale_factor();
                let w = (f32::from(size.width) * scale).round() as i32;
                let h = (f32::from(size.height) * scale).round() as i32;
                cx.spawn(async move |_, _| platform::resize_without_activating(hwnd, w, h))
                    .detach();
            }
            None => window.resize(size),
        }
    }

    /// Shows the panel at its size for what it holds, with focus in the title. A test run
    /// keeps it cloaked off-screen and only resizes it.
    fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let win_sz = theme::capture_window_size(self.ui_scale, self.screenshot.is_some());
        if self.offscreen {
            // The layout follows the new size while the window stays cloaked and inactive.
            self.set_size(win_sz, window, cx);
        } else if let Some(hwnd) = self.hwnd {
            // After this update, so GPUI sees the new place and size. Its own way to bring a
            // window up would first put it where it was made.
            let (w, h) = (f32::from(win_sz.width), f32::from(win_sz.height));
            cx.spawn(async move |_, _| platform::show_capture_on_cursor_monitor(hwnd, w, h))
                .detach();
        }
        self.title_input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    /// Snip first: hides the panel and puts Inline's own snip over the screen (snip.rs). What
    /// you take goes to the clipboard, and then to the Quick note or Quick capture.
    pub fn start_snip(&mut self, from_panel: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.launch_screenclip && !snip::has_test_screen() {
            return self.start_windows_snip(from_panel, window, cx);
        }
        let mut wait_a_frame = false;
        if !self.offscreen
            && let Some(hwnd) = self.hwnd
        {
            wait_a_frame = platform::corner_of(hwnd).is_some();
            platform::hide_window(hwnd);
        }
        self.error = None;
        // The panel's own Snip is for what you're writing, so it always comes back.
        let asks = from_panel
            || cx
                .try_global::<CaptureSettings>()
                .is_some_and(|s| s.snip_note);
        let options = snip::Options {
            offer_note: !asks,
            wait_a_frame,
            to_clipboard: self.clipboard_allowed,
        };
        let (tx, rx) = async_channel::bounded(1);
        let opened = snip::open(options, move |end| {
            let _ = tx.try_send(end);
        });
        if !opened {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let end = rx.recv().await.unwrap_or(Snip::CannotSee);
            let _ = this.update_in(cx, |this, window, cx| match end {
                Snip::Taken(image, shift) => {
                    this.take_snip(image, asks || shift, from_panel, window, cx)
                }
                Snip::Left if from_panel => this.reveal(window, cx),
                Snip::Left => {}
                Snip::CannotSee => this.start_windows_snip(from_panel, window, cx),
            });
        })
        .detach();
    }

    /// A snip came through: to the Quick note when it's up, else to Quick capture when you
    /// want to write about it. It's on the clipboard already.
    fn take_snip(
        &mut self,
        image: CapturedImage,
        write: bool,
        from_panel: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let take = self.on_snip.clone().filter(|_| !from_panel);
        if take.is_some_and(|take| take(&image, cx)) {
            return;
        }
        if !write {
            return;
        }
        self.screenshot = Some(image);
        self.sync_memory_image_notice();
        self.reveal(window, cx);
    }

    /// Windows' own snip, for when Inline can't read the screen: opens it and waits for the
    /// snip to reach the clipboard (on the hotkey thread). Gives up after 30 s, or when you
    /// come back to Inline without snipping. Snipping again while one waits starts afresh, so
    /// an abandoned snip never blocks the next.
    fn start_windows_snip(
        &mut self,
        from_panel: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.snip.is_some() {
            self.stop_snip();
        }
        let Some(hotkeys) = self.hotkeys.clone() else {
            self.error = Some("Snip needs Inline running in the tray.".into());
            cx.notify();
            return;
        };
        if !self.offscreen
            && let Some(hwnd) = self.hwnd
        {
            platform::hide_window(hwnd);
        }
        let seq = platform::clipboard_sequence();
        hotkeys.snip_start(seq);
        self.snip_gen += 1;
        let id = self.snip_gen;
        self.snip = Some(SnipWait {
            id,
            seq,
            started: Instant::now(),
            left: false,
            from_panel,
        });
        self.error = None;
        if self.launch_screenclip
            && let Err(e) = platform::launch_screenclip()
        {
            self.stop_snip();
            self.error = Some(e);
            self.reveal(window, cx);
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(SNIP_POLL).await;
                let waiting = this
                    .update_in(cx, |this, window, cx| this.watch_snip(id, window, cx))
                    .unwrap_or(false);
                if !waiting {
                    break;
                }
            }
        })
        .detach();
    }

    /// One check of a running snip. Returns whether it's still waiting.
    fn watch_snip(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(wait) = self.snip.as_mut().filter(|w| w.id == id) else {
            return false;
        };
        if wait.started.elapsed() >= SNIP_TIMEOUT {
            self.stop_snip();
            return false;
        }
        if !platform::foreground_is_ours() {
            wait.left = true;
            return true;
        }
        if !wait.left {
            return true;
        }
        // You came back to Inline. A snip that landed just now still counts.
        let current = platform::clipboard_sequence();
        if current != 0 && current != wait.seq && platform::clipboard_has_image() {
            let start = wait.seq;
            self.finish_snip(start, window, cx);
        } else {
            let from_panel = wait.from_panel;
            self.stop_snip();
            if from_panel {
                self.reveal(window, cx);
            }
        }
        false
    }

    fn stop_snip(&mut self) {
        self.snip = None;
        if let Some(ref hk) = self.hotkeys {
            hk.snip_stop();
        }
    }

    /// The snip reached the clipboard: attach it and show Quick capture with focus in the
    /// title. The clipboard can still be busy for a moment, so reading retries briefly, and
    /// takes the picture that's there now: Windows puts a snip there more than once.
    pub fn finish_snip(&mut self, start: u32, window: &mut Window, cx: &mut Context<Self>) {
        if self.snip.as_ref().is_none_or(|wait| wait.seq != start) {
            return;
        }
        let from_panel = self.snip.as_ref().is_some_and(|wait| wait.from_panel);
        self.stop_snip();
        let generation = self.snip_gen;
        cx.spawn_in(window, async move |this, cx| {
            let mut image = None;
            for _ in 0..10 {
                image = cx
                    .background_executor()
                    .spawn(async { clipboard::read_pasted_image() })
                    .await;
                if image.is_some() {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if this.snip_gen != generation {
                    return;
                }
                match image {
                    Some(img) => {
                        let asks = cx
                            .try_global::<CaptureSettings>()
                            .is_some_and(|s| s.snip_note);
                        this.take_snip(img, asks || from_panel, from_panel, window, cx)
                    }
                    None => {
                        this.error = Some("The snip didn't come through. Try Snip again.".into());
                        this.reveal(window, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub fn set_on_snip(&mut self, f: SnipCallback) {
        self.on_snip = Some(f);
    }

    pub fn set_on_mark_up(&mut self, f: MarkUpCallback) {
        self.on_mark_up = Some(f);
    }

    /// Keeps the attached snip with the copied pictures and opens it in Snip & mark up.
    fn mark_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(shot), Some(open)) = (self.screenshot.as_ref(), self.on_mark_up.clone()) else {
            return;
        };
        match self.vault.keep_clip(&shot.to_vec()) {
            Ok(clip) => {
                let rel = clip
                    .path
                    .strip_prefix(self.vault.root())
                    .map(|r| r.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| clip.path.to_string_lossy().into_owned());
                self.hide(window, cx);
                open(rel, cx);
            }
            Err(e) => {
                self.error = Some(e.to_string());
                cx.notify();
            }
        }
    }

    /// Hides the panel and keeps the current draft.
    pub fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.standalone {
            window.remove_window();
            cx.quit();
            return;
        }
        if let Some(hwnd) = self.hwnd {
            platform::hide_window(hwnd);
        }
    }

    fn check_secrets(&mut self, cx: &mut Context<Self>) {
        let title = self.title_input.read(cx).value().to_string();
        let why = self.why_input.read(cx).value().to_string();
        let combined = format!("{title}\n{why}");
        if let Some(kind) = secrets::find(&combined) {
            self.error = Some(format!(
                "This looks like {kind}. Inline won't store secrets."
            ));
        } else if memory_image_conflict(self.kind, self.screenshot.is_some()) {
            self.error = Some(MEMORY_IMAGE_NOTICE.into());
        } else {
            self.error = None;
        }
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.menu.as_ref().map(|m| m.highlighted) {
            self.pick(i, window, cx);
            return;
        }
        if memory_image_conflict(self.kind, self.screenshot.is_some()) {
            self.error = Some(MEMORY_IMAGE_NOTICE.into());
            cx.notify();
            return;
        }
        let title = self.title_input.read(cx).value().trim().to_string();
        let why = self.why_input.read(cx).value().trim().to_string();
        if title.is_empty()
            && !(matches!(
                self.kind,
                CaptureKind::AddToNote | CaptureKind::SavedPicture
            ) && self.screenshot.is_some())
        {
            self.error = Some(
                match self.kind {
                    CaptureKind::Website => "Paste a website address before saving.",
                    CaptureKind::SavedPicture => "Attach or paste a picture before saving.",
                    _ => "Write a rule or note before saving.",
                }
                .into(),
            );
            cx.notify();
            return;
        }
        let combined = format!("{title}\n{why}");
        if let Some(kind) = secrets::find(&combined) {
            self.error = Some(format!(
                "This looks like {kind}. Inline won't store secrets."
            ));
            cx.notify();
            return;
        }
        let profile = self
            .profiles
            .get(self.profile_idx)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "main".to_string());
        let why_opt = (!why.is_empty()).then_some(why);
        let img_input = self
            .screenshot
            .as_ref()
            .map(|s| ImageInput::Bytes(s.to_vec()));

        let result = match self.kind {
            CaptureKind::Dislike => self.vault.add_rule(AddRule {
                profile,
                level: Level::Avoid,
                text: title.clone(),
                why: why_opt,
                user_said: Some(title),
                screenshot: img_input,
            }),
            CaptureKind::Like => self.vault.add_rule(AddRule {
                profile,
                level: Level::Prefer,
                text: title.clone(),
                why: why_opt,
                user_said: Some(title),
                screenshot: img_input,
            }),
            CaptureKind::Never => self.vault.add_rule(AddRule {
                profile,
                level: Level::Never,
                text: title.clone(),
                why: why_opt,
                user_said: Some(title),
                screenshot: img_input,
            }),
            CaptureKind::Always => self.vault.add_rule(AddRule {
                profile,
                level: Level::Always,
                text: title.clone(),
                why: why_opt,
                user_said: Some(title),
                screenshot: img_input,
            }),
            CaptureKind::Memory => self.vault.save_memory(&profile, &title, why_opt.as_deref()),
            CaptureKind::Reference => {
                let to = match &self.refer_to {
                    Some(project) => Target::Project(project.clone()),
                    None => Target::Profile(profile),
                };
                let why = why_opt.as_deref();
                self.vault.keep_reference(&to, &title, why, img_input)
            }
            CaptureKind::Website | CaptureKind::SavedPicture => {
                let website = self.kind == CaptureKind::Website;
                self.vault.save_item(inline_core::NewSaved {
                    url: website.then(|| title.clone()),
                    title: (!website).then_some(title),
                    about: self.about.clone(),
                    body: why_opt.unwrap_or_default(),
                    image: img_input,
                    share: Some(false),
                })
            }
            CaptureKind::Note | CaptureKind::Letter => {
                let letter = self.kind == CaptureKind::Letter;
                let about = if letter {
                    self.letter_to.clone()
                } else {
                    self.about.clone()
                };
                if letter && about.is_none() {
                    self.error = Some("Pick who the letter is for.".into());
                    cx.notify();
                    return;
                }
                self.vault.add_note(NewNote {
                    title: Some(title),
                    body: why_opt.unwrap_or_default(),
                    about,
                    letter,
                    share: false,
                    remind: None,
                    image: img_input,
                })
            }
            CaptureKind::AddToNote => {
                let Some(id) = self.note_to.clone() else {
                    self.error = Some("There's no note to add to yet. Save this as a Note.".into());
                    cx.notify();
                    return;
                };
                let text = match why_opt {
                    Some(w) if !title.is_empty() => format!("{title}\n\n{w}"),
                    Some(w) => w,
                    None => title,
                };
                self.vault
                    .append_note(&format!("id:{id}"), &text, img_input)
            }
        };

        match result {
            Ok(saved) => {
                // Clear draft after a successful save.
                self.title_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.why_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.screenshot = None;
                self.error = None;
                self.all_notes = None;
                if let Some(ref cb) = self.on_saved {
                    cb(saved, cx);
                }
                self.hide(window, cx);
            }
            Err(e) => {
                self.error = Some(e.to_string());
                cx.notify();
            }
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;
        if key == "escape" {
            if self.menu.is_some() {
                self.close_menu(window, cx);
            } else {
                self.hide(window, cx);
            }
        } else if key == "tab" && !mods.control && !mods.alt {
            self.close_menu(window, cx);
            self.set_kind(self.kind.next(), window, cx);
        } else if key == "enter" && mods.control {
            self.save(window, cx);
        }
    }
}

impl Focusable for CaptureWindow {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for CaptureWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = self.theme_mode.palette();
        let (word, value) = self.second();
        let shot = self.screenshot.as_ref().map(|s| s.preview());
        let weak = cx.entity().downgrade();

        div()
            .size_full()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            // An open menu takes the arrows and Enter before the title field does.
            .capture_action(cx.listener(|this, _: &input::MoveUp, _, cx| {
                if this.move_highlight(false, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &input::MoveDown, _, cx| {
                if this.move_highlight(true, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &input::Enter, window, cx| {
                if let Some(i) = this.menu.as_ref().map(|m| m.highlighted) {
                    cx.stop_propagation();
                    this.pick(i, window, cx);
                }
            }))
            .child(
                CapturePanelView::new(
                    pal,
                    self.title_input.clone(),
                    self.why_input.clone(),
                    self.kind,
                    (word.into(), value.into()),
                )
                .menu(self.menu.clone(), self.anchors.clone())
                .on_pick(Rc::new(
                    move |i: &usize, window: &mut Window, cx: &mut App| {
                        let i = *i;
                        let _ = weak.update(cx, |this, cx| this.pick(i, window, cx));
                    },
                ))
                .on_dismiss(cx.listener(|this, _, window, cx| this.close_menu(window, cx)))
                .screenshot(shot)
                .error(self.error.clone())
                .on_cycle_kind(cx.listener(|this, _, window, cx| {
                    this.open_menu(false, window, cx);
                }))
                .on_cycle_profile(cx.listener(|this, _, window, cx| {
                    this.open_menu(true, window, cx);
                }))
                .on_clear_screenshot(cx.listener(|this, _, window, cx| {
                    this.screenshot = None;
                    this.sync_memory_image_notice();
                    this.resize(None, window, cx);
                    cx.notify();
                }))
                .on_snip(cx.listener(|this, _, window, cx| this.start_snip(true, window, cx)))
                .on_mark_up_if(
                    self.on_mark_up.is_some(),
                    cx.listener(|this, _, window, cx| this.mark_up(window, cx)),
                )
                .on_save(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_rejects_attached_images_while_other_kinds_keep_them() {
        assert!(memory_image_conflict(CaptureKind::Memory, true));
        assert!(!memory_image_conflict(CaptureKind::Memory, false));
        for kind in CaptureKind::ALL {
            if kind != CaptureKind::Memory {
                assert!(!memory_image_conflict(kind, true));
            }
        }
    }
}
