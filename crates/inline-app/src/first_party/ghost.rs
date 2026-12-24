//! The Ghost: a picture you see through, or a script that scrolls by itself, floating over
//! every other app. What it remembers is in inline-core's `ghost.rs`; this has its page and
//! the window that floats.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, Global, InteractiveElement, IntoElement,
    ParentElement, PathPromptOptions, Pixels, Render, ScrollHandle, SharedString, Styled,
    Subscription, TitlebarOptions, WeakEntity, Window, WindowBackgroundAppearance, WindowBounds,
    WindowHandle, WindowKind, WindowOptions, div, point,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::{GhostChoices, GhostKind, GhostSlider, LINES, Vault};
use inline_ui::plugin::{Plugin, PluginContext, PluginInfo, Top, background, contain, listener};

use super::clipboard_view::VaultGeneration;
use super::{Keys, allowed, say};
use crate::components::ghost::{GhostEvent, GhostHandler, GhostPage, GhostPane, GhostPicture};
use crate::components::{Button, ButtonKind, Segmented};
use crate::platform;
use crate::theme::{self, ThemeMode};

pub const ID: &str = "ghost";

/// How often it looks at the mouse and its place while it floats, and moves a script that
/// scrolls.
const LOOK: Duration = Duration::from_millis(60);
const SCROLL: Duration = Duration::from_millis(16);
/// Its keys stay this long after the mouse left it.
const STAYS: Duration = Duration::from_millis(500);
/// How long nothing changes before the choices or the script are written down.
const SAVE_AFTER: Duration = Duration::from_millis(700);
/// How many copied pictures the page offers.
const COPIED: usize = 16;
/// What one step of the wheel changes the picture's size by.
const WHEEL: f32 = 0.02;

/// The running plugin, for its hotkey.
struct Here(WeakEntity<GhostPlugin>);

impl Global for Here {}

fn with(cx: &mut App, f: impl FnOnce(&mut GhostPlugin, &mut Context<GhostPlugin>)) {
    let Some(here) = cx.try_global::<Here>().map(|h| h.0.clone()) else {
        return;
    };
    let _ = here.update(cx, |this, cx| {
        let _ = contain(ID, || f(this, cx));
    });
}

/// Its hotkey was pressed: it comes, or goes. `false` when there's nothing to show yet.
pub fn hotkey(cx: &mut App) -> bool {
    let mut has = true;
    with(cx, |this, cx| {
        has = this.showing || this.has_something();
        if has {
            this.flip(cx);
        }
    });
    has
}

/// It was turned off, or Inline is quitting.
pub fn put_away(cx: &mut App) {
    with(cx, |this, cx| {
        this.save_all(cx);
        this.showing = false;
        cx.notify();
    });
}

pub struct GhostPlugin {
    vault: Option<Vault>,
    /// The vault as it was when the script was last read.
    script_at: Option<u64>,
    file: PathBuf,
    choices: GhostChoices,
    /// The choices as they're written down.
    saved: GhostChoices,
    picture: Option<GhostPicture>,
    trouble: Option<String>,
    script: Option<Entity<InputState>>,
    text: SharedString,
    saved_text: SharedString,
    /// Pictures copied lately, whole and small.
    copied: Vec<(PathBuf, PathBuf)>,
    read_at: Option<u64>,

    showing: bool,
    window: Option<(WindowHandle<Floating>, isize)>,
    opening: bool,
    looping: bool,
    placed: Option<((f32, f32), bool)>,
    /// Whether the window is out of recordings now.
    out: Option<bool>,
    pointed: bool,
    left: Option<Instant>,
    playing: bool,
    moved_at: Instant,
    /// Where the script is, finer than a pixel.
    offset: f32,
    scroll: ScrollHandle,
    saving: bool,
    rem: Pixels,
}

impl Plugin for GhostPlugin {
    fn info() -> PluginInfo {
        PluginInfo {
            id: ID,
            name: "Ghost",
            about: "A see-through picture or a scrolling script, over everything you do.",
        }
    }

