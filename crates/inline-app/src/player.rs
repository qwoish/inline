//! A recording that's open to play and cut. The playing and the saving are inline-record's;
//! this holds where you are, the pieces, and the pictures on the page. The pieces are kept
//! while Inline runs, so leaving the page loses nothing.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, Context, EventEmitter, Global, IntoElement, Keystroke, ParentElement, Render,
    RenderImage, Styled, Window, div, prelude::FluentBuilder,
};
use inline_core::{Cuts, Recording, clock_words, cut_recording, size_words};
use inline_record::{Picture, Player, picture_at, save_pieces, stills};

use crate::components::player::{PlayerEvent, PlayerHandler, PlayerLook, PlayerPage, Room, STILLS};
use crate::components::{Button, ButtonKind, PageTop};
use crate::first_party::recorder::{ClipsMade, copy_clip};
use crate::first_party::{allowed, say};
use crate::platform;
use crate::theme::{self, TextStyled};
use crate::views::main_window::clips::said_removed;

/// How often it looks for a new picture while something moves, and while nothing does.
const MOVING: Duration = Duration::from_millis(8);
const STILL: Duration = Duration::from_millis(120);
/// It moves on for this long after you've touched it: a picture takes a moment to come.
const SETTLES: Duration = Duration::from_millis(1500);
/// A page that isn't drawn for this long is out of sight, and stops playing.
const GONE: Duration = Duration::from_millis(1500);
/// How tall the film's stills are made.
const STILL_HIGH: u32 = 160;
/// How far Shift and an arrow go, in seconds.
const JUMP: f64 = 5.0;

/// What's kept of every recording while Inline runs.
#[derive(Default)]
struct Kept {
    cuts: HashMap<PathBuf, (Cuts, f64)>,
    saving: HashMap<PathBuf, Arc<Saving>>,
}

impl Global for Kept {}

/// A new video on its way.
struct Saving {
    /// Hundredths.
    done: AtomicU32,
    stop: AtomicBool,
}

/// Whether a new video is on its way.
pub fn is_saving(cx: &App) -> bool {
    cx.try_global::<Kept>()
        .is_some_and(|k| !k.saving.is_empty())
}

/// Stops what's being saved, for when Inline quits: half a video is no use.
pub fn stop_saving(cx: &mut App) {
    for s in cx.default_global::<Kept>().saving.values() {
        s.stop.store(true, Ordering::Relaxed);
    }
}

/// What the window does for the page.
pub enum PlayerAsks {
    Back,
    /// The file is gone.
    Removed,
    /// Shows the video that was just made, by its name.
    Open(String),
}

pub struct PlayerView {
    path: PathBuf,
    name: String,
    bytes: u64,
    player: Option<Player>,
    cuts: Cuts,
    /// Where to begin, once it's open.
    begin: f64,
    look: PlayerLook,
    picture: Option<Arc<Picture>>,
    /// Pictures the window may still be drawing.
    old: VecDeque<Arc<RenderImage>>,
    room: Rc<Room>,
    fitted: (u32, u32),
    /// Playing went on hold while the red line is held.
    resume: bool,
    touched: Instant,
    seen: Instant,
    /// Delete was clicked once.
    sure: Option<Instant>,
    /// The film's stills aren't wanted any more.
    closed: Arc<AtomicBool>,
}

impl EventEmitter<PlayerAsks> for PlayerView {}

/// Pixels as the window wants them.
pub(crate) fn drawable(p: &Picture) -> Option<Arc<RenderImage>> {
    let image = image::RgbaImage::from_raw(p.width, p.height, p.bgra.clone())?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
}

/// The player's keys, for Settings › Hotkeys.
pub const KEYS: [(&str, &str); 7] = [
    ("Play or pause", "Space"),
    ("Cut here", "B"),
    ("Leave out the piece you're in", "Delete"),
    ("One picture back or on", "Left, Right"),
    ("A bigger step", "Shift+Left, Shift+Right"),
    ("Start or end", "Home, End"),
    ("Sound on or off", "M"),
];

