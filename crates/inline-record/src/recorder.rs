//! The recorder: one thread that draws the picture, writes it, and does what it's told in
//! between, so everything can change while it records.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

use crate::gpu::{Gpu, Texture};
use crate::mp4::Mp4;
use crate::scene::{LATE, Scene, fit};
use crate::screens::displays;
use crate::sound::{Mixer, RATE};
use crate::windows_on_screen::Area;
use crate::{Error, MS, Result, SECOND, now};

/// Whose sound is recorded.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Sound {
    Nothing,
    #[default]
    Everything,
    /// Programs by file name: `chrome.exe`.
    Apps(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// A display's id; the main one if it isn't there.
    pub display: String,
    pub fps: u32,
    pub sound: Sound,
    pub microphone: bool,
    /// Programs left out of the picture, by file name.
    pub hidden: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            display: String::new(),
            fps: 60,
            sound: Sound::default(),
            microphone: false,
            hidden: Vec::new(),
        }
    }
}

/// A small copy of what's being recorded, for showing it.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Blue, green, red, solid.
    pub bgra: Vec<u8>,
}

#[derive(Default)]
struct Shared {
    picture: Option<Arc<Picture>>,
    /// The recording's length so far, while there is one.
    length: Option<i64>,
    paused: bool,
    /// Why a recording ended by itself, and the file it left.
    broke: Option<(Error, Option<PathBuf>)>,
    /// Why there's no picture to show.
    no_picture: Option<Error>,
}

enum Do {
    Set(Settings),
    Watch(bool),
    Start(PathBuf, Sender<Result<()>>),
    Pause(bool),
    /// In a hurry when Windows is shutting down.
    Stop(bool, Sender<Result<PathBuf>>),
}

/// The widest a picture for showing gets: about what the page shows it at.
const SMALL: u32 = 1280;
/// How often it's made.
const SHOW_EVERY: i64 = SECOND / 30;
/// The most H.264 encoders take.
const MOST: (i32, i32) = (4096, 2304);

pub struct Recorder {
    to: Option<Sender<Do>>,
    shared: Arc<Mutex<Shared>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn gone() -> Error {
    Error("The recorder stopped working.".into())
}

impl Recorder {
    pub fn new(settings: Settings) -> Self {
        let (to, from) = mpsc::channel();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let theirs = shared.clone();
        let thread = std::thread::Builder::new()
            .name("inline-recorder".into())
            .spawn(move || {
                // SAFETY: this thread's own COM.
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let work = Work {
                    settings,
                    shared: theirs,
                    gpu: None,
                    scene: None,
                    watching: false,
                    shown: 0,
                    take: None,
                };
                work.run(from)
            })
            .ok();
        Self {
            to: Some(to),
            shared,
            thread,
        }
    }

    fn tell(&self, d: Do) -> Result<()> {
        let to = self.to.as_ref().ok_or_else(gone)?;
        to.send(d).map_err(|_| gone())
    }

    /// New settings, also while recording.
    pub fn set(&self, settings: Settings) {
        let _ = self.tell(Do::Set(settings));
    }

    /// Whether to keep a small picture of the screen ready in [`Recorder::picture`].
    pub fn watch(&self, on: bool) {
        let _ = self.tell(Do::Watch(on));
    }

    /// Starts recording into `file`. Waits until the first frame can be written.
    pub fn start(&self, file: &Path) -> Result<()> {
        self.ask(|tx| Do::Start(file.to_path_buf(), tx))
    }

    pub fn pause(&self, on: bool) {
        let _ = self.tell(Do::Pause(on));
    }

    /// Stops and finishes the file. Waits for it.
    pub fn stop(&self) -> Result<PathBuf> {
        // A long one is written once more, as fast as the disk goes.
        self.ask_for(Duration::from_secs(900), |tx| Do::Stop(false, tx))
    }

    /// Stops while Windows waits: the file plays, and [`crate::mend`] does the rest later.
    pub fn stop_at_once(&self) -> Result<PathBuf> {
        self.ask(|tx| Do::Stop(true, tx))
    }

    fn ask<T>(&self, f: impl FnOnce(Sender<Result<T>>) -> Do) -> Result<T> {
        self.ask_for(Duration::from_secs(60), f)
    }

    fn ask_for<T>(&self, most: Duration, f: impl FnOnce(Sender<Result<T>>) -> Do) -> Result<T> {
        let (tx, rx) = mpsc::channel();
        self.tell(f(tx))?;
        rx.recv_timeout(most).map_err(|_| gone())?
    }

    pub fn picture(&self) -> Option<Arc<Picture>> {
        self.shared.lock().ok()?.picture.clone()
    }

