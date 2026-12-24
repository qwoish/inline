//! The little animal each agent is drawn as: 24 by 24 dots, drawn here
//! from a kind and what it's doing, so there are no pictures to ship. Each dot is a whole
//! number of the screen's own, so the edges stay sharp at every scaling.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use gpui::{Bounds, Corners, IntoElement, RenderImage, Styled, canvas, point, px, size};

use crate::theme::{self, Palette, ThemeMode};

/// A figure's own size in dots.
const DOTS: usize = 24;
/// The picture is wider and higher than the figure: its bubble floats beside it.
const WIDE: usize = 33;
const HIGH: usize = 26;
/// Dots over the figure for its bubble.
const OVER: i32 = 3;

type Dot = u32;
const INK: Dot = 0x1c1a1f;

/// What an agent is doing, as its figure shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pose {
    /// Behind a laptop.
    Working,
    /// Waving, with a bubble.
    Asking,
    /// Asleep until a message wakes it.
    Waiting,
    /// Holding up what it did.
    Finished,
    /// Asleep: it left without saying it was done.
    Gone,
}

#[derive(Clone, Copy, PartialEq)]
enum Ears {
    Cat,
    Tufts,
    Frog,
    Long,
    Round,
    Big,
    Curl,
    Folded,
    None,
}

/// An animal's colours and parts. 0 is none.
#[derive(Clone, Copy)]
struct Look {
    fur: Dot,
    dark: Dot,
    light: Dot,
    ears: Ears,
    nose: Dot,
    inner: Dot,
    beak: Dot,
    bill: Dot,
    mouth: Dot,
    /// Rings round the eyes, or patches.
    rings: Dot,
    /// A light face.
    face: bool,
    muzzle: Dot,
    tail: bool,
    stripes: bool,
}

const PLAIN: Look = Look {
    fur: 0,
    dark: 0,
    light: 0,
    ears: Ears::None,
    nose: 0,
    inner: 0,
    beak: 0,
    bill: 0,
    mouth: 0,
    rings: 0,
    face: false,
    muzzle: 0,
    tail: false,
    stripes: false,
};

fn look(kind: &str) -> Look {
    match kind {
        "owl" => Look {
            fur: 0x8a6a4f,
            dark: 0x6a4f3a,
            light: 0xd9c3a0,
            ears: Ears::Tufts,
            beak: 0xe0a83e,
            rings: 0xead9bb,
            ..PLAIN
        },
        "frog" => Look {
            fur: 0x6fa35a,
            dark: 0x527e42,
            light: 0xc5dca4,
            ears: Ears::Frog,
            mouth: 0x3f6233,
            ..PLAIN
        },
        "rabbit" => Look {
            fur: 0xe4dcd2,
            dark: 0xc2b7ab,
            light: 0xf8f4ee,
            ears: Ears::Long,
            nose: 0xd98c93,
            inner: 0xe0aeb0,
            ..PLAIN
        },
        "bear" => Look {
            fur: 0x7a5547,
            dark: 0x5c3e33,
            light: 0xc7a086,
            ears: Ears::Round,
            nose: 0x33221c,
            inner: 0xc7a086,
            muzzle: 0xc7a086,
            ..PLAIN
        },
        "penguin" => Look {
            fur: 0x46536e,
            dark: 0x333d53,
            light: 0xeef0f3,
            beak: 0xe8a13c,
            face: true,
            ..PLAIN
        },
        "mouse" => Look {
            fur: 0xa99bb8,
            dark: 0x877a96,
            light: 0xded5e6,
            ears: Ears::Big,
            nose: 0xcf7f92,
            inner: 0xd9aebf,
            ..PLAIN
        },
        "duck" => Look {
            fur: 0xe3c254,
            dark: 0xbf9f3b,
            light: 0xf3dd8c,
            ears: Ears::Curl,
            bill: 0xde8a3b,
            ..PLAIN
        },
        "fox" => Look {
            fur: 0xb5563c,
            dark: 0x8c3f2b,
            light: 0xf3e6d8,
            ears: Ears::Cat,
            nose: 0x33221c,
            inner: 0x33221c,
            muzzle: 0xf3e6d8,
            tail: true,
            ..PLAIN
        },
        "panda" => Look {
            fur: 0xeceae6,
            dark: 0x3a3840,
            light: 0xffffff,
            ears: Ears::Round,
            nose: 0x33303a,
            inner: 0x3a3840,
            rings: 0x4a4852,
            ..PLAIN
        },
        "pig" => Look {
            fur: 0xe0a3a8,
            dark: 0xc07f86,
            light: 0xf1c9cb,
            ears: Ears::Folded,
            inner: 0xc07f86,
            bill: 0xcd878e,
            ..PLAIN
        },
        "koala" => Look {
            fur: 0x8f9bab,
            dark: 0x6f7a89,
            light: 0xdfe4ea,
            ears: Ears::Big,
            nose: 0x33363f,
            inner: 0xdfe4ea,
            muzzle: 0x33363f,
            ..PLAIN
        },
        // A cat, also for a kind this Inline doesn't know.
        _ => Look {
            fur: 0x8d8f99,
            dark: 0x6d6f79,
            light: 0xc9cad1,
            ears: Ears::Cat,
            nose: 0xd98c93,
            inner: 0xd98c93,
            tail: true,
            stripes: true,
            ..PLAIN
        },
    }
}

