//! Clipboard image tracker for Quick Capture:
//! attaches a clipboard image copied within the last 30 seconds automatically.

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use image::{ImageBuffer, ImageFormat, Rgba};

const CLIPBOARD_FRESH_SECS: u64 = 30;

#[derive(Debug, Clone)]
pub struct CapturedImage {
    pub png_bytes: Vec<u8>,
    pub preview_path: PathBuf,
    pub captured_at: Instant,
}

#[derive(Clone, Default)]
pub struct ClipboardTracker {
    latest: Arc<Mutex<Option<CapturedImage>>>,
}

impl ClipboardTracker {
    /// Starts a lightweight background observer checking the Windows clipboard sequence number
    /// every 400 ms (zero clipboard reads unless the sequence number changed).
    pub fn start() -> Self {
        let latest: Arc<Mutex<Option<CapturedImage>>> = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&latest);

        thread::spawn(move || {
            let mut last_seq = clipboard_sequence_number();
            loop {
                thread::sleep(Duration::from_millis(400));
                let seq = clipboard_sequence_number();
                if seq != last_seq {
                    last_seq = seq;
                    if let Some(img) = read_clipboard_image("inline-capture-preview.png")
                        && let Ok(mut guard) = slot.lock()
                    {
                        *guard = Some(img);
                    }
                }
            }
        });

        Self { latest }
    }

    /// Returns a clipboard image copied in the last 30 seconds, if any.
    pub fn recent_image(&self) -> Option<CapturedImage> {
        let guard = self.latest.lock().ok()?;
        let img = guard.as_ref()?;
        if img.captured_at.elapsed() <= Duration::from_secs(CLIPBOARD_FRESH_SECS) {
            Some(img.clone())
        } else {
            None
        }
    }

    /// Loads an explicit PNG/image file as a `CapturedImage` (used for testing/screenshots).
    pub fn from_file(path: &std::path::Path) -> Option<CapturedImage> {
        let bytes = std::fs::read(path).ok()?;
        Some(CapturedImage {
            png_bytes: bytes,
            preview_path: path.to_path_buf(),
            captured_at: Instant::now(),
        })
    }
}

fn clipboard_sequence_number() -> u32 {
    // SAFETY: Standard Win32 GetClipboardSequenceNumber, thread-safe and lock-free.
    unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

/// Reads the image a snip just put on the clipboard. Each snip gets its own preview file,
/// because GPUI caches images by path. Older snip files are removed, since the new snip
/// replaces whatever the panel held.
pub fn read_snip(seq: u32) -> Option<CapturedImage> {
    let name = format!("inline-snip-{seq}.png");
    let img = read_clipboard_image(&name)?;
    if let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) {
        for entry in entries.flatten() {
            let file = entry.file_name();
            let file = file.to_string_lossy();
            if file.starts_with("inline-snip-") && file.ends_with(".png") && file != name {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    Some(img)
}

fn read_clipboard_image(preview_name: &str) -> Option<CapturedImage> {
    let mut cb = arboard::Clipboard::new().ok()?;
    let img = cb.get_image().ok()?;
    let rgba = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(
        img.width as u32,
        img.height as u32,
        img.bytes.into_owned(),
    )?;
    let mut png_bytes = Vec::new();
    rgba.write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .ok()?;
    let preview_path = std::env::temp_dir().join(preview_name);
    std::fs::write(&preview_path, &png_bytes).ok()?;
    Some(CapturedImage {
        png_bytes,
        preview_path,
        captured_at: Instant::now(),
    })
}

/// Reads an image pasted into a note's add box. Each paste gets its own preview file,
/// because GPUI caches images by path.
pub fn read_pasted_image() -> Option<CapturedImage> {
    let seq = clipboard_sequence_number();
    read_clipboard_image(&format!("inline-paste-{seq}.png"))
}
