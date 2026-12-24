//! Clipboard image tracker for Quick Capture, snips, and explicit image pastes.
//!
//! Keeps observed clipboard images strictly in memory (`Arc<gpui::Image>`) rather than writing
//! every copied image to disk. Invalidates immediately on unrelated clipboard activity or clear,
//! expires stale images after 30 seconds, and guarantees the preview renders the exact bytes saved.

use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{Image, ImageFormat as GpuiImageFormat};
use image::{ImageBuffer, ImageFormat, Rgba};

use crate::platform;

pub const CLIPBOARD_FRESH_SECS: u64 = 30;

/// An in-memory captured image shared between the GPUI preview and vault persistence.
/// Storing a single `Arc<gpui::Image>` guarantees the displayed preview always matches
/// the exact bytes written to disk when saved.
#[derive(Debug, Clone)]
pub struct CapturedImage {
    image: Arc<Image>,
    sequence: Option<u32>,
    /// The program it was copied in asked for it not to be kept.
    private: bool,
}

impl CapturedImage {
    pub fn from_png_bytes(bytes: Vec<u8>, sequence: Option<u32>) -> Self {
        Self::from_encoded(GpuiImageFormat::Png, bytes, sequence)
    }

    pub fn from_encoded(format: GpuiImageFormat, bytes: Vec<u8>, sequence: Option<u32>) -> Self {
        Self {
            image: Arc::new(Image::from_bytes(format, bytes)),
            sequence,
            private: false,
        }
    }

    /// In-memory GPUI image handle for `gpui::img(...)`.
    pub fn preview(&self) -> Arc<Image> {
        Arc::clone(&self.image)
    }

    /// Exact encoded bytes that will be saved to the vault.
    #[cfg(test)]
    pub fn bytes(&self) -> &[u8] {
        &self.image.bytes
    }

    pub fn to_vec(&self) -> Vec<u8> {
        self.image.bytes.clone()
    }

    #[cfg(test)]
    pub fn sequence(&self) -> Option<u32> {
        self.sequence
    }
}

/// Abstracts OS clipboard reads so automated tests can simulate every clipboard sequence
/// without reading or overwriting the user's real desktop clipboard.
pub trait ClipboardSource: Send + Sync + 'static {
    fn sequence(&self) -> u32;
    fn has_image(&self) -> bool;
    fn read_rgba(&self) -> Option<(u32, u32, Vec<u8>)>;
    /// Whether the program that copied it asked for it not to be kept.
    fn private(&self) -> bool {
        false
    }
}

struct WinClipboardSource;

impl ClipboardSource for WinClipboardSource {
    fn sequence(&self) -> u32 {
        platform::clipboard_sequence()
    }

    fn has_image(&self) -> bool {
        platform::clipboard_has_image()
    }

    fn read_rgba(&self) -> Option<(u32, u32, Vec<u8>)> {
        let mut cb = arboard::Clipboard::new().ok()?;
        let img = cb.get_image().ok()?;
        Some((img.width as u32, img.height as u32, img.bytes.into_owned()))
    }

    fn private(&self) -> bool {
        platform::clipboard_is_private()
    }
}

#[derive(PartialEq, Eq)]
enum ImageWork {
    Idle,
    Waiting,
    Encoding,
}

struct TrackerState {
    sequence: u32,
    observed_at: Instant,
    work: ImageWork,
    latest: Option<CapturedImage>,
    stopped: bool,
}

impl TrackerState {
    fn new(sequence: u32) -> Self {
        Self {
            sequence,
            observed_at: Instant::now(),
            work: ImageWork::Idle,
            latest: None,
            stopped: false,
        }
    }

    fn observe(&mut self, source: &dyn ClipboardSource, now: Instant) -> Option<u32> {
        if self.stopped {
            return None;
        }
        let sequence = source.sequence();
        if sequence != 0 && sequence != self.sequence {
            self.sequence = sequence;
            self.observed_at = now;
            self.work = ImageWork::Waiting;
            self.latest = None;
        }
        if now.saturating_duration_since(self.observed_at)
            > Duration::from_secs(CLIPBOARD_FRESH_SECS)
        {
            self.work = ImageWork::Idle;
            self.latest = None;
            return None;
        }
        if sequence == 0 || !source.has_image() || source.sequence() != sequence {
            if self.latest.take().is_some() {
                self.work = ImageWork::Waiting;
            }
            return None;
        }
        Some(sequence)
    }
}