    fn new(ctx: PluginContext, cx: &mut Context<Self>) -> Self {
        let here = cx.weak_entity();
        cx.set_global(Here(here));
        let file = ctx.cache.join("ghost.json");
        let choices = GhostChoices::read(&file);
        let mut this = Self {
            vault: Vault::open(&ctx.vault).ok(),
            file,
            saved: choices.clone(),
            picture: None,
            trouble: None,
            script: None,
            saved_text: SharedString::default(),
            text: SharedString::default(),
            script_at: None,
            copied: Vec::new(),
            read_at: None,
            showing: false,
            window: None,
            opening: false,
            looping: false,
            placed: None,
            out: None,
            pointed: false,
            left: None,
            playing: false,
            moved_at: Instant::now(),
            offset: 0.0,
            scroll: ScrollHandle::new(),
            saving: false,
            rem: theme::rem_size_for_scale(1.0),
            choices,
        };
        this.look_at_picture();
        this.read_script(cx);
        this
    }

    fn wide() -> bool {
        true
    }

    fn top(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Top {
        let pick = listener(cx, |this: &mut Self, i: &usize, _, cx| {
            this.choices.kind = match i {
                0 => GhostKind::Picture,
                _ => GhostKind::Script,
            };
            this.changed(cx);
        });
        let which = Segmented::new(
            "ghost-which",
            vec!["Picture".into(), "Script".into()],
            usize::from(self.choices.kind == GhostKind::Script),
            theme::palette(cx),
        )
        .keyboard()
        .on_select(pick);
        Top {
            beside: None,
            end: Some(which.into_any_element()),
        }
    }

    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.rem = window.rem_size();
        self.read_copied(cx);
        self.read_script(cx);
        if let Some(input) = &self.script
            && self.text == self.saved_text
            && input.read(cx).value() != self.text
        {
            let now = self.text.clone();
            input.update(cx, |input, cx| input.set_value(now, window, cx));
        }
        if self.script.is_none() {
            let was = self.text.clone();
            let made = cx.new(|cx| {
                InputState::new(window, cx)
                    .multi_line(true)
                    .placeholder(SharedString::from("Write or paste what you want to say."))
                    .default_value(was)
            });
            cx.subscribe(&made, |this: &mut Self, input, ev, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.text = SharedString::from(input.read(cx).value().to_string());
                    this.changed(cx);
                }
            })
            .detach();
            self.script = Some(made);
        }
        GhostPage {
            palette: theme::palette(cx),
            choices: self.choices.clone(),
            picture: self.picture.clone(),
            trouble: self.trouble.clone(),
            script: self.script.clone(),
            has_script: !self.text.trim().is_empty(),
            copied: self.copied.clone(),
            showing: self.showing,
            hotkey: cx.try_global::<Keys>().and_then(|k| k.ghost.clone()),
            width_px: theme::layout_width(window) - 2.0 * theme::PAGE_EDGE_PX,
            on: self.handler(cx),
        }
        .into_any_element()
    }

    fn dropped(&mut self, files: &[PathBuf], cx: &mut Context<Self>) -> bool {
        if let Some(f) = files.first() {
            self.pick(f.clone(), cx);
        }
        true
    }

    fn unsaved(&self, _cx: &App) -> Option<String> {
        // It's written a moment after you stop typing, and once more when Inline quits.
        None
    }

    fn live(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.rem = window.rem_size();
        self.showing.then(|| {
            div()
                .id("ghost-live")
                .child(
                    Button::new("ghost-live-away", "Put the Ghost away", theme::palette(cx))
                        .kind(ButtonKind::Quiet)
                        .on_click(listener(cx, |this, _, _, cx| this.flip(cx))),
                )
                .into_any_element()
        })
    }
}

impl GhostPlugin {
    fn handler(&self, cx: &Context<Self>) -> GhostHandler {
        Rc::new(listener(cx, |this, e: &GhostEvent, w, cx| {
            this.does(e, w, cx)
        }))
    }

    /// Reads the size of the picture that's picked, and says when it can't be shown.
    fn look_at_picture(&mut self) {
        self.trouble = None;
        self.picture = self.choices.picture.clone().and_then(|p| {
            let size = image::ImageReader::open(&p)
                .and_then(|r| r.with_guessed_format())
                .ok()
                .and_then(|r| r.into_dimensions().ok());
            if size.is_none() {
                self.trouble = Some(match p.exists() {
                    true => "Inline can't show that kind of file.".into(),
                    false => "The picture you had here isn't there any more.".into(),
                });
            }
            size.map(|s| (p, s))
        });
    }

