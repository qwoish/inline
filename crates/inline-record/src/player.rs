//! Playing a recording: Windows' media engine plays it, sound and all, and gives each picture
//! to be drawn. It runs on a thread of its own; the window asks and looks.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use windows::Win32::Foundation::{RECT, S_OK};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{BSTR, Interface, implement};

use crate::film::Film;
use crate::gpu::{Gpu, Texture};
use crate::recorder::Picture;
use crate::{Error, Result};

/// How it stands with the video.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Now {
    /// It can be played and shown.
    pub ready: bool,
    /// In seconds.
    pub at: f64,
    pub length: f64,
    pub playing: bool,
    /// The video's own size, and its pictures a second.
    pub size: (u32, u32),
    pub fps: f64,
    pub has_sound: bool,
    /// Why it can't be played.
    pub trouble: Option<Error>,
}

#[derive(Default)]
struct Shared {
    now: Now,
    picture: Option<Arc<Picture>>,
}

enum Ask {
    Play(bool),
    Seek(f64),
    /// What to play, in seconds: the rest is jumped over.
    Only(Vec<(f64, f64)>),
    Quiet(bool),
    /// How big it's shown, in pixels.
    Fit(u32, u32),
}

/// A video that's open.
pub struct Player {
    to: Option<Sender<Ask>>,
    shared: Arc<Mutex<Shared>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn lock(s: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

impl Player {
    /// Opens it, standing still at the start. `quiet` plays without sound.
    pub fn open(path: &Path, quiet: bool) -> Self {
        let shared = Arc::<Mutex<Shared>>::default();
        let (to, from) = channel();
        let (own, path) = (shared.clone(), path.to_path_buf());
        let thread = std::thread::Builder::new()
            .name("player".into())
            .spawn(move || {
                if let Err(e) = run(path, quiet, &own, &from) {
                    let mut s = lock(&own);
                    s.now.trouble = Some(e);
                    s.now.playing = false;
                }
            })
            .ok();
        Self {
            to: Some(to),
            shared,
            thread,
        }
    }

    fn ask(&self, what: Ask) {
        if let Some(to) = &self.to {
            let _ = to.send(what);
        }
    }

    pub fn play(&self, on: bool) {
        self.ask(Ask::Play(on));
    }

    pub fn seek(&self, to: f64) {
        self.ask(Ask::Seek(to));
    }

    pub fn only(&self, pieces: Vec<(f64, f64)>) {
        self.ask(Ask::Only(pieces));
    }

    pub fn quiet(&self, on: bool) {
        self.ask(Ask::Quiet(on));
    }

    pub fn fit(&self, width: u32, height: u32) {
        self.ask(Ask::Fit(width, height));
    }

    pub fn now(&self) -> Now {
        lock(&self.shared).now.clone()
    }

    /// The picture that's up, the same one until there's a new one.
    pub fn picture(&self) -> Option<Arc<Picture>> {
        lock(&self.shared).picture.clone()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // Its end is what tells the thread to stop. It isn't waited for: closing takes a moment.
        self.to = None;
        self.thread = None;
    }
}

/// What the engine says from its own threads.
#[implement(IMFMediaEngineNotify)]
struct Events(Sender<(MF_MEDIA_ENGINE_EVENT, u32)>);

impl IMFMediaEngineNotify_Impl for Events_Impl {
    fn EventNotify(&self, event: u32, _: usize, more: u32) -> windows::core::Result<()> {
        let _ = self.0.send((MF_MEDIA_ENGINE_EVENT(event as i32), more));
        Ok(())
    }
}

struct Engine {
    engine: IMFMediaEngine,
    said: Receiver<(MF_MEDIA_ENGINE_EVENT, u32)>,
    _manager: IMFDXGIDeviceManager,
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: nothing uses it after this.
        unsafe {
            let _ = self.engine.Shutdown();
        }
    }
}

fn start(gpu: &Gpu, path: &Path, quiet: bool) -> windows::core::Result<Engine> {
    let (to, said) = channel();
    // SAFETY: Media Foundation calls on objects made here; the crate counts references.
    unsafe {
        let (mut token, mut manager) = (0u32, None);
        MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
        let manager = manager.ok_or_else(windows::core::Error::empty)?;
        manager.ResetDevice(&gpu.device, token)?;
        let mut how = None;
        MFCreateAttributes(&mut how, 3)?;
        let how = how.ok_or_else(windows::core::Error::empty)?;
        let events: IMFMediaEngineNotify = Events(to).into();
        how.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &events)?;
        how.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
        how.SetUINT32(
            &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
            DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32,
        )?;
        let makes: IMFMediaEngineClassFactory =
            CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
        let engine = makes.CreateInstance(0, &how)?;
        engine.SetMuted(quiet)?;
        engine.SetPreload(MF_MEDIA_ENGINE_PRELOAD_AUTOMATIC)?;
        engine.SetSource(&BSTR::from(path.to_string_lossy().as_ref()))?;
        Ok(Engine {
            engine,
            said,
            _manager: manager,
        })
    }
}