/// The dots of one picture.
struct Sheet(Vec<Option<Dot>>);

impl Sheet {
    fn dot(&mut self, x: i32, y: i32, c: Dot) {
        let y = y + OVER;
        if x >= 0 && y >= 0 && (x as usize) < WIDE && (y as usize) < HIGH {
            self.0[y as usize * WIDE + x as usize] = Some(c);
        }
    }
    fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: Dot) {
        for j in 0..h {
            for i in 0..w {
                self.dot(x + i, y + j, c);
            }
        }
    }
    /// A box without its corner dots.
    fn soft(&mut self, x: i32, y: i32, w: i32, h: i32, c: Dot) {
        self.fill(x + 1, y, w - 2, h, c);
        self.fill(x, y + 1, w, h - 2, c);
    }
    fn dots(&mut self, at: &[(i32, i32)], c: Dot) {
        for (x, y) in at {
            self.dot(*x, *y, c);
        }
    }
    /// Rows of marks, each letter a colour.
    fn stamp(&mut self, x: i32, y: i32, rows: &[&str], colour: impl Fn(char) -> Option<Dot>) {
        for (j, row) in rows.iter().enumerate() {
            for (i, ch) in row.chars().enumerate() {
                if let Some(c) = colour(ch) {
                    self.dot(x + i as i32, y + j as i32, c);
                }
            }
        }
    }
}

const BUBBLE: [&str; 11] = [
    ".#######.",
    "#########",
    "####r####",
    "####r####",
    "####r####",
    "#########",
    "####r####",
    "#########",
    ".#######.",
    "..##.....",
    "..#......",
];
const ASLEEP: [&str; 4] = ["####", "..#.", ".#..", "####"];

