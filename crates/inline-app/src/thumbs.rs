//! Thumbnail cache stored outside the vault in `%LOCALAPPDATA%\Inline\thumbs\`
//!. Rebuilt automatically when the source image's size or
//! modified time changes.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::UNIX_EPOCH;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat};

/// Maximum thumbnail dimensions (logical px × 2× headroom, fitted whole, never cropped).
pub const THUMB_MAX_W: u32 = 640;
pub const THUMB_MAX_H: u32 = 480;
const JPEG_QUALITY: u8 = 85;
/// The smaller copies' size (`ThumbCache::smaller`).
pub const SMALL_MAX_W: u32 = 256;
pub const SMALL_MAX_H: u32 = 192;

/// The folder of the Clipboard's copies.
pub const TILES: &str = "tiles";
/// A square copy's side (`ThumbCache::squares`): a sidebar cover at 200 % scaling, and more.
const SQUARE: u32 = 160;
/// A wide copy (`ThumbCache::wides`): the sidebar's width at 200 %, a little taller than drawn.
const WIDE: (u32, u32) = (520, 190);

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct ThumbCache {
    dir: PathBuf,
    /// The largest a copy may be, fitted whole.
    max: (u32, u32),
    /// Cut to exactly this shape instead: the part of the picture with the most colour.
    cut: bool,
}

impl Default for ThumbCache {
    fn default() -> Self {
        Self::new(Self::default_dir())
    }
}

impl ThumbCache {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            max: (THUMB_MAX_W, THUMB_MAX_H),
            cut: false,
        }
    }

    /// Copies at most 256 px wide, for pictures shown small, such as a zoomed-out board. A
    /// 640 px copy decodes to about 1.2 MB, a 256 px one to about 200 KB.
    pub fn smaller(&self) -> Self {
        Self {
            dir: self.dir.join("256"),
            max: (SMALL_MAX_W, SMALL_MAX_H),
            cut: false,
        }
    }

    /// Copies for the Clipboard's grid, no bigger than its tiles at 200 %. A folder of their
    /// own, since they leave memory with the page (`crate::pictures`).
    pub fn tiles(&self) -> Self {
        Self {
            dir: self.dir.join(TILES),
            max: (480, 360),
            cut: false,
        }
    }

    /// Square copies for the covers in the sidebar, filled to the edges.
    pub fn squares(&self) -> Self {
        Self {
            dir: self.dir.join("squares"),
            max: (SQUARE, SQUARE),
            cut: true,
        }
    }

    /// Wide copies for the covers of what's bookmarked.
    pub fn wides(&self) -> Self {
        Self {
            dir: self.dir.join("wides"),
            max: WIDE,
            cut: true,
        }
    }

    /// Copies big enough to look at one large, for what can't be drawn itself: a video.
    pub fn larger(&self) -> Self {
        Self {
            dir: self.dir.join("1600"),
            max: (1600, 1200),
            cut: false,
        }
    }

    /// `INLINE_THUMBS`, else a portable copy's `data\thumbs\`, else
    /// `%LOCALAPPDATA%\Inline\thumbs\`.
    pub fn default_dir() -> PathBuf {
        if let Some(v) = std::env::var_os("INLINE_THUMBS").filter(|v| !v.is_empty()) {
            return PathBuf::from(v);
        }
        if let Some(root) = inline_core::portable_root() {
            return inline_core::portable_data(&root).join("thumbs");
        }
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("USERPROFILE")
                    .map(|h| PathBuf::from(h).join("AppData").join("Local"))
            })
            .unwrap_or_else(std::env::temp_dir);
        base.join("Inline").join("thumbs")
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Checks whether a valid cached thumbnail already exists for `src` without decoding.
    pub fn lookup(&self, src: &Path) -> Option<PathBuf> {
        let key = cache_key(src)?;
        let jpg = self.dir.join(format!("{key}.jpg"));
        if jpg.is_file() {
            return Some(jpg);
        }
        let png = self.dir.join(format!("{key}.png"));
        if png.is_file() {
            return Some(png);
        }
        None
    }

    /// Ensures thumbnails exist for every source path in `sources`, building any cache
    /// misses in parallel across CPU cores. Returns `source -> thumb` (falling back to
    /// `source` if an image can't be decoded).
    pub fn ensure_all(&self, sources: &[PathBuf]) -> HashMap<PathBuf, PathBuf> {
        let mut out = HashMap::with_capacity(sources.len());
        let mut misses: Vec<(PathBuf, String)> = Vec::new();
        for src in sources {
            if out.contains_key(src) {
                continue;
            }
            if let Some(hit) = self.lookup(src) {
                out.insert(src.clone(), hit);
            } else if let Some(key) = cache_key(src) {
                // Insert placeholder so duplicate source paths aren't queued twice.
                out.insert(src.clone(), src.clone());
                misses.push((src.clone(), key));
            } else {
                out.insert(src.clone(), src.clone());
            }
        }
        if misses.is_empty() {
            return out;
        }
        let _ = fs::create_dir_all(&self.dir);
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, 8)
            .min(misses.len());
        if workers <= 1 {
            for (src, key) in misses {
                if let Some(built) = build_thumb(&self.dir, &src, &key, self.max, self.cut) {
                    out.insert(src, built);
                }
            }
            return out;
        }
        let chunk_size = misses.len().div_ceil(workers);
        let dir = &self.dir;
        let (max, cut) = (self.max, self.cut);
        let built: Vec<(PathBuf, PathBuf)> = std::thread::scope(|s| {
            let handles: Vec<_> = misses
                .chunks(chunk_size)
                .map(|chunk| {
                    s.spawn(move || {
                        let mut local = Vec::with_capacity(chunk.len());
                        for (src, key) in chunk {
                            if let Some(path) = build_thumb(dir, src, key, max, cut) {
                                local.push((src.clone(), path));
                            }
                        }
                        local
                    })
                })
                .collect();
            let mut all = Vec::with_capacity(misses.len());
            for h in handles {
                if let Ok(local) = h.join() {
                    all.extend(local);
                }
            }
            all
        });
        for (src, thumb) in built {
            out.insert(src, thumb);
        }
        out
    }
}