    fn read_copied(&mut self, cx: &mut Context<Self>) {
        let now = cx
            .try_global::<VaultGeneration>()
            .copied()
            .unwrap_or_default()
            .0;
        if self.read_at == Some(now) {
            return;
        }
        self.read_at = Some(now);
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let work = move || {
            let tiles = crate::thumbs::ThumbCache::default().tiles();
            let all: Vec<PathBuf> = (vault.clips().into_iter().take(COPIED))
                .map(|c| c.path)
                .collect();
            let small = tiles.ensure_all(&all);
            (all.into_iter())
                .map(|p| {
                    let small = small.get(&p).unwrap_or(&p).clone();
                    (p, small)
                })
                .collect::<Vec<_>>()
        };
        background(cx, work, |this, copied, cx| {
            if this.copied != copied {
                this.copied = copied;
                cx.notify();
            }
        });
    }

    fn does(&mut self, e: &GhostEvent, window: &mut Window, cx: &mut Context<Self>) {
        match e {
            GhostEvent::Flip => self.flip(cx),
            GhostEvent::Choose => self.choose(window, cx),
            GhostEvent::Pick(p) => self.pick(p.clone(), cx),
            GhostEvent::Slide(s, at, _) => self.choices.slide(*s, *at),
            GhostEvent::Through => self.choices.through = !self.choices.through,
            GhostEvent::LeftOut => self.choices.left_out = !self.choices.left_out,
            GhostEvent::Play => self.play(!self.playing),
            GhostEvent::Again => {
                self.scroll_to(0.0);
            }
            GhostEvent::Drag => {
                if let Some((_, hwnd)) = self.window {
                    platform::drag_window(hwnd);
                }
            }
            GhostEvent::Wheel(by) => {
                let at = self.choices.at(GhostSlider::Size);
                self.choices.slide(GhostSlider::Size, at + by * WHEEL);
            }
        }
        self.changed(cx);
    }

    fn play(&mut self, on: bool) {
        self.playing = on;
        self.moved_at = Instant::now();
        self.offset = -f32::from(self.scroll.offset().y);
    }

    fn scroll_to(&mut self, y: f32) {
        self.offset = y;
        self.scroll
            .set_offset(point(Pixels::ZERO, Pixels::from(-y)));
    }

