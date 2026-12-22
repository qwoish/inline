//! The Recorder: records a display into your Videos folder. The recording is
//! inline-record's; this holds what you chose, the countdown, the page, and the timer that
//! stands in the screen's corner while it runs. The hotkey, the timer and the page all talk
//! to the one recorder here.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Global, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, RenderImage, Styled, Subscription, TitlebarOptions, WeakEntity,
    Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, div,
};
use inline_core::{PickedApp, Recording, RecordingChoices, new_recording, recordings, size_words};
use inline_record::{Display, Picture, Recorder, Settings, Sound};
use inline_ui::plugin::{Plugin, PluginContext, PluginInfo, background, contain, listener};

use super::{allowed, say};
use crate::components::recorder::{
    RecorderBar, RecorderEvent, RecorderHandler, RecorderLook, RecorderNow, RecorderPage, bar_size,
};
use crate::components::voice_live::RecordingPill;
use crate::platform;
use crate::theme::{self, ThemeMode};

pub const ID: &str = "recorder";

/// How often it looks at the recorder, the mouse and the clock while anything shows them.
const LOOK: Duration = Duration::from_millis(60);
/// How often it looks for a new picture while one shows, for the preview to move as the
/// screen does.
const PICTURE: Duration = Duration::from_millis(15);
/// The page is gone once it hasn't been drawn for this long: nothing is captured for it.
const GONE: Duration = Duration::from_millis(1200);
/// How often the lists of programs and displays are read again while they're open.
const LISTS: Duration = Duration::from_secs(3);
/// How long the timer says "Saved".
const SAID: Duration = Duration::from_millis(1800);
/// The bar stays this long after the mouse left it, longer with its choices open.
const STAYS: Duration = Duration::from_millis(500);
const STAYS_OPEN: Duration = Duration::from_millis(1500);

/// The key that starts and stops it from anywhere, for the page to name.
pub struct RecordKey(pub Option<String>);

impl Global for RecordKey {}

/// How many clips were made since Inline started, so Saved knows to look.
#[derive(Default)]
pub struct ClipsMade(pub u64);

impl Global for ClipsMade {}

/// The running recorder, for the hotkey and for quitting.
struct Here(WeakEntity<RecorderPlugin>);

impl Global for Here {}

fn with(cx: &mut App, f: impl FnOnce(&mut RecorderPlugin, &mut Context<RecorderPlugin>)) {
    let Some(here) = cx.try_global::<Here>().map(|h| h.0.clone()) else {
        return;
    };
    let _ = here.update(cx, |this, cx| {
        let _ = contain(ID, || f(this, cx));
    });
}

/// Its hotkey was pressed: starts, stops, or calls off the countdown.
pub fn hotkey(cx: &mut App) {
    with(cx, |this, cx| this.press(cx));
}

/// Its other hotkey: holds a recording, or goes on with it.
pub fn pause_hotkey(cx: &mut App) {
    with(cx, |this, cx| {
        if this.phase == Phase::Recording {
            this.does(&RecorderEvent::Pause, cx);
        }
    });
}

/// Finishes a recording before returning, for when Inline is about to quit.
pub fn stop_now(cx: &mut App) -> Result<(), String> {
    let mut done = Ok(());
    with(cx, |this, _| {
        let recording = matches!(this.phase, Phase::Starting | Phase::Recording);
        this.phase = Phase::Idle;
        if recording && let Some(engine) = &this.engine {
            done = engine.stop().map(|_| ()).map_err(|e| e.to_string());
        }
    });
    done
}

/// It was turned off: a recording is finished, and nothing is captured any more.
pub fn turned_off(cx: &mut App) {
    with(cx, |this, cx| {
        match this.phase {
            Phase::Recording | Phase::Starting => this.stop(cx),
            _ => this.phase = Phase::Idle,
        }
        this.seen = None;
        this.go_on(cx);
        cx.notify();
    });
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    /// Until then it counts down.
    Counting(Instant),
    Starting,
    Recording,
    Stopping,
    Saved(Instant),
}

