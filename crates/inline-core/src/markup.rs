//! Snip & mark up: marks drawn over an image, saved as new versions beside it.
//! The original is never changed. Each version is `<stem>.v<n>.png`, flattened from the
//! original and its marks, and `<stem>.marks.json` keeps every version's marks so any of
//! them can be opened again and changed.
//!
//! The same file keeps the picture's own marks: one set, drawn over the picture wherever
//! Inline shows it (boards, References, Saved, the viewer). They're never burnt into the
//! original, and agents don't see them.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::store::Change;
use crate::{Error, Result, Vault};

/// What a mark is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkKind {
    Arrow,
    Line,
    Box,
    Circle,
    Highlight,
    Text,
}

/// One mark, in the original image's pixels. Arrows and lines run from `(x1, y1)` to
/// `(x2, y2)`; boxes, circles and highlights fill the rectangle between them; text starts at
/// `(x1, y1)` and `width` is its size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub kind: MarkKind,
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    /// `#RRGGBB`.
    pub colour: String,
    /// The stroke width, or the text's size.
    pub width: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Red, the colour every mark starts in.
pub const MARK_RED: &str = "#E5484D";

/// The colours a mark can be, red first.
pub const MARK_COLOURS: [&str; 4] = [MARK_RED, "#F5B400", "#3B6FE8", "#111418"];

/// How opaque a highlight is, from 0 to 1 (the flattened file uses the same).
pub const HIGHLIGHT_OPACITY: f32 = 0x66 as f32 / 255.0;

/// A saved version of a marked-up image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkupVersion {
    /// Its file name, beside the original.
    pub file: String,
    pub saved: String,
    pub marks: Vec<Mark>,
}

/// An image and the versions saved from it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Markup {
    /// The original's file name.
    pub original: String,
    #[serde(default)]
    pub versions: Vec<MarkupVersion>,
    /// The picture's own marks, shown over it everywhere. Empty when it has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<Mark>,
    /// Keys a later Inline may add.
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

const MAX_MARKS: usize = 500;
const MAX_TEXT: usize = 500;

impl Vault {
    /// The versions saved from an image in the vault (`rel` is its path from the vault).
    pub fn markup(&self, rel: &str) -> Result<Markup> {
        let (_, file, _) = self.markup_paths(rel)?;
        Ok(self.read_markup(rel)?.0.unwrap_or_else(|| Markup {
            original: file,
            versions: Vec::new(),
            marks: Vec::new(),
            other: Default::default(),
        }))
    }

    /// The picture's own marks (`rel` from the vault). None when it has none or can't have any.
    pub fn picture_marks(&self, rel: &str) -> Vec<Mark> {
        self.read_markup(rel)
            .ok()
            .and_then(|(m, _)| m)
            .map(|m| m.marks)
            .unwrap_or_default()
    }

    /// Sets the picture's own marks; none takes them all off. The original isn't touched and
    /// saved versions stay as they are. Only the user marks pictures. Returns the log's op id,
    /// for undo, or None when nothing changed.
    pub fn set_picture_marks(&self, rel: &str, marks: &[Mark]) -> Result<Option<String>> {
        if !crate::boards::caller_is_user_named(self.agent()) {
            return Err(Error::Invalid("Only the user marks pictures.".into()));
        }
        if !marks.is_empty() {
            check_marks(marks)?;
        }
        let (original, file, dir_rel) = self.markup_paths(rel)?;
        let lock = self.write_lock()?;
        let (current, raw) = self.read_markup(rel)?;
        let mut markup = current.unwrap_or_else(|| Markup {
            original: file.clone(),
            versions: Vec::new(),
            marks: Vec::new(),
            other: Default::default(),
        });
        if markup.marks == marks {
            return Ok(None);
        }
        markup.marks = marks.to_vec();
        let dir = original.parent().unwrap_or(Path::new("")).to_path_buf();
        let name = marks_file(&dir, &file);
        let rel_json = if dir_rel.is_empty() {
            name
        } else {
            format!("{dir_rel}/{name}")
        };
        let unchanged = raw.map(|b| crate::store::sha256_hex(&b));
        let empty =
            markup.versions.is_empty() && markup.marks.is_empty() && markup.other.is_empty();
        let change = if empty {
            Change::delete(rel_json)
        } else {
            let mut json = serde_json::to_string_pretty(&markup)
                .map_err(|e| Error::Invalid(format!("can't write the marks: {e}")))?;
            json.push('\n');
            Change::write(rel_json, json)
        };
        let op = self.commit_locked(
            &lock,
            "mark_picture",
            vec![],
            vec![format!("image:{rel}")],
            vec![change.if_unchanged(unchanged)],
            None,
        )?;
        Ok(Some(op))
    }