    fn pick(&mut self, picture: PathBuf, cx: &mut Context<Self>) {
        self.choices.kind = GhostKind::Picture;
        self.choices.picture = Some(picture);
        self.look_at_picture();
        self.changed(cx);
    }

    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !allowed(cx).file_picker {
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(files))) = picked.await
                && let Some(f) = files.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| {
                    let _ = contain(ID, || this.pick(f, cx));
                });
            }
        })
        .detach();
    }

    /// Something's another way now: it's shown, and written down once you've stopped.
    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if std::mem::replace(&mut self.saving, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                this.save_all(cx);
            });
        })
        .detach();
    }

    fn save_all(&mut self, cx: &mut Context<Self>) {
        if self.choices != self.saved {
            // Only this PC's choices: without them it starts as it came.
            let _ = self.choices.save(&self.file);
            self.saved = self.choices.clone();
        }
        if self.text != self.saved_text {
            let saved = match &self.vault {
                Some(v) => v.save_ghost_script(&self.text).map_err(|e| e.to_string()),
                None => Err("Inline couldn't open its folder, so your script isn't saved.".into()),
            };
            match saved {
                Ok(()) => self.saved_text = self.text.clone(),
                Err(e) => say(e, None, cx),
            }
        }
    }

    /// Reads the script again when something in the vault changed: another program may have
    /// written it. What you typed and isn't saved yet stays.
    fn read_script(&mut self, cx: &mut Context<Self>) {
        let now = (cx.try_global::<VaultGeneration>().copied())
            .unwrap_or_default()
            .0;
        if self.script_at.replace(now) == Some(now) || self.text != self.saved_text {
            return;
        }
        if let Some(Ok(text)) = self.vault.as_ref().map(Vault::ghost_script) {
            self.text = text.into();
            self.saved_text = self.text.clone();
        }
    }

    // ---- What floats -------------------------------------------------------------------------

    fn has_something(&self) -> bool {
        match self.choices.kind {
            GhostKind::Picture => self.picture.is_some(),
            GhostKind::Script => !self.text.trim().is_empty(),
        }
    }

    fn flip(&mut self, cx: &mut Context<Self>) {
        if self.showing {
            self.showing = false;
            self.playing = false;
            cx.notify();
            return;
        }
        self.read_script(cx);
        if !self.has_something() {
            return;
        }
        if !allowed(cx).screen {
            return;
        }
        self.showing = true;
        self.scroll_to(0.0);
        self.go_on(cx);
        cx.notify();
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.looping, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                let next = this.update(cx, |this, cx| {
                    contain(ID, || this.tend(cx)).unwrap_or(Next::Done)
                });
                match next {
                    // The window is placed outside GPUI's updates, so GPUI hears about it.
                    Ok(Next::Place(hwnd, at, size, through)) => {
                        platform::place_ghost(hwnd, at, size, through)
                    }
                    Ok(Next::Wait(_)) => {}
                    Ok(Next::Done) | Err(_) => break,
                }
                let wait = match next {
                    Ok(Next::Wait(d)) => d,
                    _ => SCROLL,
                };
                cx.background_executor().timer(wait).await;
            }
        })
        .detach();
    }

    fn tend(&mut self, cx: &mut Context<Self>) -> Next {
        let Some((window, hwnd)) = self.window else {
            if !self.showing {
                self.looping = false;
                return Next::Done;
            }
            if !std::mem::replace(&mut self.opening, true) {
                self.open(cx);
            }
            return Next::Wait(SCROLL);
        };
        if let Some(at) = platform::corner_of(hwnd) {
            let kept = match self.choices.kind {
                GhostKind::Picture => &mut self.choices.picture_at,
                GhostKind::Script => &mut self.choices.script_at,
            };
            if self.placed.is_some() && kept.replace(at) != Some(at) {
                self.changed(cx);
            }
        }
        if !self.showing {
            self.window = None;
            self.placed = None;
            self.out = None;
            self.pointed = false;
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            });
            return Next::Wait(SCROLL);
        }
        let script = self.choices.kind == GhostKind::Script;
        let through = self.choices.through && !script;
        self.follow_mouse(hwnd, through, cx);
        if self.playing {
            self.scroll_on(cx);
        }
        if self.out != Some(self.choices.left_out) {
            self.out = Some(self.choices.left_out);
            inline_record::leave_out_of_recordings(hwnd, self.choices.left_out);
        }
        let size = self.size(hwnd);
        if self.placed.replace((size, through)) == Some((size, through)) {
            return Next::Wait(if self.playing { SCROLL } else { LOOK });
        }
        let at = match script {
            true => self.choices.script_at,
            false => self.choices.picture_at,
        };
        Next::Place(hwnd, at, size, through)
    }

    fn follow_mouse(&mut self, hwnd: isize, through: bool, cx: &mut Context<Self>) {
        let was = self.pointed;
        if !through && (platform::mouse_over(hwnd) || test_pointed()) {
            self.left = None;
            self.pointed = true;
        } else if self.pointed {
            let left = *self.left.get_or_insert_with(Instant::now);
            self.pointed = !through && left.elapsed() < STAYS;
        }
        if was != self.pointed {
            cx.notify();
        }
    }

    fn scroll_on(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let seconds = (now - self.moved_at).as_secs_f32().min(0.25);
        self.moved_at = now;
        // You may have turned the wheel meanwhile: it goes on from there.
        let by = f32::from(self.rem) / theme::BASE_REM_PX;
        let shown = -f32::from(self.scroll.offset().y);
        if (shown - self.offset).abs() > 2.0 {
            self.offset = shown;
        }
        let end = f32::from(self.scroll.max_offset().height);
        let to = (self.offset + self.choices.moved(seconds) * by).min(end);
        self.scroll_to(to);
        if to >= end && end > 0.0 {
            self.playing = false;
        }
        cx.notify();
    }

    /// Its window's size, in px at 100%.
    fn size(&self, hwnd: isize) -> (f32, f32) {
        match (self.choices.kind, &self.picture) {
            (GhostKind::Picture, Some((_, size))) => {
                let room = platform::room_on_display(Some(hwnd));
                self.choices.picture_size(*size, room)
            }
            _ => {
                let by = f32::from(self.rem) / theme::BASE_REM_PX;
                let c = &self.choices;
                (c.width * by, c.line() * (LINES + 1.0) * by)
            }
        }
    }

    /// Makes the window it floats in, hidden until it's placed.
    fn open(&mut self, cx: &mut Context<Self>) {
        let plugin = cx.weak_entity();
        let rem = self.rem;
        cx.spawn(async move |this, cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::default())),
                // Without this GPUI keeps room for a resize border the window doesn't have.
                titlebar: Some(TitlebarOptions {
                    appears_transparent: false,
                    ..Default::default()
                }),
                focus: false,
                show: false,
                is_movable: false,
                is_resizable: false,
                kind: WindowKind::PopUp,
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            };
            let opened = cx.open_window(options, |window, cx| {
                window.set_rem_size(rem);
                cx.new(|cx| Floating::new(plugin, cx))
            });
            let hwnd = opened.as_ref().ok().and_then(|w| {
                w.update(cx, |_, window, _| platform::hwnd_of(window))
                    .ok()
                    .flatten()
            });
            let _ = this.update(cx, |this, cx| {
                this.opening = false;
                match (opened, hwnd) {
                    (Ok(window), Some(hwnd)) => this.window = Some((window, hwnd)),
                    _ => {
                        this.showing = false;
                        say("Windows couldn't show the Ghost.".into(), None, cx);
                    }
                }
            });
        })
        .detach();
    }
}