/// Hears each newly copied picture that may be kept, on the tracker's own thread.
pub type OnImage = Box<dyn Fn(&CapturedImage) + Send>;

#[derive(Clone)]
pub struct ClipboardTracker {
    state: Arc<Mutex<TrackerState>>,
    source: Option<Arc<dyn ClipboardSource>>,
}

impl Default for ClipboardTracker {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(TrackerState::new(0))),
            source: None,
        }
    }
}

impl ClipboardTracker {
    /// Starts a background observer checking the clipboard every 400 ms. `on_image` hears
    /// each newly copied picture once, on that thread (the Clipboard view keeps them).
    pub fn start(on_image: Option<OnImage>) -> Self {
        let tracker = Self::with_source(Arc::new(WinClipboardSource));
        let worker = tracker.clone();
        thread::spawn(move || {
            let mut heard: Option<u32> = None;
            loop {
                thread::sleep(Duration::from_millis(400));
                if worker.state.lock().map_or(true, |state| state.stopped) {
                    break;
                }
                if let Some(source) = worker.source.as_deref() {
                    poll_once(&worker.state, source, Instant::now(), Instant::now);
                }
                if let Some(f) = &on_image
                    && let Some(img) = worker.fresh_image(&mut heard)
                {
                    f(&img);
                }
            }
        });
        tracker
    }

    /// The latest encoded picture, if it's one `heard` hasn't seen yet.
    fn fresh_image(&self, heard: &mut Option<u32>) -> Option<CapturedImage> {
        let state = self.state.lock().ok()?;
        let img = state.latest.as_ref()?;
        let seq = img.sequence?;
        if *heard == Some(seq) {
            return None;
        }
        *heard = Some(seq);
        (!img.private).then(|| img.clone())
    }

    fn with_source(source: Arc<dyn ClipboardSource>) -> Self {
        Self {
            state: Arc::new(Mutex::new(TrackerState::new(source.sequence()))),
            source: Some(source),
        }
    }

    #[cfg(test)]
    fn poll_at(&self, now: Instant) {
        if let Some(source) = self.source.as_deref() {
            poll_once(&self.state, source, now, || now);
        }
    }

    /// Returns a clipboard image copied in the last 30 seconds if the clipboard still holds it.
    pub fn recent_image(&self) -> Option<CapturedImage> {
        self.recent_image_at(Instant::now())
    }

    fn recent_image_at(&self, now: Instant) -> Option<CapturedImage> {
        let mut state = self.state.lock().ok()?;
        let sequence = state.observe(self.source.as_deref()?, now)?;
        state
            .latest
            .as_ref()
            .filter(|image| image.sequence == Some(sequence))
            .cloned()
    }

    /// Clears cached clipboard image bytes and stops the background observer thread.
    pub fn shutdown(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.stopped = true;
            state.latest = None;
        }
    }

    /// Loads an image file into memory as a `CapturedImage` (for file drops and test flags).
    /// Never writes a temporary copy.
    pub fn from_file(path: &Path) -> Option<CapturedImage> {
        let bytes = std::fs::read(path).ok()?;
        let format = detect_gpui_format(&bytes, path)?;
        Some(CapturedImage::from_encoded(format, bytes, None))
    }
}

fn poll_once(
    state: &Mutex<TrackerState>,
    source: &dyn ClipboardSource,
    now: Instant,
    completed_at: impl FnOnce() -> Instant,
) {
    let sequence = {
        let Ok(mut state) = state.lock() else {
            return;
        };
        let Some(sequence) = state.observe(source, now) else {
            return;
        };
        if state.work != ImageWork::Waiting {
            return;
        }
        state.work = ImageWork::Encoding;
        sequence
    };

    let encoded = read_from_source(source, sequence);
    if let Ok(mut state) = state.lock() {
        let current = state.observe(source, completed_at());
        if state.stopped || state.sequence != sequence || state.work != ImageWork::Encoding {
            return;
        }
        state.latest = encoded.filter(|_| current == Some(sequence));
        state.work = if state.latest.is_some() {
            ImageWork::Idle
        } else {
            ImageWork::Waiting
        };
    }
}