    /// Flattens `marks` over the image at `rel` and returns the PNG, saving nothing (for Copy).
    pub fn markup_png(&self, rel: &str, marks: &[Mark]) -> Result<Vec<u8>> {
        check_marks(marks)?;
        let (original, _, _) = self.markup_paths(rel)?;
        let work = self.markup_work_dir()?;
        let out = work.join(format!("{}.png", crate::util::new_id()));
        let png = flatten(&original, marks, &out)
            .and_then(|_| fs::read(&out).map_err(|e| Error::io(out.display(), e)));
        let _ = fs::remove_file(&out);
        png
    }

    /// Flattens `marks` over the image at `rel` and saves it as the next version beside it.
    /// The original is left as it is. Returns the new version's path.
    pub fn save_markup(&self, rel: &str, marks: &[Mark]) -> Result<PathBuf> {
        check_marks(marks)?;
        let (original, file, dir_rel) = self.markup_paths(rel)?;
        let lock = self.write_lock()?;
        let (current, raw) = self.read_markup(rel)?;
        let mut markup = current.unwrap_or_else(|| Markup {
            original: file.clone(),
            versions: Vec::new(),
            marks: Vec::new(),
            other: Default::default(),
        });
        // The newest version's marks are the picture's own from now on.
        markup.marks = marks.to_vec();
        let stem = stem_of(&file);
        let dir = original.parent().unwrap_or(Path::new("")).to_path_buf();
        let mut n = markup
            .versions
            .iter()
            .filter_map(|v| version_number(&stem, &v.file))
            .max()
            .unwrap_or(0)
            + 1;
        while dir.join(version_name(&stem, n)).exists() {
            n += 1;
        }
        let name = version_name(&stem, n);

        let work = self.markup_work_dir()?;
        let out = work.join(format!("{}.png", crate::util::new_id()));
        let flattened = flatten(&original, marks, &out)
            .and_then(|_| fs::read(&out).map_err(|e| Error::io(out.display(), e)));
        let _ = fs::remove_file(&out);
        let png = flattened?;

        markup.versions.push(MarkupVersion {
            file: name.clone(),
            saved: crate::util::now_rfc3339(),
            marks: marks.to_vec(),
        });
        let mut json = serde_json::to_string_pretty(&markup)
            .map_err(|e| Error::Invalid(format!("can't write the marks: {e}")))?;
        json.push('\n');
        let join = |f: &str| {
            if dir_rel.is_empty() {
                f.to_string()
            } else {
                format!("{dir_rel}/{f}")
            }
        };
        self.commit_locked(
            &lock,
            "mark up",
            vec![],
            vec![format!("image:{rel}")],
            vec![
                Change::write(join(&name), png).if_unchanged(None),
                Change::write(join(&marks_file(&dir, &file)), json)
                    .if_unchanged(raw.map(|b| crate::store::sha256_hex(&b))),
            ],
            None,
        )?;
        Ok(dir.join(name))
    }

    /// The original's path, its file name and its folder from the vault, checked.
    fn markup_paths(&self, rel: &str) -> Result<(PathBuf, String, String)> {
        let rel = rel.replace('\\', "/");
        let bad = rel.is_empty()
            || rel.starts_with('/')
            || rel.contains(':')
            || rel
                .split('/')
                .any(|p| p == ".." || p == "." || p.is_empty());
        if bad {
            return Err(Error::Invalid(format!(
                "{rel} isn't a path inside the vault."
            )));
        }
        let path = self
            .root()
            .join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if !path.is_file() {
            return Err(Error::NotFound(format!("There's no image at {rel}.")));
        }
        let (dir_rel, file) = match rel.rsplit_once('/') {
            Some((d, f)) => (d.to_string(), f.to_string()),
            None => (String::new(), rel.clone()),
        };
        if is_version(&file) || file.ends_with(".marks.json") {
            return Err(Error::Invalid(format!(
                "{file} is a saved version. Mark up the original, or open this version's marks from it."
            )));
        }
        Ok((path, file, dir_rel))
    }

