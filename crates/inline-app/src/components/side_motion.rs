//! Moving things in the sidebar: which rows show, where each one stands, where
//! the held one would land, and the springs that slide the others out of its way.
//!
//! The rows are drawn in the order they'd have if you let go now. Each one starts from where
//! it was a moment ago and its spring takes it to its new place, so nothing ever jumps.

use std::collections::HashMap;
use std::time::Instant;

use gpui::{App, Pixels, ScrollHandle, Window};

use crate::components::motion::{self, Spring};
use crate::components::side_cover::Turning;
use crate::components::sidebar::{Lead, SideDrag, SideGroup, SideRow};
use crate::side::{is_heading, is_inside};
use crate::theme;

/// Design px: a row with its name and the space after it, a heading with the space over it,
/// and a key without a name.
pub const ROW_PX: f32 = 32.0;
/// A row with a cover, and a key with one.
pub const COVER_PX: f32 = 50.0;
pub const BARE_COVER_PX: f32 = 46.0;
/// A bookmarked place's wide cover, and each one once there are more than [`WIDE_MOST`].
pub const WIDE_PX: f32 = 76.0;
pub const WIDE_LOW_PX: f32 = 58.0;
const WIDE_MOST: usize = 3;
pub const GAP_PX: f32 = 2.0;
pub const HEAD_PX: f32 = 30.0;
pub const HEAD_OVER_PX: f32 = 12.0;
pub const BARE_PX: f32 = 38.0;
pub const BARE_GAP_PX: f32 = 4.0;
/// The line between groups when the names are hidden, with the space round it.
pub const DIVIDER_PX: f32 = 13.0;
/// How far past the sidebar the mouse may go before what it holds goes back.
const LEEWAY_PX: f32 = 80.0;
/// This close to the end of the list it scrolls, up to this fast (design px a second).
const EDGE_PX: f32 = 36.0;
const EDGE_SPEED: f32 = 620.0;

/// Which of a group's rows show. Folded, a group keeps the place you're in and its bookmarks,
/// and so does a profile with others inside it. Without names there's no arrow to open one
/// again, so everything shows.
pub fn showing(group: &SideGroup, folded: &[String], names: bool, held: Option<&str>) -> Vec<bool> {
    let is_folded = |k: &str| names && folded.iter().any(|f| f == k);
    let all = group.head.is_some_and(|h| is_folded(h.fold_key()));
    let mut closed: Option<usize> = None;
    group
        .rows
        .iter()
        .map(|row| {
            if closed.is_some_and(|d| row.depth <= d) {
                closed = None;
            }
            let under = closed.is_some();
            if !under && is_folded(&row.key) {
                closed = Some(row.depth);
            }
            !(all || under)
                || row.on
                || row.bookmarked
                || row.hidden
                || held == Some(row.key.as_str())
        })
        .collect()
}

/// Whether a row is a wide cover with its name on it: a bookmarked place that has pictures.
pub fn is_wide(row: &SideRow, names: bool) -> bool {
    names && row.bookmarked && !row.hidden && matches!(row.lead, Lead::Cover(_))
}

/// How tall the wide covers are: lower when there are many, so the list doesn't run away.
pub fn wide_px(groups: &[SideGroup]) -> f32 {
    let rows = groups.iter().flat_map(|g| &g.rows);
    if rows.filter(|r| is_wide(r, true)).count() > WIDE_MOST {
        WIDE_LOW_PX
    } else {
        WIDE_PX
    }
}

/// How tall a row or a key is, in design px, without the space after it. `wide` is
/// [`wide_px`].
pub fn tall(row: &SideRow, names: bool, wide: f32) -> f32 {
    match (&row.lead, names) {
        (Lead::Cover(_), true) if is_wide(row, names) => wide,
        (Lead::Cover(_), true) => COVER_PX,
        (Lead::Cover(_), false) => BARE_COVER_PX,
        (_, true) => ROW_PX,
        (_, false) => BARE_PX,
    }
}

