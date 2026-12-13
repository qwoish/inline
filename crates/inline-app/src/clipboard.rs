//! Clipboard image tracker for Quick Capture, snips, and explicit image pastes.
//!
//! Keeps observed clipboard images strictly in memory (`Arc<gpui::Image>`) rather than writing
//! every copied image to disk. Invalidates immediately on unrelated clipboard activity or clear,
//! expires stale images after 30 seconds, and guarantees the preview renders the exact bytes saved.

use std::io::Cursor;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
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
    pub captured_at: Instant,
    sequence: Option<u32>,
}

impl CapturedImage {
    pub fn from_png_bytes(bytes: Vec<u8>, captured_at: Instant, sequence: Option<u32>) -> Self {
        Self::from_encoded(GpuiImageFormat::Png, bytes, captured_at, sequence)
    }

    pub fn from_encoded(
        format: GpuiImageFormat,
        bytes: Vec<u8>,
        captured_at: Instant,
        sequence: Option<u32>,
    ) -> Self {
        Self {
            image: Arc::new(Image::from_bytes(format, bytes)),
            captured_at,
            sequence,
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
}

#[derive(Default)]
struct TrackerState {
    last_seq: u32,
    latest: Option<CapturedImage>,
}

#[derive(Clone)]
pub struct ClipboardTracker {
    state: Arc<Mutex<TrackerState>>,
    source: Option<Arc<dyn ClipboardSource>>,
    stop: Arc<AtomicBool>,
}

impl Default for ClipboardTracker {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(TrackerState::default())),
            source: None,
            stop: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl ClipboardTracker {
    /// Starts a lightweight background observer checking the Windows clipboard sequence number
    /// every 400 ms (zero clipboard reads unless the sequence number changed, zero disk writes).
    pub fn start() -> Self {
        let source: Arc<dyn ClipboardSource> = Arc::new(WinClipboardSource);
        let initial_seq = source.sequence();
        let state = Arc::new(Mutex::new(TrackerState {
            last_seq: initial_seq,
            latest: None,
        }));
        let stop = Arc::new(AtomicBool::new(false));

        let bg_state = Arc::clone(&state);
        let bg_source = Arc::clone(&source);
        let bg_stop = Arc::clone(&stop);
        thread::spawn(move || {
            while !bg_stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(400));
                if bg_stop.load(Ordering::Relaxed) {
                    break;
                }
                poll_once(&bg_state, bg_source.as_ref(), Instant::now());
            }
        });

        Self {
            state,
            source: Some(source),
            stop,
        }
    }

