//! The pictures of a place in the sidebar: one raised cover, which turns through
//! the others while the mouse is on its row and ends where it began.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnimationExt, AnyElement, App, ElementId, IntoElement, ObjectFit, ParentElement, SharedString,
    Styled, StyledImage, Window, div, img, prelude::FluentBuilder,
};

use crate::components::motion;
use crate::components::sidebar::SideMoves;
use crate::theme::{self, Palette};

/// How long the first picture stays under the mouse, and each one after it.
const FIRST: Duration = Duration::from_millis(500);
const EACH: Duration = Duration::from_millis(1100);

/// What stands for a place, the liveliest first.
#[derive(Debug, PartialEq, Eq)]
pub struct Cover {
    pub pictures: Vec<PathBuf>,
    /// How many the place has, which can be more than are kept here.
    pub count: usize,
    /// What they're called, for one: `reference`.
    pub word: &'static str,
}

impl Cover {
    pub fn says(&self) -> String {
        let s = if self.count == 1 { "" } else { "s" };
        format!("{} {}{s}", self.count, self.word)
    }
}

/// The row whose cover is turning, or turning back.
#[derive(Debug, Clone, PartialEq)]
pub struct Turning {
    key: String,
    since: Instant,
    /// The mouse left while this one showed.
    left_at: Option<usize>,
}

/// Which picture shows after `on` of being pointed at, and when the next one comes. After one
/// round it's back at the first and stays.
fn turned(on: Duration, pictures: usize) -> (usize, Option<Duration>) {
    let Some(past) = on.checked_sub(FIRST) else {
        return (0, Some(FIRST - on));
    };
    let n = 1 + (past.as_millis() / EACH.as_millis()) as usize;
    if n >= pictures {
        return (pictures, None);
    }
    let next = FIRST + EACH * n as u32;
    (n, Some(next.saturating_sub(on)))
}

/// Starts turning a row's cover when the mouse comes on it, and back when it leaves.
pub fn point_at(
    moving: &SideMoves,
    key: &str,
    cover: &Rc<Cover>,
    on: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let pictures = cover.pictures.len();
    if pictures < 2 || motion::reduce_motion(cx) {
        return;
    }
    if !on {
        let mut m = moving.borrow_mut();
        if let Some(t) = m.turning.as_mut().filter(|t| t.key == key) {
            let (n, _) = turned(t.since.elapsed(), pictures);
            t.left_at = Some(n % pictures);
        }
        return;
    }
    let since = Instant::now();
    moving.borrow_mut().turning = Some(Turning {
        key: key.into(),
        since,
        left_at: None,
    });
    for p in &cover.pictures {
        let at = gpui::Resource::Path(p.as_path().into());
        let _ = cx.fetch_asset::<gpui::ImgResourceLoader>(&at);
    }
    let moving = moving.clone();
    window
        .spawn(cx, async move |cx| {
            while let (_, Some(next)) = turned(since.elapsed(), pictures) {
                let wait = next + Duration::from_millis(5);
                cx.background_executor().timer(wait).await;
                let still = moving
                    .borrow()
                    .turning
                    .as_ref()
                    .is_some_and(|t| t.since == since && t.left_at.is_none());
                if !still || cx.update(|window, _| window.refresh()).is_err() {
                    break;
                }
            }
        })
        .detach();
}

/// The picture a row shows now, and the one it comes from: `None` at rest.
fn showing(turning: Option<&Turning>, key: &str, pictures: usize) -> Option<(usize, usize, usize)> {
    let t = turning.filter(|t| t.key == key && pictures > 1)?;
    if let Some(from) = t.left_at {
        return (from != 0).then_some((from, 0, usize::MAX));
    }
    let (n, _) = turned(t.since.elapsed(), pictures);
    (n > 0).then(|| (n - 1, n % pictures, n))
}

/// Which of its pictures a pointed-at row is on, for the marks beside it.
pub fn turning_at(moving: &SideMoves, key: &str, pictures: usize) -> Option<usize> {
    let m = moving.borrow();
    let t = m.turning.as_ref()?;
    (t.key == key && t.left_at.is_none() && pictures > 1)
        .then(|| turned(t.since.elapsed(), pictures).0 % pictures)
}

/// Its pictures, filling the box this is put in, which has the same corners.
pub fn pictures(
    moving: &SideMoves,
    key: &str,
    cover: &Cover,
    corner: f32,
    cx: &App,
) -> Vec<AnyElement> {
    let one = |i: usize| {
        div().absolute().inset_0().child(
            img(cover.pictures[i].clone())
                .size_full()
                .rounded(theme::r(corner))
                .object_fit(ObjectFit::Cover),
        )
    };
    let m = moving.borrow();
    let Some((from, to, n)) = showing(m.turning.as_ref(), key, cover.pictures.len()) else {
        return vec![one(0).into_any_element()];
    };
    let id = ElementId::Name(SharedString::from(format!("side-turn-{key}-{n}")));
    let over = one(to).with_animation(id, motion::animation(theme::T_OPEN_MS, cx), |el, t| {
        el.opacity(t)
    });
    vec![one(from).into_any_element(), over.into_any_element()]
}

/// A small mark for each picture, the one that shows lit.
pub fn marks(at: usize, of: usize, lit: gpui::Hsla) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(theme::r(3.0))
        .children((0..of).map(|i| {
            div()
                .w(theme::r(12.0))
                .h(theme::r(2.0))
                .rounded(theme::r(1.0))
                .bg(lit.opacity(if i == at { 1.0 } else { 0.35 }))
        }))
        .into_any_element()
}

/// The square cover before a name, or alone in a key: a softly raised piece.
pub fn square(
    moving: &SideMoves,
    key: &str,
    cover: &Cover,
    size: f32,
    pal: Palette,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let corner = size * 0.23;
    div()
        .relative()
        .flex_shrink_0()
        .size(theme::r(size))
        .rounded(theme::r(corner))
        .bg(pal.surface_hi)
        .shadow(pal.shadow_key(window))
        .when(!cover.pictures.is_empty(), |el| {
            el.children(pictures(moving, key, cover, corner, cx))
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cover_turns_once_round_and_stops_at_the_first() {
        let ms = Duration::from_millis;
        assert_eq!(turned(ms(0), 3), (0, Some(ms(500))));
        assert_eq!(turned(ms(500), 3), (1, Some(ms(1100))));
        assert_eq!(turned(ms(1599), 3), (1, Some(ms(1))));
        assert_eq!(turned(ms(1600), 3), (2, Some(ms(1100))));
        // Round: the first again, with nothing more to wait for.
        assert_eq!(turned(ms(2700), 3), (3, None));
        assert_eq!(turned(ms(90_000), 3), (3, None));
    }

    #[test]
    fn leaving_goes_back_to_the_first() {
        let mut t = Turning {
            key: "profile:ui".into(),
            since: Instant::now(),
            left_at: Some(2),
        };
        assert_eq!(showing(Some(&t), "profile:ui", 4), Some((2, 0, usize::MAX)));
        assert_eq!(showing(Some(&t), "profile:3d", 4), None);
        t.left_at = Some(0);
        assert_eq!(showing(Some(&t), "profile:ui", 4), None);
        assert_eq!(showing(None, "profile:ui", 4), None);
    }

    #[test]
    fn it_says_how_many() {
        let c = |count| Cover {
            pictures: Vec::new(),
            count,
            word: "reference",
        };
        assert_eq!(c(1).says(), "1 reference");
        assert_eq!(c(16).says(), "16 references");
    }
}