/// Where one row or heading stands in the list, in design px.
#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    pub key: String,
    /// The top of its room, and how tall that room is.
    pub top: f32,
    pub tall: f32,
}

/// Every row and heading that shows, from the top.
pub fn spots(
    groups: &[SideGroup],
    folded: &[String],
    names: bool,
    held: Option<&str>,
) -> Vec<Spot> {
    let wide = wide_px(groups);
    let mut out = Vec::new();
    let mut top = 0.0;
    let mut put = |key: &str, tall: f32| {
        out.push(Spot {
            key: key.to_string(),
            top,
            tall,
        });
        top += tall;
    };
    for (i, group) in groups.iter().enumerate() {
        if let Some(h) = group.head {
            if names {
                put(h.key(), HEAD_OVER_PX + HEAD_PX + GAP_PX);
            } else if i > 0 {
                put(h.key(), DIVIDER_PX);
            }
        }
        let shows = showing(group, folded, names, held);
        for (row, _) in group.rows.iter().zip(shows).filter(|(_, s)| *s) {
            let gap = if names { GAP_PX } else { BARE_GAP_PX };
            put(&row.key, tall(row, names, wide) + gap);
        }
    }
    out
}

/// Whether `key` goes along when `held` is moved: a heading's rows, or the profiles inside one.
pub fn goes_along(groups: &[SideGroup], held: &str, key: &str) -> bool {
    if is_heading(held) {
        return groups
            .iter()
            .find(|g| g.head.is_some_and(|h| h.key() == held))
            .is_some_and(|g| g.rows.iter().any(|r| r.key == key));
    }
    is_inside(key, held)
}

/// Where the held one lands: before or after this key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landing {
    pub target: String,
    pub after: bool,
}

/// The place whose top is nearest to `top`, the held one's, with everything that moves along
/// taken out of the list. Worked out from places at rest, so it can't flicker.
fn nearest(all: &[Spot], held: &str, along: impl Fn(&str) -> bool, top: f32) -> Option<Landing> {
    let mut at = 0.0;
    let mut best: Option<(f32, Landing)> = None;
    let mut offer = |y: f32, target: &str, after: bool| {
        let far = (y - top).abs();
        if best.as_ref().is_none_or(|(b, _)| far < *b) {
            let target = target.to_string();
            best = Some((far, Landing { target, after }));
        }
    };
    let mut last = None;
    for s in all.iter().filter(|s| s.key != held && !along(&s.key)) {
        // A group goes between groups, a row anywhere.
        if !is_heading(held) || is_heading(&s.key) {
            offer(at, &s.key, false);
        }
        at += s.tall;
        last = Some(&s.key);
    }
    if let Some(key) = last {
        offer(at, key, true);
    }
    best.map(|(_, l)| l)
}

struct Held {
    key: String,
    /// From the top of its room to the mouse, in design px.
    grab: f32,
}

/// What's moving in the sidebar, kept between frames.
#[derive(Default)]
pub struct SideMotion {
    held: Option<Held>,
    landing: Option<Landing>,
    springs: HashMap<String, Spring>,
    /// Let go, and still on its way into its place.
    settling: Option<String>,
    moving: bool,
    last: Option<Instant>,
    pub scroll: ScrollHandle,
    /// The cover that's turning under the mouse.
    pub turning: Option<Turning>,
}

impl SideMotion {
    /// Picked up, with the mouse this far under its top.
    pub fn pick(&mut self, drag: &SideDrag, under_top: Pixels, window: &Window) {
        let over = if is_heading(&drag.key) {
            HEAD_OVER_PX
        } else {
            0.0
        };
        self.held = Some(Held {
            key: drag.key.clone(),
            grab: under_top / theme::to_pixels(window, 1.0) + over,
        });
        self.settling = None;
        self.landing = None;
    }

    pub fn held(&self) -> Option<&str> {
        self.held.as_ref().map(|h| h.key.as_str())
    }

    pub fn settling(&self) -> Option<&str> {
        self.settling.as_deref()
    }