/// How tall a picture is for a width of 1, read from the file once. One that can't be read
/// counts as 3:2.
pub fn shape(path: &Path) -> f32 {
    static SHAPES: LazyLock<Mutex<HashMap<PathBuf, f32>>> = LazyLock::new(Mutex::default);
    let mut shapes = SHAPES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = shapes.get(path) {
        return *s;
    }
    let s = match image::image_dimensions(path) {
        Ok((w, h)) if w > 0 && h > 0 => h as f32 / w as f32,
        _ => 2.0 / 3.0,
    };
    shapes.insert(path.to_path_buf(), s);
    s
}

/// What to show for the first `most` different pictures, from each original and what stands
/// for it. A rule and a saved picture often share one, and a cover that shows it twice looks
/// broken. Originals are compared, since only some have a small copy yet, and read once.
pub fn different<'a>(
    pictures: impl IntoIterator<Item = (&'a Path, &'a Path)>,
    most: usize,
) -> Vec<PathBuf> {
    static PRINTS: LazyLock<Mutex<HashMap<PathBuf, u64>>> = LazyLock::new(Mutex::default);
    let mut prints = PRINTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for (path, shown) in pictures {
        if out.len() == most {
            break;
        }
        let print = prints.get(path).copied().or_else(|| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(&fs::read(path).ok()?, &mut h);
            let print = std::hash::Hasher::finish(&h);
            prints.insert(path.to_path_buf(), print);
            Some(print)
        });
        if let Some(print) = print {
            if seen.contains(&print) {
                continue;
            }
            seen.push(print);
        }
        out.push(shown.to_path_buf());
    }
    out
}

/// How much colour a picture has, from its small copy: about 0 for grey, 100 and more for a
/// lively one (Hasler and Suesstrunk's measure). Read once; 0 for one that can't be read.
pub fn colour(path: &Path) -> u32 {
    static COLOURS: LazyLock<Mutex<HashMap<PathBuf, u32>>> = LazyLock::new(Mutex::default);
    let known = || COLOURS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(c) = known().get(path) {
        return *c;
    }
    let c = image::open(path).map_or(0, |i| colour_of(&i.thumbnail(64, 64).to_rgb8()));
    known().insert(path.to_path_buf(), c);
    c
}