    fn read_markup(&self, rel: &str) -> Result<(Option<Markup>, Option<Vec<u8>>)> {
        let (original, file, _) = self.markup_paths(rel)?;
        let path = original.parent().unwrap_or(Path::new("")).join(marks_file(
            original.parent().unwrap_or(Path::new("")),
            &file,
        ));
        match fs::read(&path) {
            Ok(bytes) => {
                let m: Markup = serde_json::from_slice(&bytes).map_err(|e| {
                    Error::Invalid(format!("{} can't be read: {e}", path.display()))
                })?;
                Ok((Some(m), Some(bytes)))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((None, None)),
            Err(e) => Err(Error::io(path.display(), e)),
        }
    }

    fn markup_work_dir(&self) -> Result<PathBuf> {
        let dir = self.plugin_cache_dir("snip").join("work");
        fs::create_dir_all(&dir).map_err(|e| Error::io(dir.display(), e))?;
        Ok(dir)
    }
}

impl Vault {
    /// What agents are told of a picture's marks, and the picture with them drawn on, when
    /// the user has marked it.
    pub(crate) fn marks_for_agents(&self, path: &Path) -> Option<(String, Vec<u8>)> {
        let rel = path.strip_prefix(self.root()).ok()?;
        let rel = rel.to_string_lossy().replace('\\', "/");
        let marks = self.picture_marks(&rel);
        if marks.is_empty() {
            return None;
        }
        let size = image_size(path).ok()?;
        let png = self.markup_png(&rel, &marks).ok()?;
        Some((marks_words(&marks, size), png))
    }

    /// Only the words, for a board read as text.
    pub(crate) fn marks_words_for(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(self.root()).ok()?;
        let rel = rel.to_string_lossy().replace('\\', "/");
        let marks = self.picture_marks(&rel);
        if marks.is_empty() {
            return None;
        }
        Some(marks_words(&marks, image_size(path).ok()?))
    }
}

/// The user's marks in words, placed as parts of the picture: "a circle around 40-60%
/// across and 10-45% down".
pub(crate) fn marks_words(marks: &[Mark], (w, h): (u32, u32)) -> String {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let pct = |v: f32, of: f32| ((v / of * 100.0).round() as i32).clamp(0, 100);
    let span = |a: f32, b: f32, of: f32| {
        let (lo, hi) = (pct(a.min(b), of), pct(a.max(b), of));
        if lo == hi {
            format!("{lo}%")
        } else {
            format!("{lo}-{hi}%")
        }
    };
    let at = |x: f32, y: f32| format!("{}% across, {}% down", pct(x, w), pct(y, h));
    let parts: Vec<String> = marks
        .iter()
        .map(|m| match m.kind {
            MarkKind::Box | MarkKind::Circle | MarkKind::Highlight => format!(
                "{} around {} across and {} down",
                match m.kind {
                    MarkKind::Box => "a box",
                    MarkKind::Circle => "a circle",
                    _ => "a highlight",
                },
                span(m.x1, m.x2, w),
                span(m.y1, m.y2, h)
            ),
            MarkKind::Arrow => format!("an arrow from {} to {}", at(m.x1, m.y1), at(m.x2, m.y2)),
            MarkKind::Line => format!("a line from {} to {}", at(m.x1, m.y1), at(m.x2, m.y2)),
            MarkKind::Text => format!(
                "the words \"{}\" at {}",
                crate::util::one_line(m.text.as_deref().unwrap_or("")),
                at(m.x1, m.y1)
            ),
        })
        .collect();
    format!("The user marked it in red: {}.", parts.join("; "))
}

fn stem_of(file: &str) -> String {
    Path::new(file)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| file.to_string())
}

fn version_name(stem: &str, n: u32) -> String {
    format!("{stem}.v{n}.png")
}