pub struct RecorderPlugin {
    file: PathBuf,
    choices: RecordingChoices,
    engine: Option<Arc<Recorder>>,
    phase: Phase,
    /// A test run off the screen: made-up programs, and nothing is captured or kept.
    pretend: bool,
    started: Instant,

    displays: Vec<Display>,
    sounding: Vec<PickedApp>,
    on_screen: Vec<PickedApp>,
    /// When the lists were read last, and whether they're being read.
    listed: Option<Instant>,
    listing: bool,

    look: RecorderLook,
    picture: Option<Arc<Picture>>,
    /// Pictures shown before, whose place in the graphics card is still to be freed.
    old: VecDeque<Arc<RenderImage>>,
    last: Option<Recording>,

    /// When the page was drawn last.
    seen: Option<Instant>,
    watching: bool,
    ticking: bool,
    /// The main window's, which is Inline's own size setting.
    rem: Pixels,

    bar: Option<(WindowHandle<BarView>, isize)>,
    /// Where its window was put last.
    placed: Option<Placed>,
    opening_bar: bool,
    left_bar: Option<Instant>,
}

impl Plugin for RecorderPlugin {
    fn info() -> PluginInfo {
        PluginInfo {
            id: ID,
            name: "Recorder",
            about: "Records your screen, with only the sound you pick and without the apps you hide.",
        }
    }

    fn new(ctx: PluginContext, cx: &mut Context<Self>) -> Self {
        let here = Here(cx.weak_entity());
        cx.set_global(here);
        let file = ctx.data.join("recorder.toml");
        Self {
            choices: RecordingChoices::read(&file),
            file,
            engine: None,
            phase: Phase::Idle,
            pretend: pretends(cx),
            started: Instant::now(),
            displays: Vec::new(),
            sounding: Vec::new(),
            on_screen: Vec::new(),
            listed: None,
            listing: false,
            look: RecorderLook::default(),
            picture: None,
            old: VecDeque::new(),
            last: None,
            seen: None,
            watching: false,
            ticking: false,
            rem: theme::rem_size_for_scale(1.0),
            bar: None,
            placed: None,
            opening_bar: false,
            left_bar: None,
        }
    }

    fn wide() -> bool {
        true
    }

    fn page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.seen.is_none() {
            // Just opened.
            self.pretend = pretends(cx);
            self.find_last(cx);
            self.list(cx);
        }
        self.seen = Some(Instant::now());
        self.go_on(cx);
        let mut look = self.look();
        look.hotkey = cx.try_global::<RecordKey>().and_then(|k| k.0.clone());
        RecorderPage::new(theme::palette(cx), look)
            .on_event(self.handler(cx))
            .into_any_element()
    }

    fn live(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.rem = window.rem_size();
        let RecorderNow::Recording { time, .. } = self.now() else {
            return None;
        };
        Some(
            div()
                .id("recorder-live")
                .child(
                    RecordingPill::new(theme::palette(cx), time)
                        .on_stop(listener(cx, |this, _, _, cx| this.stop(cx))),
                )
                .into_any_element(),
        )
    }
}

impl RecorderPlugin {
    fn handler(&self, cx: &Context<Self>) -> RecorderHandler {
        Rc::new(listener(cx, |this, e: &RecorderEvent, _, cx| {
            this.does(e, cx)
        }))
    }

    /// The display that's recorded: the chosen one, or the main one if it's gone.
    fn display(&self) -> Option<&Display> {
        self.displays
            .iter()
            .find(|d| d.id == self.choices.display)
            .or_else(|| self.displays.iter().find(|d| d.main))
    }

    fn now(&self) -> RecorderNow {
        match self.phase {
            Phase::Idle => RecorderNow::Ready,
            Phase::Counting(until) => {
                let left = until.saturating_duration_since(Instant::now());
                RecorderNow::Counting(left.as_millis().div_ceil(1000).max(1) as u64)
            }
            Phase::Starting => RecorderNow::Starting,
            Phase::Recording => {
                let engine = self.engine.as_ref();
                let length = match engine {
                    Some(e) => e.length().unwrap_or_default(),
                    None => self.started.elapsed(),
                };
                RecorderNow::Recording {
                    time: time_words(length),
                    paused: engine.is_some_and(|e| e.paused()),
                }
            }
            Phase::Stopping => RecorderNow::Stopping,
            Phase::Saved(_) => RecorderNow::Saved,
        }
    }