fn colour_of(i: &image::RgbImage) -> u32 {
    let n = f64::from(i.width() * i.height()).max(1.0);
    let sides: Vec<(f64, f64)> = i
        .pixels()
        .map(|p| {
            let [r, g, b] = p.0.map(f64::from);
            (r - g, (r + g) / 2.0 - b)
        })
        .collect();
    let mean = |f: fn(&(f64, f64)) -> f64| sides.iter().map(f).sum::<f64>() / n;
    let (a, b) = (mean(|s| s.0), mean(|s| s.1));
    let (aa, bb) = (mean(|s| s.0 * s.0), mean(|s| s.1 * s.1));
    let spread = (aa - a * a + bb - b * b).max(0.0).sqrt();
    (spread + 0.3 * (a * a + b * b).sqrt()) as u32
}

/// Videos get a still of their first frame instead of a scaled copy.
const VIDEOS: [&str; 6] = ["mp4", "webm", "mov", "mkv", "avi", "m4v"];

fn build_thumb(dir: &Path, src: &Path, key: &str, max: (u32, u32), cut: bool) -> Option<PathBuf> {
    let _ = fs::create_dir_all(dir);
    let video = src
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEOS.contains(&e.to_ascii_lowercase().as_str()));
    let img = if video {
        crate::platform::video_still(src, max.0.max(max.1))?
    } else {
        image::open(src).ok()?
    };
    let (w, h) = img.dimensions();
    let thumb = if cut {
        liveliest(&img, max)
    } else if w > max.0 || h > max.1 {
        img.resize(max.0, max.1, FilterType::Triangle)
    } else {
        img
    };
    let transparent = has_transparency(&thumb);
    let ext = if transparent { "png" } else { "jpg" };
    let dest = dir.join(format!("{key}.{ext}"));
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{key}.{}.{seq}.tmp", std::process::id()));
    let write_res = (|| -> std::io::Result<()> {
        let file = fs::File::create(&tmp)?;
        let mut writer = BufWriter::new(file);
        if transparent {
            thumb
                .write_to(&mut writer, ImageFormat::Png)
                .map_err(std::io::Error::other)?;
        } else {
            let rgb = thumb.to_rgb8();
            let mut enc = JpegEncoder::new_with_quality(&mut writer, JPEG_QUALITY);
            enc.encode_image(&rgb).map_err(std::io::Error::other)?;
        }
        Ok(())
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&tmp);
        return None;
    }
    if fs::rename(&tmp, &dest).is_err() {
        // Another worker may have finished the same key first.
        let _ = fs::remove_file(&tmp);
        if !dest.is_file() {
            return None;
        }
    }
    Some(dest)
}

/// The part of this shape with the most colour, out of five along the way the picture is longer
/// than it. The middle wins when they're alike, since that's where most have their subject.
fn liveliest(img: &DynamicImage, (w, h): (u32, u32)) -> DynamicImage {
    let (iw, ih) = img.dimensions();
    let scale = (w as f32 / iw.max(1) as f32).max(h as f32 / ih.max(1) as f32);
    let whole = |side: u32, least: u32| ((side as f32 * scale).round() as u32).max(least);
    let small = img.resize_exact(whole(iw, w), whole(ih, h), FilterType::Triangle);
    let (over_x, over_y) = (small.width() - w, small.height() - h);
    let cut = |step: u32| small.crop_imm(over_x * step / 4, over_y * step / 4, w, h);
    [2, 1, 3, 0, 4]
        .into_iter()
        .map(|step| {
            let piece = cut(step);
            let far = step.abs_diff(2) as f32;
            let colour = colour_of(&piece.to_rgb8()) as f32;
            (colour * (1.0 - 0.1 * far), piece)
        })
        .reduce(|best, next| if next.0 > best.0 { next } else { best })
        .map_or_else(|| cut(2), |(_, piece)| piece)
}

fn has_transparency(img: &DynamicImage) -> bool {
    if !img.color().has_alpha() {
        return false;
    }
    let rgba = img.to_rgba8();
    rgba.pixels().any(|p| p.0[3] < 255)
}