fn marks_name(stem: &str) -> String {
    format!("{stem}.marks.json")
}

/// Where a picture's marks are kept: `shot.marks.json`, or `shot.jpg.marks.json` when
/// another picture beside it, such as `shot.png`, already has the short name.
fn marks_file(dir: &Path, file: &str) -> String {
    let short = marks_name(&stem_of(file));
    let taken = fs::read(dir.join(&short))
        .ok()
        .and_then(|b| serde_json::from_slice::<Markup>(&b).ok())
        .is_some_and(|m| m.original != file);
    if taken { marks_name(file) } else { short }
}

/// `shot.v3.png` → 3, for the stem `shot`.
fn version_number(stem: &str, file: &str) -> Option<u32> {
    let rest = file.strip_prefix(stem)?.strip_prefix(".v")?;
    let n = rest.strip_suffix(".png")?;
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .then(|| n.parse().ok())
        .flatten()
}

/// Whether a file name looks like a saved version: `<stem>.v<n>.png`.
fn is_version(file: &str) -> bool {
    file.strip_suffix(".png")
        .and_then(|f| f.rsplit_once(".v"))
        .is_some_and(|(stem, _)| version_number(stem, file).is_some())
}

pub(crate) fn check_marks(marks: &[Mark]) -> Result<()> {
    if marks.is_empty() {
        return Err(Error::Invalid("There are no marks to save.".into()));
    }
    if marks.len() > MAX_MARKS {
        return Err(Error::Invalid(format!(
            "That's more than {MAX_MARKS} marks. Save some, then go on in a new version."
        )));
    }
    for m in marks {
        let nums = [m.x1, m.y1, m.x2, m.y2, m.width];
        if nums.iter().any(|v| !v.is_finite()) || !(0.5..=400.0).contains(&m.width) {
            return Err(Error::Invalid(
                "A mark has a position or size that isn't a number Inline can draw.".into(),
            ));
        }
        if parse_colour(&m.colour).is_none() {
            return Err(Error::Invalid(format!(
                "{} isn't a colour like #E5484D.",
                m.colour
            )));
        }
        match (&m.kind, &m.text) {
            (MarkKind::Text, Some(t)) if !t.trim().is_empty() && t.chars().count() <= MAX_TEXT => {}
            (MarkKind::Text, _) => {
                return Err(Error::Invalid(format!(
                    "A text mark needs words, up to {MAX_TEXT} characters."
                )));
            }
            _ => {}
        }
    }
    Ok(())
}

/// `#RRGGBB` as GDI+'s ARGB, fully opaque.
fn parse_colour(s: &str) -> Option<u32> {
    let hex = s.strip_prefix('#')?;
    (hex.len() == 6)
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
        .map(|rgb| 0xFF00_0000 | rgb)
}

/// An arrow's head: its tip and the two back corners, so an editor draws what gets saved.
pub fn arrow_head(m: &Mark) -> [(f32, f32); 3] {
    let (dx, dy) = (m.x2 - m.x1, m.y2 - m.y1);
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let (ux, uy) = (dx / len, dy / len);
    let head = (m.width * 4.0).max(12.0).min(len);
    let half = head * 0.5;
    let (bx, by) = (m.x2 - ux * head, m.y2 - uy * head);
    [
        (m.x2, m.y2),
        (bx - uy * half, by + ux * half),
        (bx + uy * half, by - ux * half),
    ]
}

/// Where an arrow's line stops, so its end hides under the head instead of poking out.
pub fn arrow_shaft_end(m: &Mark) -> (f32, f32) {
    let [tip, a, b] = arrow_head(m);
    let base = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    ((tip.0 + base.0) / 2.0, (tip.1 + base.1) / 2.0)
}

/// Flattens `marks` over the picture at `original` and returns the PNG, using `work` for
/// the file in between.
pub(crate) fn flatten_to_png(original: &Path, marks: &[Mark], work: &Path) -> Result<Vec<u8>> {
    let out = work.join(format!("{}.png", crate::util::new_id()));
    let png = flatten(original, marks, &out)
        .and_then(|_| fs::read(&out).map_err(|e| Error::io(out.display(), e)));
    let _ = fs::remove_file(&out);
    png
}