    /// Everything there is to show, as it is now.
    fn look(&self) -> RecorderLook {
        RecorderLook {
            choices: self.choices.clone(),
            displays: self
                .displays
                .iter()
                .map(|d| (d.id.clone(), d.number))
                .collect(),
            display: self.display().map(|d| d.id.clone()).unwrap_or_default(),
            sounding: together(&self.choices.sound_from, &self.sounding),
            on_screen: together(&self.choices.hidden, &self.on_screen),
            now: self.now(),
            last: self
                .last
                .as_ref()
                .map(|r| (r.name.clone(), size_words(r.bytes))),
            ..self.look.clone()
        }
    }

    fn settings(&self) -> Settings {
        let c = &self.choices;
        let exes = |all: &[PickedApp]| all.iter().map(|a| a.exe.clone()).collect::<Vec<_>>();
        Settings {
            display: self
                .display()
                .map_or_else(|| c.display.clone(), |d| d.id.clone()),
            fps: c.fps,
            sound: match (c.everything, c.sound_from.is_empty()) {
                (true, _) => Sound::Everything,
                (false, true) => Sound::Nothing,
                (false, false) => Sound::Apps(exes(&c.sound_from)),
            },
            microphone: c.microphone,
            hidden: exes(&c.hidden),
        }
    }

    /// The recorder, made when it's first needed.
    fn engine(&mut self) -> Option<Arc<Recorder>> {
        if self.pretend {
            return None;
        }
        if self.engine.is_none() {
            self.engine = Some(Arc::new(Recorder::new(self.settings())));
        }
        self.engine.clone()
    }

    fn does(&mut self, e: &RecorderEvent, cx: &mut Context<Self>) {
        let mut chosen = true;
        match e {
            RecorderEvent::Display(id) => self.choices.display = id.clone(),
            RecorderEvent::Rate(n) => self.choices.fps = *n,
            RecorderEvent::Countdown(n) => self.choices.countdown = *n,
            RecorderEvent::Everything => self.choices.flip_everything(),
            RecorderEvent::SoundFrom(a) => self.choices.flip_sound(a),
            RecorderEvent::Microphone => self.choices.microphone = !self.choices.microphone,
            RecorderEvent::Hide(a) => self.choices.flip_hidden(a),
            _ => chosen = false,
        }
        if chosen {
            self.chosen(cx);
        }
        match e {
            RecorderEvent::Open(part) => {
                self.look.open = (self.look.open != Some(*part)).then_some(*part);
                self.list(cx);
            }
            RecorderEvent::Start => self.press(cx),
            RecorderEvent::Stop => self.stop(cx),
            RecorderEvent::Pause => {
                if let Some(e) = &self.engine {
                    e.pause(!e.paused());
                }
            }
            RecorderEvent::Choices => {
                self.look.choosing = !self.look.choosing;
                self.look.more = false;
                self.list(cx);
            }
            RecorderEvent::MoreApps => self.look.more = true,
            RecorderEvent::PlayLast | RecorderEvent::CopyLast | RecorderEvent::ShowLast => {
                self.with_last(e, cx)
            }
            _ => {}
        }
        cx.notify();
    }

    /// A choice changed: the recorder follows at once, and it's kept for next time.
    fn chosen(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = &self.engine {
            e.set(self.settings());
        }
        let (file, choices) = (self.file.clone(), self.choices.clone());
        background(
            cx,
            move || choices.write(&file),
            |_, done, cx| {
                if let Err(e) = done {
                    say(format!("That choice won't be remembered: {e}"), None, cx);
                }
            },
        );
    }

    fn with_last(&mut self, e: &RecorderEvent, cx: &mut Context<Self>) {
        let Some(path) = self.last.as_ref().map(|r| r.path.clone()) else {
            return;
        };
        let may = allowed(cx);
        match e {
            RecorderEvent::CopyLast => copy_clip(path, cx),
            RecorderEvent::PlayLast => {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                super::open_place(format!("recording:{name}"), cx);
            }
            _ if !may.file_picker => {}
            _ => tell(platform::select_in_explorer(&path), cx),
        }
    }