/// One of a figure's two pictures. `second` is the other one of its little movement.
fn draw(kind: &str, pose: Pose, second: bool, night: bool) -> Sheet {
    let p = look(kind);
    let mut s = Sheet(vec![None; WIDE * HIGH]);
    let asleep = matches!(pose, Pose::Waiting | Pose::Gone);
    let f = i32::from(second);
    let dy = match pose {
        Pose::Asking => -f,
        Pose::Working => f,
        Pose::Finished => 0,
        Pose::Waiting | Pose::Gone => 6,
    };
    // Its tail and body.
    if asleep {
        s.soft(3, 15, 18, 8, p.fur);
        s.fill(3, 21, 18, 1, p.dark);
        if p.tail {
            s.fill(13, 20, 8, 2, p.dark);
        }
    } else {
        if p.tail {
            s.fill(17, 19, 3, 2, p.dark);
            s.fill(19, 16 - f, 2, 4 + f, p.dark);
            s.dot(20, 15 - f, p.dark);
        }
        let feet = [p.bill, p.beak, p.dark].into_iter().find(|c| *c != 0);
        s.soft(7, 14 + dy, 10, 8 - dy, p.fur);
        s.fill(9, 16 + dy, 6, 5 - dy, p.light);
        s.fill(7, 18, 1, 3, p.dark);
        s.fill(16, 18, 1, 3, p.dark);
        s.fill(7, 22, 4, 1, feet.unwrap_or(p.dark));
        s.fill(13, 22, 4, 1, feet.unwrap_or(p.dark));
    }
    let y = 5 + dy;
    match p.ears {
        Ears::Cat => {
            for (a, b, c, inner) in [(5, 5, 5, 6), (15, 16, 17, 17)] {
                s.fill(a, y - 1, 4, 2, p.fur);
                s.fill(b, y - 2, 3, 1, p.fur);
                s.fill(c, y - 3, 2, 1, p.fur);
                s.dot(inner, y - 1, p.inner);
            }
        }
        Ears::Tufts => {
            s.fill(5, y - 1, 3, 2, p.dark);
            s.fill(16, y - 1, 3, 2, p.dark);
            s.dots(&[(5, y - 2), (18, y - 2)], p.dark);
        }
        Ears::Frog => {
            s.soft(5, y - 2, 5, 5, p.fur);
            s.soft(14, y - 2, 5, 5, p.fur);
        }
        Ears::Long => {
            let t = if asleep { 2 } else { 0 };
            for x in [7, 13] {
                s.soft(x, y - 6 + t, 4, 8, p.fur);
                s.fill(x + 1, y - 4 + t, 2, 5, p.inner);
            }
        }
        Ears::Round => {
            for (x, in_x) in [(4, 6), (15, 16)] {
                // A panda's are dark all over.
                let fur = if p.inner == p.dark { p.dark } else { p.fur };
                s.soft(x, y - 2, 5, 4, fur);
                s.fill(in_x, y - 1, 2, 2, p.inner);
            }
        }
        Ears::Big => {
            for (x, in_x) in [(2, 4), (15, 17)] {
                s.soft(x, y - 3, 7, 7, p.fur);
                s.soft(in_x, y - 1, 3, 4, p.inner);
            }
        }
        Ears::Curl => {
            s.fill(11, y - 2, 2, 2, p.fur);
            s.dot(13, y - 3, p.fur);
        }
        // Drawn after the head, which they hang over.
        Ears::Folded | Ears::None => {}
    }
    // Its head.
    s.soft(5, y, 14, 10, p.fur);
    s.fill(6, y + 9, 12, 1, p.dark);
    if p.ears == Ears::Folded {
        for (x, tip) in [(4, 4), (15, 18)] {
            s.fill(x, y - 1, 5, 2, p.dark);
            s.fill(tip, y + 1, 2, 2, p.dark);
        }
    }
    if p.stripes {
        s.fill(9, y, 1, 2, p.dark);
        s.fill(11, y, 2, 3, p.dark);
        s.fill(14, y, 1, 2, p.dark);
    }
    if p.face {
        s.soft(6, y + 3, 6, 6, p.light);
        s.soft(12, y + 3, 6, 6, p.light);
        s.fill(8, y + 5, 8, 4, p.light);
    }
    if p.rings != 0 {
        s.soft(6, y + 2, 6, 6, p.rings);
        s.soft(12, y + 2, 6, 6, p.rings);
        // Dark patches stay apart; an owl's rings meet.
        if p.rings < 0x80_0000 {
            s.fill(11, y + 2, 2, 6, p.fur);
        }
    }
    if p.muzzle != 0 && p.muzzle != p.nose {
        s.soft(9, y + 6, 6, 4, p.muzzle);
    }
    // Its eyes: a frog's are on top.
    let (ey, left, right) = if p.ears == Ears::Frog {
        (y, 7, 16)
    } else {
        (y + 4, 8, 14)
    };
    // On dark patches the lines of a closed eye would be lost.
    let line = if p.rings != 0 && p.rings < 0x80_0000 {
        0xeceae6
    } else {
        INK
    };
    for x in [left, right] {
        match pose {
            _ if asleep => s.fill(x, ey + 1, 2, 1, line),
            Pose::Finished => s.dots(&[(x, ey + 1), (x + 1, ey), (x + 2, ey + 1)], line),
            _ => {
                s.fill(x, ey, 2, 3, INK);
                s.dot(x + 1, ey + i32::from(pose == Pose::Working), 0xffffff);
            }
        }
    }
    // Its nose, beak or mouth.
    if p.nose != 0 && p.muzzle == p.nose {
        s.soft(11, y + 4, 2, 4, p.nose);
        s.fill(11, y + 4, 2, 4, p.nose);
    } else if p.nose != 0 {
        s.fill(11, y + 6, 2, 1, p.nose);
        s.dots(
            &[(10, y + 8), (13, y + 8), (11, y + 7), (12, y + 7)],
            p.dark,
        );
    }
    if p.beak != 0 {
        s.fill(11, y + 6, 2, 2, p.beak);
    }
    if p.bill != 0 {
        s.soft(9, y + 6, 6, 3, p.bill);
        if p.inner != 0 {
            s.dots(&[(10, y + 7), (13, y + 7)], 0x8f4f57);
        }
    }
    if p.mouth != 0 {
        s.fill(8, y + 6, 8, 1, p.mouth);
        s.dots(&[(7, y + 5), (16, y + 5)], p.mouth);
    }
    match pose {
        Pose::Working => {
            s.fill(5, 16, 14, 6, 0x4b4d55);
            s.fill(5, 16, 14, 1, 0x8f929c);
            s.fill(11, 18, 2, 2, 0xc9cbd2);
            s.fill(4, 22, 16, 1, 0x74767f);
            s.fill(5 - f, 20, 2, 2, p.fur);
            s.fill(18 + f, 20, 2, 2, p.fur);
        }
        Pose::Asking => {
            s.fill(17, 13 + dy, 3, 2, p.fur);
            s.fill(19, 10 + dy - f, 2, 4, p.fur);
            let (paper, mark) = if night {
                (0xf4f4f4, 0xc2453f)
            } else {
                (0x2a2a2a, 0xff8a80)
            };
            s.stamp(23, -2 - f, &BUBBLE, |c| match c {
                '#' => Some(paper),
                'r' => Some(mark),
                _ => None,
            });
        }
        Pose::Finished => {
            s.fill(8, 15, 8, 7, 0xf1efe9);
            s.fill(8, 21, 8, 1, 0xcbc8c0);
            let tick = [
                (10, 17),
                (10, 18),
                (11, 18),
                (11, 19),
                (12, 18),
                (13, 17),
                (14, 16),
            ];
            s.dots(&tick, 0x4e9a62);
            s.fill(7, 17, 2, 2, p.fur);
            s.fill(15, 18, 2, 2, p.fur);
        }
        Pose::Waiting => {
            let grey = if night { 0xa6a6a6 } else { 0x5e5e5e };
            s.stamp(20, 3 - f, &ASLEEP, |c| (c == '#').then_some(grey));
        }
        Pose::Gone => {}
    }
    s
}