    /// Why there's no picture, if something's wrong.
    pub fn no_picture(&self) -> Option<Error> {
        self.shared.lock().ok()?.no_picture.clone()
    }

    /// How long the recording is so far, without its pauses. None when there is none.
    pub fn length(&self) -> Option<Duration> {
        let l = self.shared.lock().ok()?.length?;
        Some(Duration::from_nanos(l.max(0) as u64 * 100))
    }

    pub fn paused(&self) -> bool {
        self.shared.lock().is_ok_and(|s| s.paused)
    }

    /// If a recording ended by itself: why, and the file if there's one. Said once.
    pub fn broke(&self) -> Option<(Error, Option<PathBuf>)> {
        self.shared.lock().ok()?.broke.take()
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        // With nobody left to tell it anything, the thread finishes a running file and ends.
        self.to = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Which moments are in the video, and where.
#[derive(Debug, Clone, Default)]
struct Clock {
    start: i64,
    /// Pauses, the last one maybe still going.
    gaps: Vec<(i64, Option<i64>)>,
}

impl Clock {
    /// Where in the video a time is. None before it, or in a pause.
    fn at(&self, t: i64) -> Option<i64> {
        if t < self.start {
            return None;
        }
        let mut skipped = 0;
        for (from, to) in &self.gaps {
            if t < *from {
                break;
            }
            match to {
                Some(to) if t >= *to => skipped += to - from,
                _ => return None,
            }
        }
        Some(t - self.start - skipped)
    }

    /// The video's length when it's `t`, a pause counting as nothing.
    fn length(&self, t: i64) -> i64 {
        let skipped: i64 = self
            .gaps
            .iter()
            .filter(|(from, _)| *from < t)
            .map(|(from, to)| to.unwrap_or(t).min(t) - from)
            .sum();
        (t - self.start - skipped).max(0)
    }

    fn pause(&mut self, on: bool, t: i64) {
        let going = self.paused();
        if on && !going {
            self.gaps.push((t, None));
        } else if !on
            && going
            && let Some(last) = self.gaps.last_mut()
        {
            last.1 = Some(t);
        }
    }

    fn paused(&self) -> bool {
        matches!(self.gaps.last(), Some((_, None)))
    }
}

/// A recording being made.
struct Take {
    file: Mp4,
    /// Its folder, and when the room left there was last looked at.
    folder: PathBuf,
    looked: i64,
    clock: Clock,
    mixer: Mixer,
}

struct Work {
    settings: Settings,
    shared: Arc<Mutex<Shared>>,
    gpu: Option<Rc<Gpu>>,
    scene: Option<Scene>,
    watching: bool,
    shown: i64,
    take: Option<Take>,
}

/// Stops before the disk is full, so there's room to finish the file and for Windows.
pub(crate) const ROOM: u64 = 500 * 1024 * 1024;
const LOOK_AT_ROOM: i64 = 5 * SECOND;

/// How much more fits where this folder is, in bytes.
pub(crate) fn room_in(folder: &Path) -> Option<u64> {
    let mut left = 0u64;
    let folder = windows::core::HSTRING::from(folder.as_os_str());
    // SAFETY: the path is NUL-terminated and `left` outlives the call.
    unsafe { GetDiskFreeSpaceExW(&folder, Some(&mut left), None, None) }.ok()?;
    Some(left)
}

/// The video's size for a display: its own, unless that's more than encoders take.
fn video_size(w: i32, h: i32) -> (u32, u32) {
    let a = if w <= MOST.0 && h <= MOST.1 {
        Area::sized(w, h)
    } else {
        fit(w, h, MOST.0, MOST.1)
    };
    // Encoders want even sizes.
    (
        (a.width().max(2) as u32) & !1,
        (a.height().max(2) as u32) & !1,
    )
}

fn whole(t: &Texture) -> Area {
    Area::sized(t.width as i32, t.height as i32)
}

impl Work {
    fn run(mut self, from: Receiver<Do>) {
        let mut next = now();
        loop {
            let busy = self.watching || self.take.is_some();
            let told = if busy {
                let wait = (next - now()).max(0) as u64 * 100;
                from.recv_timeout(Duration::from_nanos(wait))
            } else {
                from.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            match told {
                Ok(d) => {
                    self.obey(d);
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            let every = self.every();
            self.step(every);
            next += every;
            // Behind: carry on from here rather than race to catch up.
            if next < now() - 3 * every {
                next = now();
            }
        }
        let _ = self.stop(true);
    }

    /// How long between two pictures.
    fn every(&self) -> i64 {
        if self.take.is_some() {
            SECOND / self.settings.fps.clamp(1, 240) as i64
        } else {
            SHOW_EVERY
        }
    }

    fn say(&self, f: impl FnOnce(&mut Shared)) {
        if let Ok(mut s) = self.shared.lock() {
            f(&mut s);
        }
    }

    fn obey(&mut self, d: Do) {
        match d {
            Do::Set(new) => {
                let old = std::mem::replace(&mut self.settings, new);
                self.changed(&old);
            }
            Do::Watch(on) => {
                self.watching = on;
                self.shown = 0;
                if !on {
                    self.say(|s| s.picture = None);
                    if self.take.is_none() {
                        self.scene = None;
                    }
                }
            }
            Do::Start(file, tx) => {
                let _ = tx.send(self.start(&file));
            }
            Do::Pause(on) => {
                if let Some(t) = &mut self.take {
                    t.clock.pause(on, now());
                    let p = t.clock.paused();
                    self.say(|s| s.paused = p);
                }
            }
            Do::Stop(hurry, tx) => {
                let done = self
                    .stop(hurry)
                    .unwrap_or_else(|| Err(Error("Nothing is being recorded.".into())));
                let _ = tx.send(done);
            }
        }
    }

    fn changed(&mut self, old: &Settings) {
        let new = self.settings.clone();
        if old.display != new.display {
            if self.take.is_none() {
                self.scene = None;
            } else if let Some(Err(e)) = self.scene.as_mut().map(|s| s.switch(&new.display)) {
                self.say(|s| s.no_picture = Some(e));
            }
        }
        if old.hidden != new.hidden
            && let Some(s) = &mut self.scene
        {
            s.hide(&new.hidden);
        }
        if let Some(t) = &mut self.take {
            hear(&mut t.mixer, &new);
        }
    }

    /// Makes the scene when there's none. A new device each time costs little, and never
    /// meets a graphics card that was reset.
    fn ready(&mut self) -> Result<()> {
        if self.scene.is_some() {
            return Ok(());
        }
        let gpu = Rc::new(Gpu::new()?);
        let all = displays();
        let d = all
            .iter()
            .find(|d| d.id == self.settings.display)
            .or_else(|| all.iter().find(|d| d.main))
            .ok_or_else(|| Error("There's no display to record.".into()))?;
        let (w, h) = video_size(d.width, d.height);
        let mut scene = Scene::new(gpu.clone(), &d.id, w, h)?;
        scene.hide(&self.settings.hidden);
        self.gpu = Some(gpu);
        self.scene = Some(scene);
        Ok(())
    }

    fn start(&mut self, file: &Path) -> Result<()> {
        if self.take.is_some() {
            return Err(Error("It's already recording.".into()));
        }
        self.ready()?;
        let (Some(gpu), Some(scene)) = (&self.gpu, &mut self.scene) else {
            return Err(Error("There's no picture to record.".into()));
        };
        let (w, h) = (scene.canvas.width, scene.canvas.height);
        let made = Mp4::live(gpu, file, w, h, self.settings.fps)?;
        // The first picture is there before the video starts.
        for _ in 0..100 {
            if scene.draw(now()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut mixer = Mixer::new();
        hear(&mut mixer, &self.settings);
        self.take = Some(Take {
            file: made,
            folder: file.parent().unwrap_or(file).to_path_buf(),
            looked: now(),
            clock: Clock {
                start: now(),
                gaps: Vec::new(),
            },
            mixer,
        });
        self.say(|s| {
            s.length = Some(0);
            s.paused = false;
            s.broke = None;
        });
        Ok(())
    }

    /// Finishes the running recording, if there is one.
    fn stop(&mut self, hurry: bool) -> Option<Result<PathBuf>> {
        self.take.as_ref()?;
        let end = now();
        let every = self.every();
        // The picture is drawn late, so the last moment is still to come.
        while self.take.is_some() && now() - LATE < end {
            self.frame(every, end);
            std::thread::sleep(Duration::from_nanos(every as u64 * 100));
        }
        let done = self.take.take().map(|t| t.close(end, hurry));
        self.ended();
        done.or_else(|| {
            // It broke in its last moment.
            let broke = self.shared.lock().ok()?.broke.take();
            broke.map(|(e, _)| Err(e))
        })
    }

    fn ended(&mut self) {
        if !self.watching {
            self.scene = None;
        }
        self.say(|s| {
            s.length = None;
            s.paused = false;
        });
    }

    fn step(&mut self, every: i64) {
        if let Err(e) = self.ready() {
            self.say(|s| s.no_picture = Some(e));
            std::thread::sleep(Duration::from_millis(300));
            return;
        }
        if self.take.is_some() {
            self.frame(every, i64::MAX);
        } else if let Some(s) = &mut self.scene {
            s.draw(now());
        }
        self.show();
    }

    /// Draws one frame and writes it, with the sound up to it.
    fn frame(&mut self, every: i64, end: i64) {
        let (Some(scene), Some(gpu), Some(take)) = (&mut self.scene, &self.gpu, &mut self.take)
        else {
            return;
        };
        let t = now();
        let mut wrote = Ok(());
        if t - take.looked > LOOK_AT_ROOM {
            take.looked = t;
            if room_in(&take.folder).is_some_and(|left| left < ROOM) {
                wrote = Err(Error("the disk is nearly full.".into()));
            }
        }
        if wrote.is_ok()
            && scene.draw(t)
            && t - LATE <= end
            && let Some(at) = take.clock.at(t - LATE)
        {
            wrote = take.file.picture(gpu, &scene.canvas, at, every);
        }
        let length = take.clock.length(t.min(end));
        if wrote.is_ok() {
            let clock = &take.clock;
            let (sound, from) = take.mixer.mix(length, |w| clock.at(w));
            wrote = take.file.sound(&sound, from);
        }
        self.say(|s| s.length = Some(length));
        if let Err(e) = wrote {
            // Keep what there is.
            let file = self.take.take().and_then(|t| t.close(now(), false).ok());
            self.say(|s| s.broke = Some((e, file)));
            self.scene = None;
            self.ended();
        }
    }

    /// Puts a small copy where [`Recorder::picture`] finds it.
    fn show(&mut self) {
        let t = now();
        // A little early is on time: the clock's steps aren't even.
        if !self.watching || t - self.shown < SHOW_EVERY - 4 * MS {
            return;
        }
        let (Some(scene), Some(gpu)) = (&self.scene, &self.gpu) else {
            return;
        };
        self.shown = t;
        let c = &scene.canvas;
        let w = SMALL.min(c.width);
        let h = (c.height as u64 * w as u64 / c.width.max(1) as u64).max(1) as u32;
        let small = || -> Result<Option<Picture>> {
            let to = gpu.small(w, h)?;
            gpu.draw(c, whole(c), &to, whole(&to), whole(&to));
            Ok(Some(Picture {
                width: w,
                height: h,
                bgra: match gpu.read_last(&to)? {
                    Some(b) => b,
                    None => return Ok(None),
                },
            }))
        };
        match small() {
            Ok(None) => {}
            Ok(Some(p)) => self.say(|s| {
                s.picture = Some(Arc::new(p));
                s.no_picture = None;
            }),
            Err(e) => {
                self.say(|s| s.no_picture = Some(e));
                if self.take.is_none() {
                    self.scene = None;
                }
            }
        }
    }
}

impl Take {
    fn close(mut self, end: i64, hurry: bool) -> Result<PathBuf> {
        // The last sound is still on its way.
        std::thread::sleep(Duration::from_millis(30));
        let to = self.clock.length(end) as i128 * RATE as i128 / SECOND as i128;
        let clock = &self.clock;
        let (sound, from) = self.mixer.mix_to(to as u64, |w| clock.at(w));
        let _ = self.file.sound(&sound, from);
        self.file.finish(hurry)
    }
}

fn hear(mixer: &mut Mixer, s: &Settings) {
    let (all, apps): (bool, &[String]) = match &s.sound {
        Sound::Nothing => (false, &[]),
        Sound::Everything => (true, &[]),
        Sound::Apps(a) => (false, a),
    };
    mixer.choose(all, apps, s.microphone);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_are_cut_out_of_the_time() {
        let mut c = Clock {
            start: 100,
            gaps: Vec::new(),
        };
        assert_eq!((c.at(99), c.at(100), c.at(150)), (None, Some(0), Some(50)));
        c.pause(true, 200);
        c.pause(true, 210);
        assert!(c.paused());
        assert_eq!((c.at(199), c.at(205), c.length(400)), (Some(99), None, 100));
        c.pause(false, 300);
        c.pause(false, 320);
        assert!(!c.paused());
        assert_eq!(
            (c.at(299), c.at(300), c.at(350)),
            (None, Some(100), Some(150))
        );
        assert_eq!(c.length(350), 150);
        c.pause(true, 400);
        assert_eq!(c.length(1000), 200);
    }

    #[test]
    fn a_video_is_as_big_as_its_screen_when_it_can_be() {
        assert_eq!(video_size(1920, 1080), (1920, 1080));
        assert_eq!(video_size(1367, 769), (1366, 768));
        assert_eq!(video_size(5120, 1440), (4096, 1152));
        assert_eq!(video_size(7680, 4320), (4096, 2304));
    }
}