    // ---- Starting and stopping ---------------------------------------------------------------

    /// The hotkey or the Start button.
    fn press(&mut self, cx: &mut Context<Self>) {
        match self.phase {
            Phase::Idle | Phase::Saved(_) => {
                self.pretend = pretends(cx);
                self.displays = displays(self.pretend);
                match self.choices.countdown {
                    0 => self.start(cx),
                    n => {
                        let until = Instant::now() + Duration::from_secs(n.into());
                        self.phase = Phase::Counting(until);
                    }
                }
            }
            Phase::Counting(_) => self.phase = Phase::Idle,
            Phase::Recording => self.stop(cx),
            Phase::Starting | Phase::Stopping => {}
        }
        self.go_on(cx);
        cx.notify();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.phase = Phase::Starting;
        self.look.choosing = false;
        self.look.pointed = false;
        let Some(engine) = self.engine() else {
            self.phase = Phase::Recording;
            self.started = Instant::now();
            return;
        };
        engine.set(self.settings());
        background(
            cx,
            move || {
                let file = new_recording(&platform::recordings_folder(), &file_time())
                    .map_err(|e| e.to_string())?;
                engine.start(&file).map_err(|e| {
                    // The start of a video that never came.
                    let _ = std::fs::remove_file(&file);
                    e.to_string()
                })
            },
            |this, done, cx| {
                // Stopped or turned off meanwhile: that comes first.
                if this.phase == Phase::Starting {
                    match done {
                        Ok(()) => this.phase = Phase::Recording,
                        Err(e) => {
                            this.phase = Phase::Idle;
                            say(format!("Couldn't start recording: {e}"), None, cx);
                        }
                    }
                }
                this.go_on(cx);
                cx.notify();
            },
        );
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.phase, Phase::Recording | Phase::Starting) {
            return;
        }
        self.look.choosing = false;
        let Some(engine) = self.engine.clone() else {
            self.phase = Phase::Saved(Instant::now());
            return;
        };
        self.phase = Phase::Stopping;
        background(
            cx,
            move || engine.stop(),
            |this, done, cx| {
                match done {
                    Ok(file) => this.saved(file, cx),
                    Err(e) => {
                        this.phase = Phase::Idle;
                        say(format!("The recording wasn't saved: {e}"), None, cx);
                    }
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    fn saved(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        self.phase = Phase::Saved(Instant::now());
        self.last = Recording::of(&file);
        cx.default_global::<ClipsMade>().0 += 1;
        cx.refresh_windows();
        self.go_on(cx);
    }

    fn find_last(&mut self, cx: &mut Context<Self>) {
        if self.pretend {
            return;
        }
        background(
            cx,
            || {
                recordings(&platform::recordings_folder())
                    .into_iter()
                    .next()
            },
            |this, last, cx| {
                this.last = last;
                cx.notify();
            },
        );
    }

    /// Reads which displays there are, and which programs have a window or sound.
    fn list(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.listing, true) {
            return;
        }
        let pretend = self.pretend;
        background(
            cx,
            move || (displays(pretend), programs(pretend)),
            |this, (displays, (sounding, on_screen)), cx| {
                this.listing = false;
                this.listed = Some(Instant::now());
                let same = this.displays == displays
                    && this.sounding == sounding
                    && this.on_screen == on_screen;
                if !same {
                    this.displays = displays;
                    this.sounding = sounding;
                    this.on_screen = on_screen;
                    cx.notify();
                }
            },
        );
    }

    // ---- While it runs -----------------------------------------------------------------------

    /// Looks after the picture, the clock and the timer for as long as one of them shows.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.ticking, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let mut looked = Instant::now() - LOOK;
            loop {
                let pictures = this.update(cx, |this, cx| {
                    if this.watching && looked.elapsed() < LOOK {
                        let _ = contain(ID, || this.next_picture(cx));
                    }
                    this.watching
                });
                if looked.elapsed() < LOOK && pictures.is_ok() {
                    let wait = if pictures.unwrap_or_default() {
                        PICTURE
                    } else {
                        LOOK
                    };
                    cx.background_executor().timer(wait).await;
                    continue;
                }
                looked = Instant::now();
                let next = this.update(cx, |this, cx| {
                    contain(ID, || this.tick(cx)).unwrap_or_default()
                });
                // The window is placed outside GPUI's updates, so GPUI hears of it.
                match next {
                    Ok(Next::Place(hwnd, (at, size))) => platform::show_in_corner(hwnd, at, size),
                    Ok(Next::Wait) => {}
                    Ok(Next::Done) | Err(_) => break,
                }
            }
        })
        .detach();
    }

    fn tick(&mut self, cx: &mut Context<Self>) -> Next {
        let before = self.look();
        let now = Instant::now();
        match self.phase {
            Phase::Counting(until) if now >= until => self.start(cx),
            Phase::Saved(at) if at.elapsed() >= SAID => self.phase = Phase::Idle,
            _ => {}
        }
        if self.phase == Phase::Recording
            && let Some((why, file)) = self.engine.as_ref().and_then(|e| e.broke())
        {
            self.phase = Phase::Idle;
            let mut said = format!("The recording stopped by itself: {why}");
            if let Some(file) = file {
                self.last = Recording::of(&file);
                cx.default_global::<ClipsMade>().0 += 1;
                said.push_str(" What was recorded until then is saved.");
            }
            say(said, None, cx);
        }

        // The page: its picture, for as long as somebody's looking.
        let shown = self.seen.is_some_and(|t| t.elapsed() < GONE);
        if !shown {
            self.seen = None;
        }
        if shown != self.watching {
            self.watching = shown;
            if let Some(e) = self.engine() {
                e.watch(shown);
            }
        }
        if shown {
            self.take_picture(cx);
        }
        let listing = self.look.choosing || (shown && self.look.open.is_some());
        if listing && self.listed.is_none_or(|t| t.elapsed() >= LISTS) {
            self.list(cx);
        }

        let next = self.tend_bar(cx);
        let after = self.look();
        let new_picture = match (&before.picture, &after.picture) {
            (Some(a), Some(b)) => !Arc::ptr_eq(&a.0, &b.0),
            (a, b) => a.is_some() != b.is_some(),
        };
        if new_picture
            || before.now != after.now
            || before.pointed != after.pointed
            || before.choosing != after.choosing
            || before.no_picture != after.no_picture
        {
            cx.notify();
        }
        let idle = !shown && self.phase == Phase::Idle;
        if idle && self.bar.is_none() {
            self.ticking = false;
            self.free_pictures(0, cx);
            // The graphics card's memory goes with it.
            self.engine = None;
            return Next::Done;
        }
        next
    }

    fn next_picture(&mut self, cx: &mut Context<Self>) {
        let was = self.look.picture.as_ref().map(|p| p.0.clone());
        self.take_picture(cx);
        let now = self.look.picture.as_ref().map(|p| &p.0);
        if was.as_ref().map(Arc::as_ptr) != now.map(Arc::as_ptr) {
            cx.notify();
        }
    }

    fn take_picture(&mut self, cx: &mut Context<Self>) {
        let Some(engine) = self.engine.clone() else {
            if self.look.picture.is_none() {
                self.look.picture = pretend_picture();
            }
            return;
        };
        self.look.no_picture = engine
            .no_picture()
            .map(|e| format!("The screen can't be shown: {e}"));
        let Some(new) = engine.picture() else {
            return;
        };
        if self.picture.as_ref().is_some_and(|p| Arc::ptr_eq(p, &new)) {
            return;
        }
        let size = (new.width, new.height);
        if let Some(image) = image::RgbaImage::from_raw(size.0, size.1, new.bgra.clone()) {
            let image = Arc::new(RenderImage::new(vec![image::Frame::new(image)]));
            if let Some((was, _)) = self.look.picture.replace((image, size)) {
                self.old.push_back(was);
            }
        }
        self.picture = Some(new);
        // The one before may still be on the window.
        self.free_pictures(2, cx);
    }

    fn free_pictures(&mut self, keep: usize, cx: &mut Context<Self>) {
        while self.old.len() > keep {
            if let Some(image) = self.old.pop_front() {
                cx.drop_image(image, None);
            }
        }
    }

    // ---- The timer in the corner -------------------------------------------------------------

    fn tend_bar(&mut self, cx: &mut Context<Self>) -> Next {
        if self.pretend {
            return Next::Wait;
        }
        let Some((window, hwnd)) = self.bar else {
            if self.phase != Phase::Idle && !std::mem::replace(&mut self.opening_bar, true) {
                self.open_bar(cx);
            }
            return Next::Wait;
        };
        if self.phase == Phase::Idle {
            self.look.pointed = false;
            self.look.choosing = false;
            // Its window goes with it; the next recording makes a new one.
            self.bar = None;
            self.placed = None;
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            });
            return Next::Wait;
        }
        if let Some(state) = test_bar() {
            self.look.pointed = state != "seen";
            self.look.choosing = state == "choosing";
        } else if platform::mouse_over(hwnd) {
            self.left_bar = None;
            self.look.pointed = true;
        } else if self.look.pointed {
            let left = *self.left_bar.get_or_insert_with(Instant::now);
            let stays = if self.look.choosing {
                STAYS_OPEN
            } else {
                STAYS
            };
            if left.elapsed() >= stays {
                self.look.pointed = false;
                self.look.choosing = false;
            }
        }
        let look = self.look();
        let by = f32::from(self.rem) / theme::BASE_REM_PX;
        let Ok((w, h)) = window.update(cx, |_, window, _| bar_size(&look, window)) else {
            self.bar = None;
            return Next::Wait;
        };
        let at = self
            .display()
            .map_or((0, 0), |d| (d.left + d.width / 2, d.top + d.height / 2));
        let place = (at, (w * by, h * by));
        if self.placed.replace(place) == Some(place) {
            Next::Wait
        } else {
            Next::Place(hwnd, place)
        }
    }

    /// Makes the timer's window, hidden and left out of every recording.
    fn open_bar(&mut self, cx: &mut Context<Self>) {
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
                cx.new(|cx| BarView::new(plugin, cx))
            });
            let hwnd = opened.as_ref().ok().and_then(|w| {
                w.update(cx, |_, window, _| platform::hwnd_of(window))
                    .ok()
                    .flatten()
            });
            // One that recordings would show isn't used: the hotkey still stops it.
            let hidden = hwnd.is_some_and(|h| {
                test_bar().is_some() || inline_record::leave_out_of_recordings(h, true)
            });
            let _ = this.update(cx, |this, _| {
                this.opening_bar = false;
                if let (Ok(window), Some(hwnd), true) = (&opened, hwnd, hidden) {
                    this.bar = Some((*window, hwnd));
                }
            });
        })
        .detach();
    }
}