/// A picture for the screen, each dot `dot` of its own wide.
fn picture(sheet: &Sheet, dot: usize) -> Option<RenderImage> {
    let (w, h) = (WIDE * dot, HIGH * dot);
    let mut bytes = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            // GPUI wants blue first.
            bytes.extend_from_slice(&match sheet.0[(y / dot) * WIDE + x / dot] {
                Some(c) => [c as u8, (c >> 8) as u8, (c >> 16) as u8, 255],
                None => [0; 4],
            });
        }
    }
    let image = image::RgbaImage::from_raw(w as u32, h as u32, bytes)?;
    Some(RenderImage::new(vec![image::Frame::new(image)]))
}

type Key = (String, Pose, bool, bool, usize);

thread_local! {
    /// Each picture is made once: a few dozen small ones at most.
    static MADE: RefCell<HashMap<Key, Arc<RenderImage>>> = RefCell::default();
}

fn made(key: Key) -> Option<Arc<RenderImage>> {
    MADE.with_borrow_mut(|m| {
        if let Some(i) = m.get(&key) {
            return Some(i.clone());
        }
        let i = Arc::new(picture(&draw(&key.0, key.1, key.2, key.3), key.4)?);
        m.insert(key, i.clone());
        Some(i)
    })
}

/// An agent's figure, `dot` design px for each of its 24 dots across. The bubble hangs over
/// the box's right edge and takes no room.
pub fn figure(kind: &str, pose: Pose, second: bool, dot: f32, pal: Palette) -> impl IntoElement {
    let kind = kind.to_string();
    let night = pal.mode == ThemeMode::Night;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let scale = window.scale_factor();
            let real = f32::from(theme::to_pixels(window, dot)) * scale;
            let cell = (real.round() as usize).max(1);
            let Some(image) = made((kind, pose, second, night, cell)) else {
                return;
            };
            let (w, h) = ((WIDE * cell) as f32, (HIGH * cell) as f32);
            let whole = (DOTS * cell) as f32;
            // In the middle of its box, on its foot, on whole dots of the screen.
            let left = f32::from(bounds.left()) * scale;
            let mid = (f32::from(bounds.size.width) * scale - whole) / 2.0;
            let foot = f32::from(bounds.bottom()) * scale;
            let at = Bounds {
                origin: point(
                    px((left + mid).round() / scale),
                    px((foot.round() - h) / scale),
                ),
                size: size(px(w / scale), px(h / scale)),
            };
            let _ = window.paint_image(at, Corners::default(), image, 0, false);
        },
    )
    .flex_none()
    .w(theme::r(dot * DOTS as f32))
    .h(theme::r(dot * HIGH as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_animal_has_a_look_of_its_own_in_every_pose() {
        let mut seen = std::collections::HashSet::new();
        for kind in inline_core::FIGURES {
            for pose in [
                Pose::Working,
                Pose::Asking,
                Pose::Waiting,
                Pose::Finished,
                Pose::Gone,
            ] {
                let one = draw(kind, pose, false, true);
                assert!(one.0.iter().flatten().count() > 100, "{kind} {pose:?}");
                assert!(seen.insert(one.0), "{kind} {pose:?} looks like another");
            }
        }
    }

    #[test]
    fn a_picture_is_whole_dots() {
        let i = picture(&draw("cat", Pose::Working, false, true), 4).unwrap();
        assert_eq!(i.size(0).width.0, (WIDE * 4) as i32);
        assert_eq!(i.as_bytes(0).unwrap().len(), WIDE * HIGH * 64);
    }
}