/// Stable 128-bit FNV-1a key over normalized path, byte length, modified timestamp and max size.
fn cache_key(src: &Path) -> Option<String> {
    let meta = fs::metadata(src).ok()?;
    if !meta.is_file() {
        return None;
    }
    let len = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let norm = src
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();

    // 64-bit FNV-1a offset basis and prime (in decimal so the test for raw colours ignores them).
    let mut h1: u64 = 14_695_981_039_346_656_037;
    let mut h2: u64 = 9_521_210_112_947_264_740;
    let mix = |h1: &mut u64, h2: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h1 ^= u64::from(b);
            *h1 = h1.wrapping_mul(1_099_511_628_211);
            *h2 = h2.wrapping_mul(1_099_511_628_211);
            *h2 ^= u64::from(b);
        }
    };
    mix(&mut h1, &mut h2, norm.as_bytes());
    mix(&mut h1, &mut h2, &len.to_le_bytes());
    mix(&mut h1, &mut h2, &mtime.to_le_bytes());
    mix(&mut h1, &mut h2, &THUMB_MAX_W.to_le_bytes());
    mix(&mut h1, &mut h2, &THUMB_MAX_H.to_le_bytes());
    Some(format!("{h1:016x}{h2:016x}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};

    fn make_png(path: &Path, w: u32, h: u32, alpha: u8) {
        let img = ImageBuffer::from_fn(w, h, |x, y| {
            Rgba([(x % 255) as u8, (y % 255) as u8, 128, alpha])
        });
        img.save(path).unwrap();
    }

    #[test]
    fn a_picture_kept_twice_counts_once() {
        let dir = tempfile::tempdir().unwrap();
        let put = |name: &str, body: &str| {
            let p = dir.path().join(name);
            fs::write(&p, body).unwrap();
            p
        };
        let (a, again, b) = (put("a", "dunes"), put("b", "dunes"), put("c", "metal"));
        let (small, gone) = (dir.path().join("small"), dir.path().join("gone"));
        let all: [(&Path, &Path); 4] = [(&a, &small), (&again, &again), (&b, &b), (&gone, &gone)];
        assert_eq!(different(all, 3), [small.clone(), b.clone(), gone.clone()]);
        assert_eq!(different(all, 1), [small]);
    }

    #[test]
    fn builds_caches_and_rebuilds_when_source_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("shot.png");
        let cache = ThumbCache::new(tmp.path().join("thumbs"));
        make_png(&src, 1280, 800, 255);

        assert!(cache.lookup(&src).is_none());
        let first = cache.ensure_all(std::slice::from_ref(&src))[&src].clone();
        assert!(first.starts_with(cache.dir()));
        assert_eq!(first.extension().and_then(|e| e.to_str()), Some("jpg"));
        let thumb_img = image::open(&first).unwrap();
        // Preserves 16:10 aspect ratio without cropping.
        assert_eq!(thumb_img.dimensions(), (640, 400));

        // Second lookup hits cache directly.
        assert_eq!(cache.lookup(&src).as_ref(), Some(&first));

        // Changing the source image rebuilds a new thumbnail under a new key.
        make_png(&src, 800, 600, 120);
        let second = cache.ensure_all(std::slice::from_ref(&src))[&src].clone();
        assert_ne!(first, second);
        assert_eq!(second.extension().and_then(|e| e.to_str()), Some("png"));
        let thumb2 = image::open(&second).unwrap();
        assert_eq!(thumb2.dimensions(), (640, 480));
    }

    #[test]
    fn a_cut_copy_takes_the_liveliest_part() {
        let mut wide = image::RgbImage::from_pixel(1000, 200, image::Rgb([90, 90, 90]));
        for x in 780..1000 {
            for y in 0..200 {
                let c = if (x + y) % 40 < 20 {
                    [240, 60, 20]
                } else {
                    [20, 90, 240]
                };
                wide.put_pixel(x, y, image::Rgb(c));
            }
        }
        let got = liveliest(&DynamicImage::ImageRgb8(wide), (40, 40));
        assert_eq!(got.dimensions(), (40, 40));
        assert!(colour_of(&got.to_rgb8()) > 60);
        // All alike: the middle.
        let grey = image::RgbImage::from_fn(300, 100, |x, _| image::Rgb([(x / 2) as u8; 3]));
        let got = liveliest(&DynamicImage::ImageRgb8(grey), (100, 100)).to_rgb8();
        assert_eq!(got.get_pixel(0, 0).0, [50; 3]);
    }
}