fn read_from_source(source: &dyn ClipboardSource, seq: u32) -> Option<CapturedImage> {
    let (w, h, rgba) = source.read_rgba()?;
    // Asked while it's still there; poll_once lets it go if something else was copied since.
    let private = source.private();
    let png_bytes = encode_rgba_to_png(w, h, rgba)?;
    Some(CapturedImage {
        private,
        ..CapturedImage::from_png_bytes(png_bytes, Some(seq))
    })
}

fn encode_rgba_to_png(width: u32, height: u32, rgba: Vec<u8>) -> Option<Vec<u8>> {
    let buf = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(width, height, rgba)?;
    let mut png_bytes = Vec::new();
    buf.write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .ok()?;
    Some(png_bytes)
}

/// A snip's pixels (three bytes each, red first) as a PNG, packed quickly rather than tightly.
pub fn rgb_to_png(width: u32, height: u32, rgb: &[u8]) -> Option<Vec<u8>> {
    use image::ImageEncoder;
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let mut png = Vec::with_capacity(rgb.len() / 4);
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive)
        .write_image(rgb, width, height, image::ExtendedColorType::Rgb8)
        .ok()?;
    Some(png)
}

/// Puts a snip on the clipboard the two ways other apps ask for one: as a PNG and as a bitmap.
pub fn copy_picture(png: &[u8], width: u32, height: u32, rgb: &[u8]) -> Result<(), String> {
    use windows::Win32::System::Ole::CF_DIB;
    let mut bmp = Vec::with_capacity(rgb.len() + 54);
    image::codecs::bmp::BmpEncoder::new(&mut bmp)
        .encode(rgb, width, height, image::ExtendedColorType::Rgb8)
        .map_err(|e| e.to_string())?;
    // A bitmap file without its file header.
    let dib = bmp.split_off(14.min(bmp.len()));
    platform::set_clipboard(&[
        (platform::clipboard_format("PNG"), png.to_vec()),
        (u32::from(CF_DIB.0), dib),
    ])
}

fn detect_gpui_format(bytes: &[u8], path: &Path) -> Option<GpuiImageFormat> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(GpuiImageFormat::Png);
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(GpuiImageFormat::Jpeg);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(GpuiImageFormat::Gif);
    }
    if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(GpuiImageFormat::Webp);
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => Some(GpuiImageFormat::Png),
        Some("jpg" | "jpeg") => Some(GpuiImageFormat::Jpeg),
        Some("gif") => Some(GpuiImageFormat::Gif),
        Some("webp") => Some(GpuiImageFormat::Webp),
        _ => None,
    }
}

pub fn read_pasted_url() -> Option<String> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    let text = clipboard.get_text().ok()?;
    let url = text.trim();
    let lower = url.to_ascii_lowercase();
    ((lower.starts_with("http://") || lower.starts_with("https://"))
        && !url.chars().any(char::is_whitespace))
    .then(|| url.to_owned())
}

/// Reads an explicitly pasted clipboard image strictly in memory (no temp files).
pub fn read_pasted_image() -> Option<CapturedImage> {
    let seq = WinClipboardSource.sequence();
    read_current_image(&WinClipboardSource, seq)
}

fn read_current_image(source: &dyn ClipboardSource, sequence: u32) -> Option<CapturedImage> {
    if sequence == 0 || source.sequence() != sequence {
        return None;
    }
    let image = read_from_source(source, sequence)?;
    (source.has_image() && source.sequence() == sequence).then_some(image)
}

