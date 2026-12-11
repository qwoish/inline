//! Quick Capture floating window.
//! Pre-warmed at startup (`show: false`) and shown/hidden via Win32 for < 5 ms hotkey latency.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Styled, Subscription, Window, div,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::{AddRule, ImageInput, Level, Saved, Vault, secrets};

use crate::clipboard::{self, CapturedImage, ClipboardTracker};
use crate::components::{CaptureKind, CapturePanelView, SwitcherEntry, sync_component_theme};
use crate::hotkey_tray::HotkeyTrayHandle;
use crate::model::{PageModel, suggest_profile};
use crate::platform;
use crate::theme::{self, ThemeMode};

pub type SavedCallback = Rc<dyn Fn(Saved, &mut App) + 'static>;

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
        }
    }
}

/// How long a snip may take before Inline stops waiting for it.
const SNIP_TIMEOUT: Duration = Duration::from_secs(30);
/// How often a running snip checks whether you came back to Inline.
const SNIP_POLL: Duration = Duration::from_millis(250);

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
    error: Option<String>,
    theme_mode: ThemeMode,
    ui_scale: f32,
    hwnd: Option<isize>,
    standalone: bool,
    offscreen: bool,
    hotkeys: Option<Rc<HotkeyTrayHandle>>,
    launch_screenclip: bool,
    snip: Option<SnipWait>,
    snip_gen: u64,
    on_saved: Option<SavedCallback>,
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

        let profiles = PageModel::load(&vault, "main").switcher;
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

        if init.standalone {
            title_input.update(cx, |s, cx| s.focus(window, cx));
        }

        let hwnd = platform::hwnd_of(window);
        let focus_handle = cx.focus_handle();
        if init.start_snip {
            cx.defer_in(window, |this: &mut Self, window, cx| {
                this.start_snip(false, window, cx)
            });
        }

        Self {
            vault,
            clipboard,
            title_input,
            why_input,
            screenshot: init.initial_image,
            kind: CaptureKind::Dislike,
            profiles,
            profile_idx,
            error: None,
            theme_mode,
            ui_scale,
            hwnd,
            standalone: init.standalone,
            offscreen: init.offscreen,
            hotkeys: init.hotkeys,
            launch_screenclip: init.launch_screenclip,
            snip: None,
            snip_gen: 0,
            on_saved,
            focus_handle,
            _subs: vec![sub_title, sub_why],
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
        cx.notify();
    }

    /// Opens the pre-warmed Capture window on the monitor under the cursor, attaching any
    /// clipboard image from the last 30 s and choosing a profile (the current profile when
    /// opened via `Ctrl+N` inside Inline, or suggested from the foreground app when opened
    /// from the tray).
    pub fn show_capture(
        &mut self,
        preferred_profile: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fg_app = if preferred_profile.is_none() {
            platform::foreground_app_stem()
        } else {
            None
        };
        self.profiles = PageModel::load(&self.vault, "main").switcher;
        if self.screenshot.is_none()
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

        self.reveal(window, cx);
    }

    /// Shows the panel at its size for what it holds, with focus in the title. A test run
    /// keeps it cloaked off-screen and only resizes it.
    fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let win_sz = theme::capture_window_size(self.ui_scale, self.screenshot.is_some());
        let scale = window.scale_factor();
        let pw = (f32::from(win_sz.width) * scale).round() as i32;
        let ph = (f32::from(win_sz.height) * scale).round() as i32;

        if self.offscreen {
            // GPUI's own resize, so the layout follows while the window stays cloaked.
            window.resize(win_sz);
        } else if let Some(hwnd) = self.hwnd {
            platform::show_capture_on_cursor_monitor(hwnd, pw, ph);
        }
        if !self.offscreen {
            window.activate_window();
        }
        self.title_input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    /// Snip first: hides the panel, opens Windows' snip overlay and waits for the snip to
    /// reach the clipboard (on the hotkey thread). Quick capture then opens with it attached.
    /// Gives up after 30 s, or when you come back to Inline without snipping. Snipping again
    /// while one waits starts afresh, so an abandoned snip never blocks the next.
    pub fn start_snip(&mut self, from_panel: bool, window: &mut Window, cx: &mut Context<Self>) {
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
        if platform::clipboard_sequence() != wait.seq && platform::clipboard_has_image() {
            self.finish_snip(window, cx);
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
    /// title. The clipboard can still be busy for a moment, so reading retries briefly.
    pub fn finish_snip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.snip.take().is_none() {
            return;
        }
        if let Some(ref hk) = self.hotkeys {
            hk.snip_stop();
        }
        let seq = platform::clipboard_sequence();
        cx.spawn_in(window, async move |this, cx| {
            let mut image = None;
            for _ in 0..10 {
                image = clipboard::read_snip(seq);
                if image.is_some() {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                match image {
                    Some(img) => this.screenshot = Some(img),
                    None => {
                        this.error = Some("The snip didn't come through. Try Snip again.".into());
                    }
                }
                this.reveal(window, cx);
            });
        })
        .detach();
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
        } else {
            self.error = None;
        }
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title_input.read(cx).value().trim().to_string();
        let why = self.why_input.read(cx).value().trim().to_string();
        if title.is_empty() {
            self.error = Some("Write a rule or note before saving.".into());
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
            .map(|s| ImageInput::Bytes(s.png_bytes.clone()));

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
            CaptureKind::Reference => self.vault.save_reference(
                &profile,
                &title,
                why_opt.as_deref(),
                why_opt.as_deref(),
                img_input,
                None,
            ),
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
            self.hide(window, cx);
        } else if key == "tab" && !mods.control && !mods.alt {
            self.kind = self.kind.next();
            cx.notify();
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
        let profile_title = self
            .profiles
            .get(self.profile_idx)
            .map(|p| p.title.clone())
            .unwrap_or_else(|| "Main".to_string());
        let shot_path = self.screenshot.as_ref().map(|s| s.preview_path.clone());

        div()
            .size_full()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .child(
                CapturePanelView::new(
                    pal,
                    self.title_input.clone(),
                    self.why_input.clone(),
                    self.kind,
                    profile_title,
                )
                .screenshot(shot_path)
                .error(self.error.clone())
                .on_cycle_kind(cx.listener(|this, _, _, cx| {
                    this.kind = this.kind.next();
                    cx.notify();
                }))
                .on_cycle_profile(cx.listener(|this, _, _, cx| {
                    if !this.profiles.is_empty() {
                        this.profile_idx = (this.profile_idx + 1) % this.profiles.len();
                        cx.notify();
                    }
                }))
                .on_clear_screenshot(cx.listener(|this, _, _, cx| {
                    this.screenshot = None;
                    cx.notify();
                }))
                .on_snip(cx.listener(|this, _, window, cx| this.start_snip(true, window, cx)))
                .on_save(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
    }
}
