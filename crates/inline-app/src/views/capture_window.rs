//! Quick Capture floating window.
//! Pre-warmed at startup (`show: false`) and shown/hidden via Win32 for < 5 ms hotkey latency.

use std::rc::Rc;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Styled, Subscription, Window, div,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::{AddRule, ImageInput, Level, Saved, Vault, secrets};

use crate::clipboard::{CapturedImage, ClipboardTracker};
use crate::components::{CaptureKind, CapturePanelView, SwitcherEntry, sync_component_theme};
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
        }
    }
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

        let win_sz = theme::capture_window_size(self.ui_scale, self.screenshot.is_some());
        let scale = window.scale_factor();
        let pw = (f32::from(win_sz.width) * scale).round() as i32;
        let ph = (f32::from(win_sz.height) * scale).round() as i32;

        if let Some(hwnd) = self.hwnd {
            platform::show_capture_on_cursor_monitor(hwnd, pw, ph);
        }
        window.activate_window();
        self.title_input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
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
                .on_save(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
    }
}
