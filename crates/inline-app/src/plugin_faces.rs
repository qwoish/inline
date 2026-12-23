//! What the plugins' cards show: your own accounts, the last pictures you copied and the last
//! recording. Read and drawn off the main thread, while a page with the cards is showing.

use std::path::{Path, PathBuf};

use image::{Rgba, RgbaImage, imageops::FilterType};
use inline_core::{MyAccount, Vault, clock_words, mp4_seconds, recordings};

use crate::assets;
use crate::thumbs::ThumbCache;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Faces {
    /// Up to three.
    pub accounts: Vec<MyAccount>,
    /// The names of some skills: the ones linked to profiles first.
    pub skills: Vec<String>,
    /// The last three pictures copied, fanned out like photos: one picture, see-through
    /// round them.
    pub copies: Option<PathBuf>,
    /// A still of the last recording, or our own picture.
    pub recording: Option<PathBuf>,
    /// How long that recording is: `0:16`.
    pub length: String,
    /// What a cleaned picture and a snip show until there's one of yours.
    pub arch: Option<PathBuf>,
    pub dunes: Option<PathBuf>,
    /// The last colours you picked, or some of our own.
    pub colours: Vec<[u8; 3]>,
}

/// The dunes' own colours, until you've picked some.
const DUNES: [[u8; 3]; 5] = [
    [0x2F, 0x3B, 0x4C],
    [0x7A, 0x6A, 0x5D],
    [0xB9, 0x8B, 0x5E],
    [0xD9, 0xB3, 0x82],
    [0xEF, 0xDD, 0xC0],
];

impl Faces {
    /// Slow: reads the vault and the Videos folder, and makes pictures that aren't there yet.
    pub fn read(vault: &Vault, thumbs: &ThumbCache, videos: &Path) -> Self {
        let own = |name: &str, bytes: &[u8]| {
            let at = thumbs.dir().join("own").join(name);
            let there = at.metadata().is_ok_and(|m| m.len() == bytes.len() as u64);
            if !there {
                std::fs::create_dir_all(at.parent()?).ok()?;
                std::fs::write(&at, bytes).ok()?;
            }
            Some(at)
        };
        let dunes = own("dunes.webp", assets::PICTURE_DUNES);
        let last = recordings(videos).into_iter().next().and_then(|r| {
            let still = thumbs.ensure_all(std::slice::from_ref(&r.path));
            let still = still.get(&r.path).filter(|s| **s != r.path)?.clone();
            Some((still, mp4_seconds(&r.path).map(clock_words)))
        });
        let (recording, length) = match last {
            Some((still, length)) => (Some(still), length.unwrap_or_default()),
            None => (dunes.clone(), "0:16".into()),
        };
        let copied: Vec<PathBuf> = vault.clips().into_iter().take(3).map(|c| c.path).collect();
        Self {
            accounts: vault
                .my_accounts()
                .unwrap_or_default()
                .into_iter()
                .take(3)
                .collect(),
            skills: some_skills(vault),
            copies: fanned(thumbs, &copied),
            recording,
            length,
            colours: some_colours(vault),
            arch: own("arch.webp", assets::PICTURE_ARCH),
            dunes,
        }
    }
}

/// Five for the Colours card.
fn some_colours(vault: &Vault) -> Vec<[u8; 3]> {
    let mine = vault.colours().unwrap_or_default();
    let mine: Vec<[u8; 3]> = mine.iter().take(5).map(|c| c.parts()).collect();
    match mine.len() {
        0..3 => DUNES.into(),
        _ => mine,
    }
}

/// Up to four names for the Skills card.
fn some_skills(vault: &Vault) -> Vec<String> {
    let mut all = vault.skills().unwrap_or_default();
    all.sort_by_key(|s| (s.profiles.is_empty(), s.group != "Design"));
    all.into_iter().take(4).map(|s| s.name).collect()
}

/// The fan's size, and a card's in it, at 200 % scaling and a bit.
const FAN: (u32, u32) = (800, 400);
const CARD: (f32, f32) = (380.0, 235.0);
/// Where each card's middle is, and how far it's turned: the oldest first.
const PLACES: [(f32, f32, f32); 3] = [
    (233.0, 190.0, -7.0),
    (390.0, 165.0, 2.0),
    (566.0, 205.0, 8.0),
];

/// The fan of these pictures, newest first; made once for the same ones.
fn fanned(thumbs: &ThumbCache, newest_first: &[PathBuf]) -> Option<PathBuf> {
    if newest_first.is_empty() {
        return None;
    }
    let small = thumbs.ensure_all(newest_first);
    let from: Vec<&PathBuf> = newest_first.iter().filter_map(|p| small.get(p)).collect();
    let mut name = String::new();
    for p in &from {
        // Each copy's name already stands for the picture's place, size and time.
        name.push_str(
            &p.file_stem()?
                .to_string_lossy()
                .chars()
                .take(12)
                .collect::<String>(),
        );
    }
    let at = thumbs.dir().join("fanned").join(format!("{name}.png"));
    if at.is_file() {
        return Some(at);
    }
    let mut out = RgbaImage::new(FAN.0, FAN.1);
    // With fewer than three, the front places are the ones used.
    let places = &PLACES[PLACES.len().saturating_sub(from.len())..];
    for (path, place) in from.iter().rev().zip(places) {
        if let Ok(picture) = image::open(path) {
            let (w, h) = (CARD.0 as u32, CARD.1 as u32);
            let card = picture
                .resize_to_fill(w, h, FilterType::Triangle)
                .to_rgba8();
            lay(&mut out, &card, *place);
        }
    }
    let dir = at.parent()?;
    // The ones from pictures copied before aren't wanted again.
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).ok()?;
    let made = dir.join(format!("{}.tmp", std::process::id()));
    out.save_with_format(&made, image::ImageFormat::Png).ok()?;
    std::fs::rename(&made, &at).ok()?;
    Some(at)
}