#[cfg(windows)]
fn flatten(original: &Path, marks: &[Mark], out: &Path) -> Result<()> {
    gdip::flatten(original, marks, out)
}

/// An image's width and height in pixels, read by Windows' own image library.
#[cfg(windows)]
pub fn image_size(path: &Path) -> Result<(u32, u32)> {
    gdip::size(path)
}

#[cfg(not(windows))]
pub fn image_size(_path: &Path) -> Result<(u32, u32)> {
    Err(Error::Invalid("Reading image sizes needs Windows.".into()))
}

#[cfg(not(windows))]
fn flatten(_original: &Path, _marks: &[Mark], _out: &Path) -> Result<()> {
    Err(Error::Invalid("Marking up images needs Windows.".into()))
}

/// GDI+ is part of Windows, so flattening needs no image crate.
#[cfg(windows)]
mod gdip {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::Graphics::GdiPlus::*;
    use windows_sys::core::GUID;

    use super::{Mark, MarkKind, arrow_head, arrow_shaft_end, parse_colour};
    use crate::{Error, Result};

    const PIXEL_FORMAT_32BPP_ARGB: i32 = 0x0026_200A;
    const PNG_ENCODER: GUID = GUID::from_u128(0x557c_f406_1a04_11d3_9a73_0000_f81e_f32e);
    /// The highlighter's opacity, out of 255.
    const HIGHLIGHT_ALPHA: u32 = 0x66;

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn ok(status: Status, what: &str) -> Result<()> {
        if status == Ok {
            Result::Ok(())
        } else {
            Err(Error::Invalid(format!(
                "Windows couldn't {what} (GDI+ status {status})."
            )))
        }
    }