impl PlayerView {
    pub fn new(clip: Recording, cx: &mut Context<Self>) -> Self {
        // Off the screen, and in tests, nothing is heard.
        let quiet = !allowed(cx).screen || std::env::var_os("INLINE_MUTED").is_some();
        let kept = cx.default_global::<Kept>().cuts.get(&clip.path).cloned();
        let (cuts, begin) = kept.unwrap_or_default();
        let closed = Arc::new(AtomicBool::new(false));
        let mut this = Self {
            player: Some(Player::open(&clip.path, quiet)),
            path: clip.path,
            name: clip.name,
            bytes: clip.bytes,
            cuts,
            begin,
            look: PlayerLook {
                stills: vec![None; STILLS],
                quiet,
                ..Default::default()
            },
            picture: None,
            old: VecDeque::new(),
            room: Rc::default(),
            fitted: (0, 0),
            resume: false,
            touched: Instant::now(),
            seen: Instant::now(),
            sure: None,
            closed: closed.clone(),
        };
        this.make_stills(closed, cx);
        cx.on_release(|this, cx| {
            this.closed.store(true, Ordering::Relaxed);
            this.keep(cx);
            let film = this.look.stills.drain(..).flatten();
            for image in this
                .old
                .drain(..)
                .chain(this.look.picture.take())
                .chain(film)
            {
                cx.drop_image(image, None);
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(next) = this.update(cx, |this, cx| this.tick(cx)) else {
                    return;
                };
                cx.background_executor().timer(next).await;
            }
        })
        .detach();
        this
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn keep(&self, cx: &mut App) {
        if self.look.length <= 0.0 {
            return;
        }
        let kept = (self.cuts.clone(), self.look.at);
        cx.default_global::<Kept>()
            .cuts
            .insert(self.path.clone(), kept);
    }

    /// The film, one still after another as they're made.
    fn make_stills(&mut self, closed: Arc<AtomicBool>, cx: &mut Context<Self>) {
        let (to, from) = async_channel::unbounded();
        let path = self.path.clone();
        cx.background_spawn(async move {
            // One that can't be read says so in the player itself.
            let _ = stills(&path, STILLS, STILL_HIGH, |i, p| {
                !closed.load(Ordering::Relaxed) && to.try_send((i, p)).is_ok()
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Ok((i, p)) = from.recv().await {
                let there = this.update(cx, |this, cx| {
                    if let Some(place) = this.look.stills.get_mut(i) {
                        *place = drawable(&p);
                        cx.notify();
                    }
                });
                if there.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Looks at the player, and says when to look again.
    fn tick(&mut self, cx: &mut Context<Self>) -> Duration {
        let Some(player) = &self.player else {
            return STILL;
        };
        let now = player.now();
        let mut opened = false;
        if now.playing && self.seen.elapsed() > GONE {
            player.play(false);
        }
        if let Some(why) = &now.trouble
            && self.look.trouble.is_none()
        {
            self.look.trouble = Some(format!("This recording can't be played: {why}"));
            cx.notify();
        }
        if now.ready && self.look.length <= 0.0 && now.length > 0.0 {
            self.look.length = now.length;
            self.look.size = now.size;
            self.look.has_sound = now.has_sound;
            if self.cuts.pieces().is_empty() {
                self.cuts = Cuts::new(now.length);
            }
            if self.begin > 0.0 {
                player.seek(self.begin);
            }
            opened = true;
        }
        // While the line is held it's where the hand is, not where the player has got to.
        if !self.look.held && (self.look.at - now.at).abs() > 0.001 {
            let words = clock_words(self.look.at) != clock_words(now.at);
            self.look.at = now.at;
            if words || now.playing || self.touched.elapsed() < SETTLES {
                cx.notify();
            }
        }
        if self.look.playing != now.playing {
            self.look.playing = now.playing;
            cx.notify();
        }
        let new = player.picture();
        if let Some(new) = new
            && self.picture.as_ref().is_none_or(|p| !Arc::ptr_eq(p, &new))
        {
            if let Some(image) = drawable(&new)
                && let Some(was) = self.look.picture.replace(image)
            {
                self.old.push_back(was);
            }
            self.picture = Some(new);
            // The one before may still be on the window.
            while self.old.len() > 2 {
                if let Some(image) = self.old.pop_front() {
                    cx.drop_image(image, None);
                }
            }
            cx.notify();
        }
        if opened {
            self.pieces_changed(cx);
        }
        if self
            .sure
            .is_some_and(|t| t.elapsed().as_millis() as u64 >= theme::REMOVE_CONFIRM_MS)
        {
            self.sure = None;
            cx.notify();
        }
        if self.saving(cx).is_some() {
            cx.notify();
        }
        let moves = now.playing || self.touched.elapsed() < SETTLES || !now.ready;
        if moves { MOVING } else { STILL }
    }

    fn pieces_changed(&mut self, cx: &mut Context<Self>) {
        self.look.pieces = self.cuts.pieces().to_vec();
        self.look.can_undo = self.cuts.can_undo();
        self.look.stays = self.cuts.length();
        if let Some(p) = &self.player {
            p.only(self.cuts.kept());
        }
        self.keep(cx);
        cx.notify();
    }

    fn go(&mut self, to: f64) {
        let to = to.clamp(0.0, self.look.length);
        self.look.at = to;
        if let Some(p) = &self.player {
            p.seek(to);
        }
    }

    pub fn does(&mut self, e: &PlayerEvent, cx: &mut Context<Self>) {
        let Some(player) = &self.player else {
            return;
        };
        if !matches!(e, PlayerEvent::Point(_)) {
            self.touched = Instant::now();
        }
        match e {
            PlayerEvent::Play => player.play(!self.look.playing),
            PlayerEvent::Hold(at) => {
                if !self.look.held {
                    self.look.held = true;
                    self.resume = self.look.playing;
                    player.play(false);
                }
                self.go(*at);
            }
            PlayerEvent::LetGo => {
                self.look.held = false;
                if std::mem::take(&mut self.resume) {
                    player.play(true);
                }
            }
            PlayerEvent::Cut => {
                if self.look.length > 0.0 && self.cuts.cut(self.look.at) {
                    self.pieces_changed(cx);
                }
            }
            PlayerEvent::Flip(i) => {
                if self.cuts.flip(*i) {
                    self.pieces_changed(cx);
                } else if self.cuts.pieces().len() > 1 {
                    say("One piece has to stay.".into(), None, cx);
                }
            }
            PlayerEvent::Undo => {
                if self.cuts.undo() {
                    self.pieces_changed(cx);
                }
            }
            PlayerEvent::Redo => {
                if self.cuts.redo() {
                    self.pieces_changed(cx);
                }
            }
            PlayerEvent::Point(i) => self.look.pointed = *i,
            PlayerEvent::Sound => {
                self.look.quiet = !self.look.quiet;
                player.quiet(self.look.quiet);
            }
            PlayerEvent::CopyFrame => self.copy_frame(cx),
        }
        cx.notify();
    }

    /// A key on the page. False when it means nothing here.
    /// A key on its page. `KEYS` lists them for Settings.
    pub fn key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let mods = key.modifiers;
        let step = |fps: f64| if fps > 0.0 { 1.0 / fps } else { 1.0 / 30.0 };
        let by = self.player.as_ref().map_or(0.0, |p| step(p.now().fps));
        let by = if mods.shift { JUMP } else { by };
        match key.key.as_str() {
            "z" if mods.control && !mods.shift && !mods.alt && self.cuts.can_undo() => {
                self.does(&PlayerEvent::Undo, cx);
            }
            "z" | "y" if mods.control && !mods.alt && self.cuts.can_redo() => {
                self.does(&PlayerEvent::Redo, cx);
            }
            _ if mods.control || mods.alt || mods.platform => return false,
            "space" => self.does(&PlayerEvent::Play, cx),
            "b" => self.does(&PlayerEvent::Cut, cx),
            "m" if self.look.has_sound => self.does(&PlayerEvent::Sound, cx),
            "delete" | "backspace" => {
                // With nothing cut there's only the whole video, and Delete isn't for the file.
                if self.cuts.pieces().len() > 1 {
                    let i = self.cuts.piece_at(self.look.at);
                    self.does(&PlayerEvent::Flip(i), cx);
                }
            }
            "left" | "right" | "home" | "end" => {
                let to = match key.key.as_str() {
                    "left" => self.look.at - by,
                    "right" => self.look.at + by,
                    "home" => 0.0,
                    _ => self.look.length,
                };
                self.touched = Instant::now();
                self.go(to);
                cx.notify();
            }
            _ => return false,
        }
        true
    }

    fn copy_frame(&mut self, cx: &mut Context<Self>) {
        if !allowed(cx).clipboard {
            return;
        }
        let (path, at) = (self.path.clone(), self.look.at);
        let made = cx.background_spawn(async move {
            let mut p = picture_at(&path, at).map_err(|e| e.to_string())?;
            for [b, _, r, a] in p.bgra.as_chunks_mut::<4>().0 {
                std::mem::swap(b, r);
                *a = 255;
            }
            let image = image::RgbaImage::from_raw(p.width, p.height, p.bgra)
                .ok_or("The picture came back broken.")?;
            let mut png = std::io::Cursor::new(Vec::new());
            image
                .write_to(&mut png, image::ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            Ok::<_, String>(png.into_inner())
        });
        cx.spawn(async move |_, cx| {
            let made = made.await;
            let _ = cx.update(|cx| match made {
                Ok(png) => {
                    let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png);
                    cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
                    say("Copied this frame.".into(), None, cx);
                }
                Err(e) => say(format!("That frame couldn't be copied: {e}"), None, cx),
            });
        })
        .detach();
    }

    // ---- Saving ------------------------------------------------------------------------------

    fn saving(&self, cx: &App) -> Option<Arc<Saving>> {
        cx.try_global::<Kept>()?.saving.get(&self.path).cloned()
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving(cx).is_some() || !self.cuts.leaves_out() {
            return;
        }
        let to = match cut_recording(&self.path) {
            Ok(to) => to,
            Err(e) => return say(e.to_string(), None, cx),
        };
        if let Some(p) = &self.player {
            p.play(false);
        }
        let saving = Arc::new(Saving {
            done: AtomicU32::new(0),
            stop: AtomicBool::new(false),
        });
        let from = self.path.clone();
        cx.default_global::<Kept>()
            .saving
            .insert(from.clone(), saving.clone());
        let pieces = self.cuts.kept();
        let work = {
            let (from, to, saving) = (from.clone(), to.clone(), saving.clone());
            cx.background_spawn(async move {
                let said = |part: f32| {
                    let hundredths = (part * 100.0) as u32;
                    saving.done.store(hundredths, Ordering::Relaxed);
                };
                save_pieces(&from, &to, &pieces, said, &saving.stop)
            })
        };
        // Whatever page is open by then: leaving doesn't stop it.
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = cx.update(|cx| {
                cx.default_global::<Kept>().saving.remove(&from);
                match done {
                    Ok(()) => {
                        cx.default_global::<ClipsMade>().0 += 1;
                        let name = to.file_stem().unwrap_or_default().to_string_lossy();
                        let name = name.into_owned();
                        say(
                            format!("Saved as {name}. The first one is still there."),
                            None,
                            cx,
                        );
                        let _ = this.update(cx, |_, cx| cx.emit(PlayerAsks::Open(name)));
                    }
                    Err(_) if saving.stop.load(Ordering::Relaxed) => {
                        say("Nothing was saved.".into(), None, cx)
                    }
                    Err(e) => say(format!("It couldn't be saved: {e}"), None, cx),
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The second click: the file waits in the folder's Removed for 30 days.
    fn remove(&mut self, cx: &mut Context<Self>) {
        if self.sure.take().is_none() {
            self.sure = Some(Instant::now());
            cx.notify();
            return;
        }
        // Closed first, or Windows says it's in use; and that takes the player a moment.
        self.closed.store(true, Ordering::Relaxed);
        self.player = None;
        let path = self.path.clone();
        let done = cx.background_spawn(async move {
            let mut done = Err(inline_core::Error::Invalid(String::new()));
            for _ in 0..10 {
                std::thread::sleep(Duration::from_millis(150));
                done = inline_core::remove_recording(&path, &inline_core::today());
                if done.is_ok() {
                    break;
                }
            }
            (path, done)
        });
        cx.spawn(async move |this, cx| {
            let (path, done) = done.await;
            let _ = cx.update(|cx| {
                cx.default_global::<ClipsMade>().0 += 1;
                match done {
                    Ok(to) => {
                        let (words, op) = said_removed(&path, to, cx);
                        say(words, Some(op), cx);
                    }
                    Err(e) => say(e.to_string(), None, cx),
                }
                let _ = this.update(cx, |_, cx| cx.emit(PlayerAsks::Removed));
            });
        })
        .detach();
        cx.notify();
    }

    fn top(&self, cx: &mut Context<Self>) -> PageTop {
        let pal = theme::palette(cx);
        let about = match self.look.length {
            l if l > 0.0 => format!("{} \u{b7} {}", clock_words(l), size_words(self.bytes)),
            _ => size_words(self.bytes),
        };
        let quiet = |id: &'static str, label: &'static str| {
            Button::new(id, label, pal)
                .kind(ButtonKind::Quiet)
                .keyboard()
        };
        let (copied, shown) = (self.path.clone(), self.path.clone());
        let sure = self.sure.is_some();
        // They stay together when a narrow page puts them on a line of their own.
        let mut does = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(theme::s12())
            .child(
                Button::new(
                    "player-remove",
                    if sure {
                        "Click again to delete"
                    } else {
                        "Delete"
                    },
                    pal,
                )
                .kind(if sure {
                    ButtonKind::Danger
                } else {
                    ButtonKind::Quiet
                })
                .keyboard()
                .on_click(cx.listener(|this, _, _, cx| this.remove(cx))),
            )
            .child(
                quiet("player-show", "Show in folder").on_click(move |_, _, cx| {
                    if allowed(cx).file_picker
                        && let Err(e) = platform::select_in_explorer(&shown)
                    {
                        say(e, None, cx);
                    }
                }),
            )
            .child(
                quiet("player-copy", "Copy")
                    .on_click(move |_, _, cx| copy_clip(copied.clone(), cx)),
            );
        if let Some(s) = self.saving(cx) {
            let done = s.done.load(Ordering::Relaxed);
            does = does
                .child(
                    div()
                        .text_token(theme::BODY_MEDIUM)
                        .text_color(pal.text)
                        .child(format!("Saving {done} %")),
                )
                .child(
                    quiet("player-stop", "Stop")
                        .on_click(move |_, _, _| s.stop.store(true, Ordering::Relaxed)),
                );
        } else if self.cuts.leaves_out() {
            does = does.child(
                Button::new("player-save", "Save as new video", pal)
                    .kind(ButtonKind::Main)
                    .keyboard()
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            );
        }
        PageTop::new(pal, self.name.clone())
            .before(
                quiet("player-back", "\u{2190} Recordings")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PlayerAsks::Back))),
            )
            .beside(
                div()
                    .text_token(theme::BODY)
                    .text_color(pal.muted)
                    .child(about),
            )
            .child(does)
    }
}

impl Render for PlayerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.seen = Instant::now();
        // The player makes its pictures as big as they're drawn, which was found out last time.
        let (w, h) = self.room.drawn.get();
        let real = |design: f32| {
            (f32::from(theme::to_pixels(window, design)) * window.scale_factor()).round() as u32
        };
        let fit = (real(w), real(h));
        if fit != self.fitted
            && fit.0 > 0
            && let Some(p) = &self.player
        {
            self.fitted = fit;
            p.fit(fit.0, fit.1);
            self.touched = Instant::now();
        }
        if self.fitted.0 == 0 {
            window.request_animation_frame();
        }
        let me = cx.entity();
        let on: PlayerHandler = Rc::new(move |e, _, cx| me.update(cx, |this, cx| this.does(e, cx)));
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.top(cx))
            .child(PlayerPage {
                palette: theme::palette(cx),
                look: self.look.clone(),
                on,
                room: self.room.clone(),
            })
            .when(self.player.is_none(), |el| el.opacity(0.5))
    }
}