/// Puts files on the clipboard, the way Explorer's Copy does, so they paste into a folder, a
/// chat or an upload box as they are. One picture is there as pixels too, for apps that only
/// paste those. Slow with a big picture: call it off the UI thread.
pub fn copy_files(files: &[std::path::PathBuf]) -> Result<(), String> {
    use windows::Win32::System::Ole::{CF_DIB, CF_HDROP};
    let mut kinds = vec![(u32::from(CF_HDROP.0), dropped_files(files))];
    if let [one] = files
        && let Some(picture) = picture_of(one, 8192)
    {
        let mut png = Vec::new();
        if picture
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .is_ok()
        {
            kinds.push((platform::clipboard_format("PNG"), png));
        }
        // The old kind has no transparency, so it's left to its first bytes: a bitmap file
        // without its file header.
        let mut bmp = Vec::new();
        if picture
            .to_rgb8()
            .write_to(&mut Cursor::new(&mut bmp), ImageFormat::Bmp)
            .is_ok()
            && bmp.len() > 14
        {
            kinds.push((u32::from(CF_DIB.0), bmp.split_off(14)));
        }
    }
    platform::set_clipboard(&kinds)
}

/// The list of files Explorer puts on the clipboard: a header, then their paths in UTF-16,
/// each ending in a zero and the list in one more.
fn dropped_files(files: &[std::path::PathBuf]) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    let mut b = Vec::new();
    // Where the paths start, a point and a flag nobody uses here, and that it's UTF-16.
    for v in [20u32, 0, 0, 0, 1] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    for f in files {
        for unit in f.as_os_str().encode_wide().chain([0]) {
            b.extend_from_slice(&unit.to_le_bytes());
        }
    }
    b.extend_from_slice(&[0, 0]);
    b
}

/// A picture as it's meant to be seen: turned the way its camera held it, and through
/// Windows for the kinds only Windows can read (HEIC, AVIF).
pub fn picture_of(path: &Path, windows_size: u32) -> Option<image::DynamicImage> {
    use image::ImageDecoder;
    let read = || {
        let mut decoder = image::ImageReader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?
            .into_decoder()
            .ok()?;
        let turned = decoder.orientation().ok()?;
        let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
        picture.apply_orientation(turned);
        Some(picture)
    };
    read().or_else(|| platform::video_still(path, windows_size))
}