/// Over which point's display, and how big.
type Placed = ((i32, i32), (f32, f32));

/// What the loop does outside GPUI's update.
#[derive(Default)]
enum Next {
    #[default]
    Wait,
    /// Puts the timer's window there.
    Place(isize, Placed),
    Done,
}

/// The timer's window.
struct BarView {
    plugin: WeakEntity<RecorderPlugin>,
    _changes: Option<Subscription>,
}

impl BarView {
    fn new(plugin: WeakEntity<RecorderPlugin>, cx: &mut Context<Self>) -> Self {
        let changes = plugin
            .upgrade()
            .map(|p| cx.observe(&p, |_, _, cx| cx.notify()));
        Self {
            plugin,
            _changes: changes,
        }
    }
}

impl Render for BarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.plugin.update(cx, |p, cx| {
            window.set_rem_size(p.rem);
            // Night always: it stands on whatever is on the screen.
            contain(ID, || {
                RecorderBar::new(ThemeMode::Night.palette(), p.look()).on_event(p.handler(cx))
            })
            .ok()
        });
        div().size_full().children(shown.ok().flatten())
    }
}

// ---- Small things -------------------------------------------------------------------------

/// The picked ones, then the others; each program once.
fn together(picked: &[PickedApp], found: &[PickedApp]) -> Vec<PickedApp> {
    let mut all = picked.to_vec();
    for a in found {
        if !all.iter().any(|b| b.exe == a.exe) {
            all.push(a.clone());
        }
    }
    all
}