/// `INLINE_GHOST_POINTED`: a test run's Ghost shows its keys, wherever the mouse is.
fn test_pointed() -> bool {
    std::env::var_os("INLINE_GHOST_POINTED").is_some()
}

/// What the loop does outside GPUI's update.
enum Next {
    Wait(Duration),
    Place(isize, Option<(i32, i32)>, (f32, f32), bool),
    Done,
}

/// The window that floats.
struct Floating {
    plugin: WeakEntity<GhostPlugin>,
    _changes: Option<Subscription>,
}

impl Floating {
    fn new(plugin: WeakEntity<GhostPlugin>, cx: &mut Context<Self>) -> Self {
        let changes = plugin
            .upgrade()
            .map(|p| cx.observe(&p, |_, _, cx| cx.notify()));
        Self {
            plugin,
            _changes: changes,
        }
    }
}

impl Render for Floating {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = self.plugin.update(cx, |p, cx| {
            window.set_rem_size(p.rem);
            // Night always: it stands on whatever is on the screen.
            contain(ID, || GhostPane {
                palette: ThemeMode::Night.palette(),
                choices: p.choices.clone(),
                picture: p.picture.as_ref().map(|(f, _)| f.clone()),
                script: p.text.clone(),
                pointed: p.pointed,
                playing: p.playing,
                scroll: p.scroll.clone(),
                on: p.handler(cx),
            })
            .ok()
        });
        // It's in no page of Inline's, so it has to say which letters it's in.
        div()
            .size_full()
            .font_family(theme::SANS)
            .children(pane.ok().flatten())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn a_picture_thats_gone_is_said() {
        let mut cx = gpui::TestAppContext::single();
        let dir = tempfile::tempdir().unwrap();
        let ctx = |d: &Path| PluginContext {
            vault: d.to_path_buf(),
            data: d.join("data"),
            cache: d.join("cache"),
        };
        let c = GhostChoices {
            picture: Some(dir.path().join("no.png")),
            ..GhostChoices::default()
        };
        c.save(&dir.path().join("cache").join("ghost.json"))
            .unwrap();
        let g = cx.new(|cx| GhostPlugin::new(ctx(dir.path()), cx));
        cx.update(|cx| {
            let g = g.read(cx);
            assert!(g.picture.is_none());
            assert!(g.trouble.as_ref().unwrap().contains("isn't there"));
        });
        cx.quit();
    }
}