/// Removes leftover Inline preview PNGs from older versions or abnormal exits inside `dir`.
/// Scoped strictly to Inline's own temp preview filenames; never touches unrelated files.
pub fn cleanup_legacy_temp_previews(dir: &Path) -> usize {
    let mut removed = 0usize;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let sequence = name.strip_suffix(".png").and_then(|stem| {
            stem.strip_prefix("inline-snip-")
                .or_else(|| stem.strip_prefix("inline-paste-"))
        });
        let is_ours = name == "inline-capture-preview.png"
            || sequence
                .is_some_and(|raw| raw.parse::<u32>().is_ok_and(|seq| seq.to_string() == raw));
        if is_ours && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use inline_core::{ImageInput, NewNote, Vault};
    use std::sync::mpsc::{self, Receiver, Sender};

    type PausedRead = (Sender<()>, Receiver<()>);

    #[derive(Default)]
    struct FakeClipboardInner {
        seq: u32,
        image: Option<(u32, u32, Vec<u8>)>,
        unavailable: bool,
        next_read: Option<PausedRead>,
    }

    #[derive(Clone, Default)]
    struct FakeClipboard(Arc<Mutex<FakeClipboardInner>>);

    impl FakeClipboard {
        fn set_image(&self, rgba: [u8; 4]) -> u32 {
            let mut g = self.0.lock().unwrap();
            g.seq += 1;
            g.image = Some((1, 1, rgba.to_vec()));
            g.seq
        }

        fn set_text(&self) -> u32 {
            let mut g = self.0.lock().unwrap();
            g.seq += 1;
            g.image = None;
            g.seq
        }

        fn clear(&self) -> u32 {
            self.set_text()
        }

        fn pause_next_read(&self) -> (Receiver<()>, Sender<()>) {
            let (entered, wait) = mpsc::channel();
            let (resume, blocked) = mpsc::channel();
            self.0.lock().unwrap().next_read = Some((entered, blocked));
            (wait, resume)
        }
    }

    impl ClipboardSource for FakeClipboard {
        fn sequence(&self) -> u32 {
            self.0.lock().unwrap().seq
        }

        fn has_image(&self) -> bool {
            self.0.lock().unwrap().image.is_some()
        }

        fn read_rgba(&self) -> Option<(u32, u32, Vec<u8>)> {
            let (image, pause) = {
                let mut g = self.0.lock().unwrap();
                if g.unavailable {
                    return None;
                }
                (g.image.clone(), g.next_read.take())
            };
            if let Some((entered, resume)) = pause {
                entered.send(()).unwrap();
                resume.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            image
        }
    }

    fn pause_encoding(
        source: &FakeClipboard,
        tracker: &ClipboardTracker,
        now: Instant,
    ) -> (thread::JoinHandle<()>, Sender<()>) {
        let (entered, resume) = source.pause_next_read();
        let tracker = tracker.clone();
        let worker = thread::spawn(move || tracker.poll_at(now));
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        (worker, resume)
    }

    #[test]
    fn clipboard_replacement_invalidates_during_encoding() {
        let cb = FakeClipboard::default();
        let tracker = ClipboardTracker::with_source(Arc::new(cb.clone()));
        let now = Instant::now();
        cb.set_image([255, 0, 0, 255]);
        tracker.poll_at(now);
        let a = tracker.recent_image_at(now).unwrap();
        let b_seq = cb.set_image([0, 255, 0, 255]);
        let (worker, resume) = pause_encoding(&cb, &tracker, now);
        let during = tracker.recent_image_at(now);
        resume.send(()).unwrap();
        worker.join().unwrap();
        assert!(during.is_none(), "image A must be invalidated immediately");
        let b = tracker.recent_image_at(now).unwrap();
        assert_eq!(b.sequence(), Some(b_seq));
        assert_ne!(a.bytes(), b.bytes());
    }

    #[test]
    fn clipboard_query_before_poll_and_failed_reads_do_not_consume_work() {
        let cb = FakeClipboard::default();
        let tracker = ClipboardTracker::with_source(Arc::new(cb.clone()));
        let now = Instant::now();
        cb.set_image([255, 0, 0, 255]);
        tracker.poll_at(now);
        let next = cb.set_image([0, 255, 0, 255]);
        assert!(tracker.recent_image_at(now).is_none());
        cb.0.lock().unwrap().unavailable = true;
        tracker.poll_at(now);
        assert!(tracker.recent_image_at(now).is_none());
        cb.0.lock().unwrap().unavailable = false;
        tracker.poll_at(now);
        assert_eq!(tracker.recent_image_at(now).unwrap().sequence(), Some(next));
    }

    #[test]
    fn clipboard_late_encoding_cannot_overwrite_or_clear_a_newer_image() {
        let cb = FakeClipboard::default();
        let tracker = ClipboardTracker::with_source(Arc::new(cb.clone()));
        let now = Instant::now();
        cb.set_image([255, 0, 0, 255]);
        tracker.poll_at(now);
        cb.set_image([0, 255, 0, 255]);
        let (older, resume_older) = pause_encoding(&cb, &tracker, now);
        let latest = cb.set_image([0, 0, 255, 255]);
        let (newer, resume_newer) = pause_encoding(&cb, &tracker, now);
        resume_newer.send(()).unwrap();
        newer.join().unwrap();
        resume_older.send(()).unwrap();
        older.join().unwrap();
        assert_eq!(
            tracker.recent_image_at(now).unwrap().sequence(),
            Some(latest)
        );
    }

    #[test]
    fn clipboard_encoding_cannot_publish_after_clear_text_expiry_or_shutdown() {
        for invalidate in ["clear", "text", "expiry", "shutdown"] {
            let cb = FakeClipboard::default();
            let tracker = ClipboardTracker::with_source(Arc::new(cb.clone()));
            let now = Instant::now();
            cb.set_image([255, 0, 0, 255]);
            let (worker, resume) = pause_encoding(&cb, &tracker, now);
            let query_at = match invalidate {
                "clear" => {
                    cb.clear();
                    now
                }
                "text" => {
                    cb.set_text();
                    now
                }
                "expiry" => now + Duration::from_secs(CLIPBOARD_FRESH_SECS + 1),
                "shutdown" => {
                    tracker.shutdown();
                    now
                }
                _ => unreachable!(),
            };
            let during = tracker.recent_image_at(query_at);
            resume.send(()).unwrap();
            worker.join().unwrap();
            assert!(during.is_none(), "{invalidate}");
            assert!(
                tracker.state.lock().unwrap().latest.is_none(),
                "{invalidate}"
            );
            assert!(tracker.recent_image_at(query_at).is_none(), "{invalidate}");
        }
    }

    #[test]
    fn clipboard_images_stay_in_memory_and_invalidate_on_text_clear_and_expiry() {
        let cb = FakeClipboard::default();
        let tracker = ClipboardTracker::with_source(Arc::new(cb.clone()));
        let t0 = Instant::now();

        // 1. Copy an image without opening Quick Capture.
        let seq1 = cb.set_image([255, 0, 0, 255]);
        tracker.poll_at(t0);
        let img1 = tracker
            .recent_image_at(t0 + Duration::from_secs(5))
            .unwrap();
        assert_eq!(img1.sequence(), Some(seq1));
        assert_eq!(
            img1.preview().bytes,
            img1.bytes(),
            "preview bytes == save bytes"
        );

        // 2. Replace with a second image -> preview & bytes both update to image 2.
        let seq2 = cb.set_image([0, 255, 0, 255]);
        tracker.poll_at(t0 + Duration::from_secs(6));
        let img2 = tracker
            .recent_image_at(t0 + Duration::from_secs(7))
            .unwrap();
        assert_eq!(img2.sequence(), Some(seq2));
        assert_ne!(img1.bytes(), img2.bytes());
        assert_ne!(img1.preview().id(), img2.preview().id());
        assert_eq!(img2.preview().bytes, img2.bytes());

        // 3. Copy ordinary text -> previous image is immediately invalidated (even before poll!).
        cb.set_text();
        assert!(
            tracker
                .recent_image_at(t0 + Duration::from_secs(8))
                .is_none()
        );
        tracker.poll_at(t0 + Duration::from_secs(8));
        assert!(
            tracker
                .recent_image_at(t0 + Duration::from_secs(9))
                .is_none()
        );

        // 4. Copy another image, then clear clipboard -> invalidated.
        cb.set_image([0, 0, 255, 255]);
        tracker.poll_at(t0 + Duration::from_secs(10));
        assert!(
            tracker
                .recent_image_at(t0 + Duration::from_secs(11))
                .is_some()
        );
        cb.clear();
        tracker.poll_at(t0 + Duration::from_secs(12));
        assert!(
            tracker
                .recent_image_at(t0 + Duration::from_secs(13))
                .is_none()
        );

        // 5. Image freshness expiration after 30 seconds drops cached bytes from memory.
        cb.set_image([128, 128, 0, 255]);
        let t_copy = t0 + Duration::from_secs(20);
        tracker.poll_at(t_copy);
        assert!(
            tracker
                .recent_image_at(t_copy + Duration::from_secs(CLIPBOARD_FRESH_SECS))
                .is_some()
        );
        assert!(
            tracker
                .recent_image_at(t_copy + Duration::from_secs(CLIPBOARD_FRESH_SECS + 1))
                .is_none()
        );
        assert!(
            tracker.state.lock().unwrap().latest.is_none(),
            "expired bytes must be evicted from memory"
        );

        // 6. Shutdown clears cached bytes cleanly.
        cb.set_image([10, 20, 30, 255]);
        tracker.poll_at(t_copy + Duration::from_secs(40));
        tracker.shutdown();
        assert!(tracker.state.lock().unwrap().latest.is_none());
    }

    /// Uses the real clipboard and puts back what was on it:
    /// `cargo test -p inline-app -- --ignored a_copied_picture`.
    #[test]
    #[ignore = "uses the real clipboard"]
    fn a_copied_picture_is_a_file_and_pixels() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("é clean.png");
        image::RgbaImage::from_pixel(31, 17, Rgba([200, 30, 60, 255]))
            .save(&file)
            .unwrap();
        let mut board = arboard::Clipboard::new().unwrap();
        let (text, picture) = (board.get_text().ok(), board.get_image().ok());
        let done = copy_files(std::slice::from_ref(&file));
        let (files, seen) = (board.get().file_list(), board.get_image());
        match (picture, text) {
            (Some(p), _) => board.set_image(p).unwrap(),
            (None, Some(t)) => board.set_text(t).unwrap(),
            _ => {}
        }
        done.unwrap();
        assert_eq!(files.unwrap(), [file]);
        let seen = seen.unwrap();
        assert_eq!((seen.width, seen.height), (31, 17));
        assert_eq!(&seen.bytes[..3], &[200, 30, 60]);
    }

    #[test]
    fn copied_files_are_listed_as_explorer_does() {
        let b = dropped_files(&["C:\\a b.png".into(), "C:\\é.jpg".into()]);
        assert_eq!(&b[..4], &20u32.to_le_bytes());
        assert_eq!(b[16], 1, "in UTF-16");
        let units: Vec<u16> = b[20..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        assert_eq!(
            String::from_utf16(&units).unwrap(),
            "C:\\a b.png\0C:\\é.jpg\0\0"
        );
    }

    #[test]
    fn explicit_paste_save_and_legacy_temp_cleanup_preserve_vault_and_unrelated_files() {
        let tmp = tempfile::tempdir().unwrap();
        let fake_temp = tmp.path().join("temp");
        std::fs::create_dir_all(&fake_temp).unwrap();

        // Plant legacy preview files and an unrelated user file in fake_temp.
        std::fs::write(fake_temp.join("inline-capture-preview.png"), b"old1").unwrap();
        std::fs::write(fake_temp.join("inline-snip-42.png"), b"old2").unwrap();
        std::fs::write(fake_temp.join("inline-paste-99.png"), b"old3").unwrap();
        std::fs::write(fake_temp.join("user-photo.png"), b"keep-me").unwrap();
        let unrelated = [
            "inline-snip-.png",
            "inline-snip-project.png",
            "inline-paste-12-copy.png",
            "inline-paste-4294967296.png",
            "inline-snip-00042.png",
            "inline-snip-42.jpg",
        ];
        for name in unrelated {
            std::fs::write(fake_temp.join(name), b"keep-me").unwrap();
        }

        // Simulate explicit paste + save into an isolated vault.
        let cb = FakeClipboard::default();
        let seq = cb.set_image([40, 80, 120, 255]);
        let pasted = read_from_source(&cb, seq).unwrap();

        let vault = Vault::open(tmp.path().join("vault")).unwrap();
        let saved = vault
            .add_note(NewNote {
                title: Some("Pasted image note".into()),
                body: "Testing save.".into(),
                image: Some(ImageInput::Bytes(pasted.to_vec())),
                ..NewNote::default()
            })
            .unwrap();
        let note_parts = vault.note_parts(&vault.find_note(&saved.id).unwrap());
        let vault_img_path = &note_parts[0].images[0];
        assert_eq!(std::fs::read(vault_img_path).unwrap(), pasted.bytes());

        // Cleanup removes only legacy Inline preview files, keeping unrelated files and vault images intact.
        let removed = cleanup_legacy_temp_previews(&fake_temp);
        assert_eq!(removed, 3);
        for name in unrelated {
            assert_eq!(std::fs::read(fake_temp.join(name)).unwrap(), b"keep-me");
        }
        assert!(!fake_temp.join("inline-capture-preview.png").exists());
        assert!(!fake_temp.join("inline-snip-42.png").exists());
        assert!(!fake_temp.join("inline-paste-99.png").exists());
        assert_eq!(
            std::fs::read(fake_temp.join("user-photo.png")).unwrap(),
            b"keep-me"
        );
        assert_eq!(std::fs::read(vault_img_path).unwrap(), pasted.bytes());
    }
}