/// `0:42`, `1:02:09`.
fn time_words(length: Duration) -> String {
    let s = length.as_secs();
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// Now, for a file's name: `2026-12-22 14.05`.
fn file_time() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    platform::local_time(now).map_or_else(
        || now.to_string(),
        |t| {
            format!(
                "{}-{:02}-{:02} {:02}.{:02}",
                t.year, t.month, t.day, t.hour, t.minute
            )
        },
    )
}

fn displays(pretend: bool) -> Vec<Display> {
    if !pretend {
        return inline_record::displays();
    }
    [1, 2]
        .map(|number| Display {
            id: format!("DISPLAY{number}"),
            number,
            width: 1920,
            height: 1080,
            left: 0,
            top: 0,
            rate: 60,
            main: number == 1,
        })
        .into()
}

/// The programs that play sound, and those with a window.
fn programs(pretend: bool) -> (Vec<PickedApp>, Vec<PickedApp>) {
    if pretend {
        let made = |names: &[&str]| -> Vec<PickedApp> {
            names
                .iter()
                .map(|n| PickedApp {
                    exe: format!("{}.exe", n.to_lowercase()),
                    name: n.to_string(),
                })
                .collect()
        };
        return (
            made(&["Google Chrome", "Spotify", "Discord"]),
            made(&["Google Chrome", "Discord", "Spotify", "Steam", "Notepad"]),
        );
    }
    let picked = |all: Vec<inline_record::App>| {
        all.into_iter()
            .map(|a| PickedApp {
                exe: a.exe,
                name: a.name,
            })
            .collect()
    };
    (
        picked(inline_record::apps_with_sound()),
        picked(inline_record::apps_on_screen()),
    )
}