    /// Frees GDI+ objects in reverse order, whatever happens.
    #[derive(Default)]
    struct Owned {
        token: usize,
        images: Vec<*mut GpImage>,
        graphics: Vec<*mut GpGraphics>,
        pens: Vec<*mut GpPen>,
        brushes: Vec<*mut GpBrush>,
        fonts: Vec<*mut GpFont>,
        families: Vec<*mut GpFontFamily>,
    }

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: every pointer was returned by a successful GDI+ create call during this
            // session and is freed exactly once, before GdiplusShutdown.
            unsafe {
                for p in self.fonts.drain(..) {
                    GdipDeleteFont(p);
                }
                for p in self.families.drain(..) {
                    GdipDeleteFontFamily(p);
                }
                for p in self.pens.drain(..) {
                    GdipDeletePen(p);
                }
                for p in self.brushes.drain(..) {
                    GdipDeleteBrush(p);
                }
                for p in self.graphics.drain(..) {
                    GdipDeleteGraphics(p);
                }
                for p in self.images.drain(..) {
                    GdipDisposeImage(p);
                }
                if self.token != 0 {
                    GdiplusShutdown(self.token);
                }
            }
        }
    }

    pub(super) fn size(path: &Path) -> Result<(u32, u32)> {
        let mut o = Owned::default();
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        let src_w = wide(path.as_os_str());
        // SAFETY: as in `flatten`: valid local out-pointers, a NUL-terminated path that
        // outlives the calls, and `Owned` frees the image and shuts GDI+ down once.
        unsafe {
            let mut startup_out = std::mem::zeroed::<GdiplusStartupOutput>();
            ok(
                GdiplusStartup(&mut o.token, &input, &mut startup_out),
                "start its image library",
            )?;
            let mut img: *mut GpImage = std::ptr::null_mut();
            ok(
                GdipLoadImageFromFile(src_w.as_ptr(), &mut img),
                "read the image",
            )?;
            o.images.push(img);
            let (mut w, mut h) = (0u32, 0u32);
            GdipGetImageWidth(img, &mut w);
            GdipGetImageHeight(img, &mut h);
            if w == 0 || h == 0 {
                return Err(Error::Invalid("That image is empty.".into()));
            }
            Result::Ok((w, h))
        }
    }

    pub(super) fn flatten(original: &Path, marks: &[Mark], out: &Path) -> Result<()> {
        let mut o = Owned::default();
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        let src_w = wide(original.as_os_str());
        let out_w = wide(out.as_os_str());
        // SAFETY: plain GDI+ flat-API calls. Every out-pointer is a valid local, strings are
        // NUL-terminated UTF-16 that outlive the calls, and `Owned` frees each object once.
        unsafe {
            let mut startup_out = std::mem::zeroed::<GdiplusStartupOutput>();
            ok(
                GdiplusStartup(&mut o.token, &input, &mut startup_out),
                "start its image library",
            )?;

            let mut src: *mut GpBitmap = std::ptr::null_mut();
            ok(
                GdipCreateBitmapFromFile(src_w.as_ptr(), &mut src),
                "read the image",
            )?;
            o.images.push(src as *mut GpImage);
            let (mut w, mut h) = (0u32, 0u32);
            GdipGetImageWidth(src as *mut GpImage, &mut w);
            GdipGetImageHeight(src as *mut GpImage, &mut h);
            if w == 0 || h == 0 || w > 30_000 || h > 30_000 {
                return Err(Error::Invalid(
                    "That image is empty or too big to mark up.".into(),
                ));
            }

            // Draw onto a fresh 32-bit copy: indexed PNGs and JPEGs can't be drawn on directly.
            let mut dst: *mut GpBitmap = std::ptr::null_mut();
            ok(
                GdipCreateBitmapFromScan0(
                    w as i32,
                    h as i32,
                    0,
                    PIXEL_FORMAT_32BPP_ARGB,
                    std::ptr::null(),
                    &mut dst,
                ),
                "make room for the marked-up copy",
            )?;
            o.images.push(dst as *mut GpImage);
            let mut g: *mut GpGraphics = std::ptr::null_mut();
            ok(
                GdipGetImageGraphicsContext(dst as *mut GpImage, &mut g),
                "draw on the copy",
            )?;
            o.graphics.push(g);
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(g, TextRenderingHintAntiAlias);
            GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
            ok(
                GdipDrawImageRectI(g, src as *mut GpImage, 0, 0, w as i32, h as i32),
                "copy the image",
            )?;

            for m in marks {
                let argb = parse_colour(&m.colour).unwrap_or(0xFFE5_484D);
                let (l, t) = (m.x1.min(m.x2), m.y1.min(m.y2));
                let (rw, rh) = ((m.x2 - m.x1).abs(), (m.y2 - m.y1).abs());
                match m.kind {
                    MarkKind::Arrow | MarkKind::Line | MarkKind::Box | MarkKind::Circle => {
                        let mut pen: *mut GpPen = std::ptr::null_mut();
                        ok(
                            GdipCreatePen1(argb, m.width, UnitPixel, &mut pen),
                            "make a pen",
                        )?;
                        o.pens.push(pen);
                        GdipSetPenStartCap(pen, LineCapRound);
                        GdipSetPenEndCap(pen, LineCapRound);
                        GdipSetPenLineJoin(pen, LineJoinRound);
                        match m.kind {
                            MarkKind::Line => {
                                GdipDrawLine(g, pen, m.x1, m.y1, m.x2, m.y2);
                            }
                            MarkKind::Arrow => {
                                let (ex, ey) = arrow_shaft_end(m);
                                GdipDrawLine(g, pen, m.x1, m.y1, ex, ey);
                                let mut brush: *mut GpSolidFill = std::ptr::null_mut();
                                ok(GdipCreateSolidFill(argb, &mut brush), "make a brush")?;
                                o.brushes.push(brush as *mut GpBrush);
                                let pts = arrow_head(m).map(|(x, y)| PointF { X: x, Y: y });
                                GdipFillPolygon(
                                    g,
                                    brush as *mut GpBrush,
                                    pts.as_ptr(),
                                    3,
                                    FillModeAlternate,
                                );
                            }
                            MarkKind::Box => {
                                GdipDrawRectangle(g, pen, l, t, rw, rh);
                            }
                            _ => {
                                GdipDrawEllipse(g, pen, l, t, rw, rh);
                            }
                        }
                    }
                    MarkKind::Highlight => {
                        let colour = (HIGHLIGHT_ALPHA << 24) | (argb & 0x00FF_FFFF);
                        let mut brush: *mut GpSolidFill = std::ptr::null_mut();
                        ok(GdipCreateSolidFill(colour, &mut brush), "make a brush")?;
                        o.brushes.push(brush as *mut GpBrush);
                        GdipFillRectangle(g, brush as *mut GpBrush, l, t, rw, rh);
                    }
                    MarkKind::Text => {
                        let text = m.text.as_deref().unwrap_or_default();
                        let mut family: *mut GpFontFamily = std::ptr::null_mut();
                        let name = wide(std::ffi::OsStr::new("Segoe UI"));
                        if GdipCreateFontFamilyFromName(
                            name.as_ptr(),
                            std::ptr::null_mut(),
                            &mut family,
                        ) != Ok
                        {
                            ok(
                                GdipGetGenericFontFamilySansSerif(&mut family),
                                "find a font",
                            )?;
                        }
                        o.families.push(family);
                        let mut font: *mut GpFont = std::ptr::null_mut();
                        ok(
                            GdipCreateFont(family, m.width, FontStyleBold, UnitPixel, &mut font),
                            "make the text's font",
                        )?;
                        o.fonts.push(font);
                        let mut brush: *mut GpSolidFill = std::ptr::null_mut();
                        ok(GdipCreateSolidFill(argb, &mut brush), "make a brush")?;
                        o.brushes.push(brush as *mut GpBrush);
                        let utf16: Vec<u16> = text.encode_utf16().collect();
                        let rect = RectF {
                            X: m.x1,
                            Y: m.y1,
                            Width: (w as f32 - m.x1).max(m.width),
                            Height: (h as f32 - m.y1).max(m.width),
                        };
                        GdipDrawString(
                            g,
                            utf16.as_ptr(),
                            utf16.len() as i32,
                            font,
                            &rect,
                            std::ptr::null(),
                            brush as *mut GpBrush,
                        );
                    }
                }
            }
            ok(
                GdipSaveImageToFile(
                    dst as *mut GpImage,
                    out_w.as_ptr(),
                    &PNG_ENCODER,
                    std::ptr::null(),
                ),
                "save the marked-up copy",
            )?;
        }
        Result::Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_names_round_trip() {
        assert_eq!(version_number("shot", "shot.v3.png"), Some(3));
        assert_eq!(version_number("shot", "shot.v.png"), None);
        assert_eq!(version_number("shot", "shot.vx.png"), None);
        assert_eq!(version_number("shot", "other.v1.png"), None);
        assert!(is_version("a.v1.png") && is_version("my.shot.v12.png"));
        assert!(!is_version("a.png") && !is_version("a.v1.jpg") && !is_version("av1.png"));
        assert_eq!(parse_colour("#E5484D"), Some(0xFFE5_484D));
        assert_eq!(parse_colour("E5484D"), None);
    }

    #[test]
    fn the_arrow_head_points_at_the_end() {
        let m = Mark {
            kind: MarkKind::Arrow,
            x1: 0.0,
            y1: 0.0,
            x2: 100.0,
            y2: 0.0,
            colour: MARK_RED.into(),
            width: 4.0,
            text: None,
        };
        let [tip, a, b] = arrow_head(&m);
        assert_eq!(tip, (100.0, 0.0));
        assert_eq!(a.0, 84.0);
        assert_eq!(b.0, 84.0);
        assert_eq!(a.1, -b.1);
        assert!(arrow_shaft_end(&m).0 < 100.0);
    }
}

#[cfg(test)]
mod words_for_agents {
    use super::*;

    fn mark(kind: MarkKind, x1: f32, y1: f32, x2: f32, y2: f32) -> Mark {
        Mark {
            kind,
            x1,
            y1,
            x2,
            y2,
            colour: MARK_RED.into(),
            width: 4.0,
            text: None,
        }
    }

    #[test]
    fn marks_read_as_parts_of_the_picture() {
        let words = marks_words(
            &[
                mark(MarkKind::Box, 600.0, 90.0, 400.0, 450.0),
                mark(MarkKind::Arrow, 100.0, 450.0, 500.0, 225.0),
            ],
            (1000, 900),
        );
        assert_eq!(
            words,
            "The user marked it in red: a box around 40-60% across and 10-50% down; \
             an arrow from 10% across, 50% down to 50% across, 25% down."
        );
    }
}