    /// Creates a manual tracker backed by a custom `ClipboardSource` (for deterministic tests).
    #[cfg(test)]
    pub fn with_source(source: Arc<dyn ClipboardSource>) -> Self {
        let initial_seq = source.sequence();
        Self {
            state: Arc::new(Mutex::new(TrackerState {
                last_seq: initial_seq,
                latest: None,
            })),
            source: Some(source),
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Advances observation once at `now` (used by tests with simulated clocks).
    #[cfg(test)]
    pub fn poll_at(&self, now: Instant) {
        if let Some(ref src) = self.source {
            poll_once(&self.state, src.as_ref(), now);
        }
    }

    /// Returns a clipboard image copied in the last 30 seconds if the clipboard still holds it.
    pub fn recent_image(&self) -> Option<CapturedImage> {
        self.recent_image_at(Instant::now())
    }

    pub fn recent_image_at(&self, now: Instant) -> Option<CapturedImage> {
        let mut guard = self.state.lock().ok()?;
        if let Some(ref src) = self.source {
            let seq = src.sequence();
            if seq != guard.last_seq {
                // Clipboard changed since the last background tick.
                guard.last_seq = seq;
                if !src.has_image() {
                    guard.latest = None;
                    return None;
                }
                if guard.latest.as_ref().and_then(|i| i.sequence) != Some(seq) {
                    guard.latest = None;
                }
            } else if !src.has_image() {
                guard.latest = None;
                return None;
            }
        }
        let fresh = guard.latest.as_ref().is_some_and(|img| {
            now.saturating_duration_since(img.captured_at)
                <= Duration::from_secs(CLIPBOARD_FRESH_SECS)
        });
        if fresh {
            guard.latest.clone()
        } else {
            // Evict expired image bytes from memory.
            guard.latest = None;
            None
        }
    }

    /// Clears cached clipboard image bytes and stops the background observer thread.
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(mut guard) = self.state.lock() {
            guard.latest = None;
        }
    }

    /// Loads an image file into memory as a `CapturedImage` (for file drops and test flags).
    /// Never writes a temporary copy.
    pub fn from_file(path: &Path) -> Option<CapturedImage> {
        let bytes = std::fs::read(path).ok()?;
        let format = detect_gpui_format(&bytes, path)?;
        Some(CapturedImage::from_encoded(
            format,
            bytes,
            Instant::now(),
            None,
        ))
    }
}

fn poll_once(state: &Mutex<TrackerState>, source: &dyn ClipboardSource, now: Instant) {
    let seq = source.sequence();
    {
        let Ok(mut guard) = state.lock() else {
            return;
        };
        if seq == guard.last_seq {
            if let Some(ref img) = guard.latest
                && now.saturating_duration_since(img.captured_at)
                    > Duration::from_secs(CLIPBOARD_FRESH_SECS)
            {
                guard.latest = None;
            }
            return;
        }
        guard.last_seq = seq;
        if !source.has_image() {
            guard.latest = None;
            return;
        }
    }

    // Read & encode outside the mutex so UI callers never wait on large image encoding.
    let encoded = read_from_source(source, now, Some(seq));
    if let Ok(mut guard) = state.lock() {
        // Only commit if the clipboard did not change again while we were encoding.
        if source.sequence() == seq && source.has_image() {
            guard.latest = encoded;
        } else {
            guard.latest = None;
        }
    }
}

fn read_from_source(
    source: &dyn ClipboardSource,
    now: Instant,
    seq: Option<u32>,
) -> Option<CapturedImage> {
    let (w, h, rgba) = source.read_rgba()?;
    let png_bytes = encode_rgba_to_png(w, h, rgba)?;
    Some(CapturedImage::from_png_bytes(png_bytes, now, seq))
}

fn encode_rgba_to_png(width: u32, height: u32, rgba: Vec<u8>) -> Option<Vec<u8>> {
    let buf = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(width, height, rgba)?;
    let mut png_bytes = Vec::new();
    buf.write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .ok()?;
    Some(png_bytes)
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

/// Reads the image a snip just put on the clipboard, strictly in memory (no temp files).
pub fn read_snip(seq: u32) -> Option<CapturedImage> {
    read_from_source(&WinClipboardSource, Instant::now(), Some(seq))
}

/// Reads an explicitly pasted clipboard image strictly in memory (no temp files).
pub fn read_pasted_image() -> Option<CapturedImage> {
    let seq = WinClipboardSource.sequence();
    read_from_source(&WinClipboardSource, Instant::now(), Some(seq))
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
        let is_ours = name == "inline-capture-preview.png"
            || (name.starts_with("inline-snip-") && name.ends_with(".png"))
            || (name.starts_with("inline-paste-") && name.ends_with(".png"));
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

    #[derive(Default)]
    struct FakeClipboardInner {
        seq: u32,
        image: Option<(u32, u32, Vec<u8>)>,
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
    }

    impl ClipboardSource for FakeClipboard {
        fn sequence(&self) -> u32 {
            self.0.lock().unwrap().seq
        }

        fn has_image(&self) -> bool {
            self.0.lock().unwrap().image.is_some()
        }

        fn read_rgba(&self) -> Option<(u32, u32, Vec<u8>)> {
            self.0.lock().unwrap().image.clone()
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

        // Simulate explicit paste + save into an isolated vault.
        let cb = FakeClipboard::default();
        let seq = cb.set_image([40, 80, 120, 255]);
        let pasted = read_from_source(&cb, Instant::now(), Some(seq)).unwrap();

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