    /// How open the gap for the held one is: 1 when the others have left it.
    pub fn gap(&self) -> f32 {
        let far = self
            .springs
            .iter()
            .filter(|(k, _)| Some(k.as_str()) != self.held())
            .map(|(_, s)| s.left())
            .fold(0.0, f32::max);
        (1.0 - far / ROW_PX).clamp(0.0, 1.0)
    }

    /// The top of the held one's room now, in the list's own px.
    fn held_top(&self, window: &Window) -> Option<f32> {
        let unit = theme::to_pixels(window, 1.0);
        let y = window.mouse_position().y - self.scroll.bounds().top() - self.scroll.offset().y;
        self.held.as_ref().map(|h| y / unit - h.grab)
    }

    /// Lets go: it glides from under the mouse into its place. Gives where that is.
    pub fn let_go(&mut self, window: &Window) -> Option<Landing> {
        let top = self.held_top(window)?;
        let held = self.held.take()?;
        self.springs.insert(held.key.clone(), Spring::at(top));
        self.settling = Some(held.key);
        self.moving = true;
        self.landing.take()
    }

    /// Where the held one would land with the mouse where it is. `base` is the sidebar as it
    /// is without the move.
    pub fn land(
        &mut self,
        base: &[SideGroup],
        folded: &[String],
        names: bool,
        window: &mut Window,
        cx: &App,
    ) -> Option<Landing> {
        let key = self.held()?.to_string();
        if !cx.has_active_drag() {
            // Let go outside: back to where it was.
            self.landing = None;
            self.let_go(window);
            return None;
        }
        let unit = theme::to_pixels(window, 1.0);
        let (mouse, area) = (window.mouse_position(), self.scroll.bounds());
        let far = unit * LEEWAY_PX;
        let inside = mouse.x > area.left() - far
            && mouse.x < area.right() + far
            && mouse.y > area.top() - far
            && mouse.y < area.bottom() + far;
        if !inside {
            self.landing = None;
            return None;
        }
        self.scroll_at_the_ends(window);
        let top = self.held_top(window)?;
        let all = spots(base, folded, names, Some(&key));
        self.landing = nearest(&all, &key, |k| goes_along(base, &key, k), top);
        self.landing.clone()
    }

    /// Holding something near the top or the bottom scrolls a list that's longer than it shows.
    fn scroll_at_the_ends(&mut self, window: &mut Window) {
        let unit = theme::to_pixels(window, 1.0);
        let (y, area) = (window.mouse_position().y, self.scroll.bounds());
        let edge = unit * EDGE_PX;
        let near = |d: Pixels| (1.0 - d / edge).clamp(0.0, 1.0);
        let push = near(area.bottom() - y) - near(y - area.top());
        if push == 0.0 {
            return;
        }
        let was = self.scroll.offset();
        let mut to = was;
        to.y = (was.y - unit * (push * EDGE_SPEED * self.frame()))
            .clamp(-self.scroll.max_offset().height, Pixels::ZERO);
        if to.y != was.y {
            self.scroll.set_offset(to);
            window.request_animation_frame();
        }
    }

    /// The time since the last frame, in seconds, as if none was ever late.
    fn frame(&self) -> f32 {
        self.last
            .map_or(0.0, |t| t.elapsed().as_secs_f32())
            .min(1.0 / 30.0)
    }