/// Where playing goes on from `at`: there, or at the next piece. None when it's all played.
fn goes_on(pieces: &[(f64, f64)], at: f64) -> Option<f64> {
    if pieces.is_empty() {
        return Some(at);
    }
    pieces
        .iter()
        .find(|(_, to)| at < *to - 0.001)
        .map(|(from, _)| at.max(*from))
}

/// The biggest the video fits in this room, never bigger than it is.
fn fitted(size: (u32, u32), room: (u32, u32)) -> (u32, u32) {
    let (w, h) = (size.0.max(2) as f64, size.1.max(2) as f64);
    let by = (room.0 as f64 / w).min(room.1 as f64 / h).min(1.0);
    let even = |v: f64| ((v * by / 2.0).round() as u32 * 2).max(2);
    (even(w), even(h))
}

fn run(path: PathBuf, quiet: bool, shared: &Mutex<Shared>, asks: &Receiver<Ask>) -> Result<()> {
    let gpu = Gpu::new()?;
    {
        // Its size and speed, before the engine says anything.
        let film = Film::open(&gpu, &path)?;
        let mut s = lock(shared);
        s.now.size = (film.width, film.height);
        s.now.fps = film.fps;
        s.now.length = film.length;
        s.now.has_sound = film.has_sound;
    }
    let made = start(&gpu, &path, quiet)
        .map_err(|e| Error(format!("Windows can't play this video: {}", e.message())))?;
    let engine = &made.engine;
    let mut only: Vec<(f64, f64)> = Vec::new();
    let mut room = (1280, 720);
    let mut canvas: Option<Texture> = None;
    // Where it was sent, while it's on its way.
    let mut wanted: Option<f64> = None;
    let (mut playing, mut ready, mut again) = (false, false, false);
    let size = lock(shared).now.size;
    loop {
        // Played, it's looked at often enough for any screen; standing still, it can wait.
        let wait = Duration::from_millis(if playing || wanted.is_some() || !ready {
            3
        } else {
            15
        });
        let mut next = match asks.recv_timeout(wait) {
            Ok(a) => Some(a),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        // SAFETY: the engine lives until this ends and takes calls from any thread.
        unsafe {
            while let Some(ask) = next {
                match ask {
                    Ask::Play(on) => {
                        playing = on;
                        if on {
                            let at = wanted.unwrap_or_else(|| engine.GetCurrentTime());
                            let length = lock(shared).now.length;
                            let from = goes_on(&only, at).filter(|a| *a < length - 0.05);
                            // Played to the end, it starts again.
                            let from = from.or_else(|| goes_on(&only, 0.0)).unwrap_or(0.0);
                            if (from - at).abs() > 0.001 {
                                wanted = Some(from);
                                again = true;
                            }
                            let _ = engine.Play();
                        } else {
                            let _ = engine.Pause();
                        }
                    }
                    Ask::Seek(to) => {
                        wanted = Some(to.clamp(0.0, lock(shared).now.length));
                        again = true;
                    }
                    Ask::Only(p) => only = p,
                    Ask::Quiet(on) => {
                        let _ = engine.SetMuted(on);
                    }
                    Ask::Fit(w, h) => {
                        if (w, h) != room {
                            room = (w.clamp(16, 1920), h.clamp(16, 1200));
                            canvas = None;
                        }
                    }
                }
                next = asks.try_recv().ok();
            }
            while let Ok((event, more)) = made.said.try_recv() {
                match event {
                    MF_MEDIA_ENGINE_EVENT_ERROR => {
                        return Err(Error(format!(
                            "Windows can't play this video ({}, {more:#x}).",
                            engine.GetError().map_or(0, |e| e.GetErrorCode())
                        )));
                    }
                    MF_MEDIA_ENGINE_EVENT_CANPLAY => ready = true,
                    MF_MEDIA_ENGINE_EVENT_ENDED => playing = false,
                    MF_MEDIA_ENGINE_EVENT_SEEKED if !again => wanted = None,
                    _ => {}
                }
            }
            if !ready {
                continue;
            }
            // One at a time: while it's on its way, only the last place asked for counts.
            if again
                && let Some(to) = wanted
                && !engine.IsSeeking().as_bool()
            {
                again = false;
                let _ = engine.SetCurrentTime(to);
            }
            let at = engine.GetCurrentTime();
            if playing && wanted.is_none() {
                match goes_on(&only, at) {
                    Some(to) if to > at + 0.02 => {
                        wanted = Some(to);
                        again = true;
                    }
                    Some(_) => {}
                    None => {
                        playing = false;
                        let _ = engine.Pause();
                    }
                }
            }
            let mut when = 0i64;
            // Asked straight: only this answer tells a new picture from none.
            let tick = (Interface::vtable(engine).OnVideoStreamTick)(engine.as_raw(), &mut when);
            let mut picture = None;
            if tick == S_OK || canvas.is_none() {
                let to = match &canvas {
                    Some(t) => t.clone(),
                    None => {
                        let (w, h) = fitted(size, room);
                        gpu.texture(w, h)?
                    }
                };
                let whole = RECT {
                    left: 0,
                    top: 0,
                    right: to.width as i32,
                    bottom: to.height as i32,
                };
                if engine
                    .TransferVideoFrame(&to.raw, None, &whole, None)
                    .is_ok()
                {
                    picture = Some(Arc::new(Picture {
                        width: to.width,
                        height: to.height,
                        bgra: gpu.read_now(&to)?,
                    }));
                    canvas = Some(to);
                }
            }
            let mut s = lock(shared);
            s.now.ready = true;
            s.now.playing = playing;
            s.now.at = wanted.unwrap_or(at).min(s.now.length);
            if picture.is_some() {
                s.picture = picture;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn playing_jumps_over_what_is_left_out() {
        let only = [(1.0, 2.0), (4.0, 6.0)];
        assert_eq!(goes_on(&only, 0.0), Some(1.0));
        assert_eq!(goes_on(&only, 1.5), Some(1.5));
        assert_eq!(goes_on(&only, 2.0), Some(4.0));
        assert_eq!(goes_on(&only, 6.0), None);
        assert_eq!(goes_on(&[], 3.0), Some(3.0));
    }

    #[test]
    fn a_picture_keeps_its_shape_and_never_grows() {
        assert_eq!(fitted((1920, 1080), (1280, 1000)), (1280, 720));
        assert_eq!(fitted((1080, 1920), (1280, 960)), (540, 960));
        assert_eq!(fitted((640, 360), (1280, 720)), (640, 360));
    }

    fn until(p: &Player, what: impl Fn(&Now, u8) -> bool) -> Now {
        let started = Instant::now();
        loop {
            let now = p.now();
            assert_eq!(now.trouble, None);
            let grey = p.picture().map_or(0, |p| p.bgra[p.bgra.len() / 2]);
            if what(&now, grey) {
                return now;
            }
            assert!(started.elapsed().as_secs() < 8, "{now:?} {grey}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Without sound, which a test never makes.
    #[test]
    #[ignore = "needs a graphics card"]
    fn it_plays_stops_seeks_and_jumps() {
        let at = std::env::temp_dir().join(format!("inline-play-{}.mp4", std::process::id()));
        crate::film::tests::a_clip(&at);
        let p = Player::open(&at, true);
        let grey = |second: u8| move |g: u8| g.abs_diff(40 + second * 30) < 8;
        // Open, it shows its first picture and stands still.
        let now = until(&p, |n, g| n.ready && grey(0)(g));
        assert!(!now.playing && now.has_sound && (now.length - 6.0).abs() < 0.1);
        assert_eq!((now.size, now.fps.round()), ((640, 360), 30.0));
        p.seek(3.5);
        until(&p, |n, g| (n.at - 3.5).abs() < 0.1 && grey(3)(g));
        p.play(true);
        until(&p, |n, g| n.playing && n.at > 4.2 && grey(4)(g));
        p.play(false);
        let there = until(&p, |n, _| !n.playing).at;
        std::thread::sleep(Duration::from_millis(150));
        assert!((p.now().at - there).abs() < 0.15);
        // The third and fourth second left out: from the second it goes to the fifth.
        p.only(vec![(0.0, 2.0), (4.0, 5.0)]);
        p.seek(1.7);
        p.play(true);
        until(&p, |_, g| grey(1)(g));
        let started = Instant::now();
        let mut seen = std::collections::BTreeSet::new();
        while p.now().at < 4.3 {
            seen.insert(p.picture().map_or(0, |p| p.bgra[p.bgra.len() / 2]));
            assert!(started.elapsed().as_secs() < 5);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!seen.iter().any(|g| grey(3)(*g)), "{seen:?}");
        // At the end of what's kept it stops, and playing starts over.
        until(&p, |n, _| !n.playing && n.at > 4.9);
        p.play(true);
        until(&p, |n, g| n.playing && n.at < 1.5 && grey(0)(g));
        drop(p);
        std::thread::sleep(Duration::from_millis(300));
        let _ = std::fs::remove_file(&at);
    }
}