/// How far a point is outside a box with round corners, `half` its size from the middle;
/// inside is below zero.
fn outside(x: f32, y: f32, half: (f32, f32), round: f32) -> f32 {
    let (dx, dy) = (x.abs() - half.0 + round, y.abs() - half.1 + round);
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - round
}

/// Lays a picture down turned, with round corners, a thin light edge and a soft shadow.
fn lay(out: &mut RgbaImage, card: &RgbaImage, (cx, cy, turn): (f32, f32, f32)) {
    const ROUND: f32 = 17.0;
    const SOFT: f32 = 34.0;
    let (sin, cos) = turn.to_radians().sin_cos();
    let half = (card.width() as f32 / 2.0, card.height() as f32 / 2.0);
    for (px, py, dot) in out.enumerate_pixels_mut() {
        // Where this dot is on the card, were it not turned.
        let seen = |down: f32| {
            let (x, y) = (px as f32 + 0.5 - cx, py as f32 + 0.5 - cy - down);
            (x * cos + y * sin, y * cos - x * sin)
        };
        let (x, y) = seen(14.0);
        let far = outside(x, y, half, ROUND);
        let shade = 1.0 - ((far + SOFT * 0.5) / (SOFT * 1.5)).clamp(0.0, 1.0);
        over(dot, [0.0; 3], shade * shade * 0.55);
        let (x, y) = seen(0.0);
        let far = outside(x, y, half, ROUND);
        let covers = (0.5 - far).clamp(0.0, 1.0);
        if covers > 0.0 {
            over(
                dot,
                between(card, x + half.0 - 0.5, y + half.1 - 0.5),
                covers,
            );
            let edge = (1.0 - (far + 1.5).abs() / 1.5).clamp(0.0, 1.0);
            over(dot, [255.0; 3], covers * edge * 0.16);
        }
    }
}

/// The colour between four dots.
fn between(from: &RgbaImage, x: f32, y: f32) -> [f32; 3] {
    let (mx, my) = (from.width() - 1, from.height() - 1);
    let (x, y) = (x.clamp(0.0, mx as f32), y.clamp(0.0, my as f32));
    let (x0, y0) = (x as u32, y as u32);
    let (fx, fy) = (x.fract(), y.fract());
    let at = |x: u32, y: u32| from.get_pixel(x.min(mx), y.min(my)).0.map(f32::from);
    let (a, b, c, d) = (
        at(x0, y0),
        at(x0 + 1, y0),
        at(x0, y0 + 1),
        at(x0 + 1, y0 + 1),
    );
    std::array::from_fn(|i| {
        (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy
    })
}

/// Paints a colour over a dot that may be see-through.
fn over(dot: &mut Rgba<u8>, colour: [f32; 3], strength: f32) {
    if strength <= 0.0 {
        return;
    }
    let under = f32::from(dot.0[3]) / 255.0 * (1.0 - strength);
    let all = strength + under;
    for (to, from) in dot.0.iter_mut().zip(colour) {
        *to = ((from * strength + f32::from(*to) * under) / all).round() as u8;
    }
    dot.0[3] = (all * 255.0).round() as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_fanned_and_see_through_round_them() {
        let tmp = tempfile::tempdir().unwrap();
        let pictures: Vec<PathBuf> = [[200, 0, 0], [0, 200, 0], [0, 0, 200]]
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let at = tmp.path().join(format!("{i}.png"));
                let [r, g, b] = *c;
                RgbaImage::from_pixel(64, 40, Rgba([r, g, b, 255]))
                    .save(&at)
                    .unwrap();
                at
            })
            .collect();
        let thumbs = ThumbCache::new(tmp.path().join("thumbs"));
        let at = fanned(&thumbs, &pictures).unwrap();
        let made = image::open(&at).unwrap().to_rgba8();
        let near = |x: f32, y: f32, want: [u8; 3]| {
            let p = made.get_pixel(x as u32, y as u32).0;
            assert_eq!(p[3], 255);
            assert!((0..3).all(|i| p[i].abs_diff(want[i]) < 8), "{p:?} {want:?}");
        };
        // The newest in front, at the right.
        near(PLACES[2].0, PLACES[2].1, [200, 0, 0]);
        near(PLACES[0].0 - 100.0, PLACES[0].1, [0, 0, 200]);
        assert_eq!(made.get_pixel(1, 1).0[3], 0);
        assert_eq!(fanned(&thumbs, &pictures), Some(at));
        assert_eq!(fanned(&thumbs, &[]), None);
    }
}