    /// Moves everything one frame on, and gives how far each is from its place in `now`, the
    /// sidebar as it's drawn.
    pub fn step(&mut self, now: &[Spot], window: &mut Window, cx: &App) -> HashMap<String, f32> {
        let was_moving = self.moving;
        let dt = self.frame();
        self.last = Some(Instant::now());
        let still = motion::reduce_motion(cx) || !(self.held.is_some() || was_moving);
        self.springs.retain(|k, _| now.iter().any(|s| s.key == *k));
        for s in now {
            let spring = self
                .springs
                .entry(s.key.clone())
                .or_insert_with(|| Spring::at(s.top));
            if still || self.held.as_ref().is_some_and(|h| h.key == s.key) {
                *spring = Spring::at(s.top);
            } else {
                spring.toward(s.top, dt);
            }
        }
        self.moving = self.springs.values().any(|s| !s.at_rest());
        if self.moving {
            window.request_animation_frame();
        } else {
            self.settling = None;
        }
        now.iter()
            .filter_map(|s| {
                let off = self.springs.get(&s.key)?.value() - s.top;
                (off != 0.0).then(|| (s.key.clone(), off))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(keys: &str) -> Vec<Spot> {
        let mut top = 0.0;
        keys.split_whitespace()
            .map(|k| {
                let tall = if is_heading(k) { 44.0 } else { 34.0 };
                top += tall;
                Spot {
                    key: k.into(),
                    top: top - tall,
                    tall,
                }
            })
            .collect()
    }

    fn lands(all: &[Spot], held: &str, top: f32) -> (String, bool) {
        let l = nearest(all, held, |k| is_inside(k, held), top).unwrap();
        (l.target, l.after)
    }

    #[test]
    fn a_held_row_lands_in_the_nearest_place() {
        let all = list("home #profiles profile:a profile:b profile:c #library notes");
        // Not moved: before what comes after it.
        assert_eq!(lands(&all, "profile:b", 112.0), ("profile:c".into(), false));
        // Not quite half a row down it stays; past that it's one further.
        assert_eq!(lands(&all, "profile:b", 128.0), ("profile:c".into(), false));
        assert_eq!(lands(&all, "profile:b", 130.0), ("#library".into(), false));
        assert_eq!(lands(&all, "profile:b", 90.0), ("profile:a".into(), false));
        assert_eq!(lands(&all, "profile:b", 900.0), ("notes".into(), true));
    }

    #[test]
    fn a_held_group_lands_between_groups() {
        let all = list("home #projects project:x #profiles profile:a #library notes");
        let along = |k: &str| k == "notes";
        let at = |y| nearest(&all, "#library", along, y).unwrap();
        assert_eq!(at(0.0).target, "#projects");
        assert_eq!(at(110.0).target, "#profiles");
        let end = at(400.0);
        assert_eq!((end.target.as_str(), end.after), ("profile:a", true));
    }

    #[test]
    fn what_goes_along_is_no_place_to_land() {
        let all = list("#profiles profile:g profile:g/r profile:g/u profile:ui");
        assert_eq!(lands(&all, "profile:g", 44.0), ("profile:ui".into(), false));
        assert_eq!(lands(&all, "profile:g", 80.0), ("profile:ui".into(), true));
    }

    fn covered(key: &str, bookmarked: bool) -> SideRow {
        let cover = crate::components::side_cover::Cover {
            pictures: Vec::new(),
            wide: Vec::new(),
            count: 1,
            word: "reference",
        };
        SideRow {
            key: key.into(),
            address: crate::tabs::Address::Home,
            title: key.into(),
            lead: Lead::Cover(std::rc::Rc::new(cover)),
            depth: 0,
            on: false,
            bookmarked,
            hidden: false,
        }
    }

    #[test]
    fn bookmarked_covers_are_wide_and_get_lower_when_there_are_many() {
        let group = |marks: usize| SideGroup {
            head: None,
            hidden: false,
            rows: (0..5)
                .map(|i| covered(&format!("profile:{i}"), i < marks))
                .collect(),
        };
        let heights = |marks| -> Vec<f32> {
            let all = spots(&[group(marks)], &[], true, None);
            all.iter().map(|s| s.tall - GAP_PX).collect()
        };
        assert_eq!(
            heights(1),
            [WIDE_PX, COVER_PX, COVER_PX, COVER_PX, COVER_PX]
        );
        assert_eq!(heights(3)[2], WIDE_PX);
        assert_eq!(heights(4)[..4], [WIDE_LOW_PX; 4]);
        // Without names every cover is a key of one size.
        let bare = spots(&[group(4)], &[], false, None);
        assert!(bare.iter().all(|s| s.tall == BARE_COVER_PX + BARE_GAP_PX));
    }
}