/// `INLINE_RECORDER_BAR`: a test run's timer, which a screenshot can see: `seen`, `pointed` or
/// `choosing`, wherever the mouse is.
fn test_bar() -> Option<String> {
    std::env::var("INLINE_RECORDER_BAR").ok()
}

/// Off the screen nothing is captured, unless the run is there to try just that
/// (`INLINE_RECORDER_PICTURE=live`).
fn pretends(cx: &App) -> bool {
    !allowed(cx).screen && std::env::var_os("INLINE_RECORDER_PICTURE").is_none_or(|p| p != "live")
}

/// A picture file in place of the screen, for a test run's page.
fn pretend_picture() -> Option<(Arc<RenderImage>, (u32, u32))> {
    let file = std::env::var_os("INLINE_RECORDER_PICTURE")?;
    let mut image = image::open(file).ok()?.into_rgba8();
    for p in image.pixels_mut() {
        p.0.swap(0, 2);
    }
    let size = image.dimensions();
    Some((
        Arc::new(RenderImage::new(vec![image::Frame::new(image)])),
        size,
    ))
}

fn tell(done: Result<(), String>, cx: &mut App) {
    if let Err(e) = done {
        say(e, None, cx);
    }
}

/// Puts a clip on the clipboard as a file, to paste into a chat or a folder.
pub fn copy_clip(file: PathBuf, cx: &mut App) {
    if !allowed(cx).clipboard {
        return;
    }
    let done = cx.background_spawn(async move { crate::clipboard::copy_files(&[file]) });
    cx.spawn(async move |cx| {
        let said = done
            .await
            .err()
            .unwrap_or_else(|| "Copied. Paste it anywhere.".into());
        let _ = cx.update(|cx| say(said, None, cx));
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_reads_like_a_clock() {
        assert_eq!(time_words(Duration::from_secs(42)), "0:42");
        assert_eq!(time_words(Duration::from_secs(3729)), "1:02:09");
    }

    #[test]
    fn picked_programs_come_first_and_once() {
        let app = |n: &str| PickedApp {
            exe: format!("{n}.exe"),
            name: n.into(),
        };
        let all = together(&[app("b"), app("gone")], &[app("a"), app("b")]);
        assert_eq!(all, [app("b"), app("gone"), app("a")]);
    }
}
