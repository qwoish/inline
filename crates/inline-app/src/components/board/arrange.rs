//! Lining things up on a board: align, tidy into rows, and the lines that show when what
//! you're moving lines up with something. Only sums, in board units.

use super::Rect;

/// Which sides or middles line up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Centre,
    Right,
    Top,
    Middle,
    Bottom,
}

/// The room between things that were tidied.
pub const GAP: f32 = 24.0;

/// The smallest box round all of these.
pub fn around(rects: impl IntoIterator<Item = Rect>) -> Option<Rect> {
    rects.into_iter().reduce(|a, b| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        Rect {
            x,
            y,
            w: (a.x + a.w).max(b.x + b.w) - x,
            h: (a.y + a.h).max(b.y + b.h) - y,
        }
    })
}

/// Where each thing goes to line up inside the box round them all: its new left and top.
pub fn align(rects: &[Rect], side: Side) -> Vec<(f32, f32)> {
    let Some(all) = around(rects.iter().copied()) else {
        return vec![];
    };
    rects
        .iter()
        .map(|r| match side {
            Side::Left => (all.x, r.y),
            Side::Centre => (all.x + (all.w - r.w) / 2.0, r.y),
            Side::Right => (all.x + all.w - r.w, r.y),
            Side::Top => (r.x, all.y),
            Side::Middle => (r.x, all.y + (all.h - r.h) / 2.0),
            Side::Bottom => (r.x, all.y + all.h - r.h),
        })
        .collect()
}

/// Where each thing goes in tidy rows from the top left of the box round them all, sizes
/// kept: things that already share a row stay in it, in order, and a row too long for the
/// rest goes on in the next.
pub fn tidy(rects: &[Rect]) -> Vec<(f32, f32)> {
    let Some(all) = around(rects.iter().copied()) else {
        return vec![];
    };
    let area: f32 = rects.iter().map(|r| (r.w + GAP) * (r.h + GAP)).sum();
    let widest = rects.iter().map(|r| r.w).fold(0.0, f32::max);
    // About as wide as they are now, unless they're piled up or strung out in a line.
    let room = all.w.clamp(widest, widest.max(area.sqrt() * 2.4));
    let room = room.max(area.sqrt() * 1.3);

    let mut order: Vec<usize> = (0..rects.len()).collect();
    order.sort_by(|&a, &b| rects[a].centre().1.total_cmp(&rects[b].centre().1));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut foot = f32::MIN;
    for i in order {
        let r = rects[i];
        // In the row above when its middle is over that row's foot.
        if r.centre().1 < foot
            && let Some(row) = rows.last_mut()
        {
            row.push(i);
            foot = foot.min(r.y + r.h);
        } else {
            rows.push(vec![i]);
            foot = r.y + r.h;
        }
    }

    let mut out = vec![(0.0, 0.0); rects.len()];
    let mut y = all.y;
    for mut row in rows {
        row.sort_by(|&a, &b| rects[a].x.total_cmp(&rects[b].x));
        let (mut x, mut high) = (all.x, 0f32);
        for i in row {
            let r = rects[i];
            if x > all.x && x + r.w > all.x + room {
                y += high + GAP;
                (x, high) = (all.x, 0.0);
            }
            out[i] = (x, y);
            x += r.w + GAP;
            high = high.max(r.h);
        }
        y += high + GAP;
    }
    out
}

/// A line that shows two things line up, from one point to another.
pub type Guide = ((f32, f32), (f32, f32));

/// How much further `moving` has to go to line up with one of `others`, when that's no more
/// than `near`, and the lines that show it.
pub fn snap(moving: Rect, others: &[Rect], near: f32) -> ((f32, f32), Vec<Guide>) {
    let across = |r: &Rect| [r.x, r.x + r.w / 2.0, r.x + r.w];
    let down = |r: &Rect| [r.y, r.y + r.h / 2.0, r.y + r.h];
    let nearest = |mine: [f32; 3], theirs: &dyn Fn(&Rect) -> [f32; 3]| {
        let mut best: Option<f32> = None;
        for o in others {
            for t in theirs(o) {
                for m in mine {
                    let by = t - m;
                    if by.abs() <= near && best.is_none_or(|b| by.abs() < b.abs()) {
                        best = Some(by);
                    }
                }
            }
        }
        best
    };
    let dx = nearest(across(&moving), &across);
    let dy = nearest(down(&moving), &down);
    let (by_x, by_y) = (dx.unwrap_or(0.0), dy.unwrap_or(0.0));
    let now = Rect {
        x: moving.x + by_x,
        y: moving.y + by_y,
        ..moving
    };
    let mut lines: Vec<Guide> = Vec::new();
    // One line at each place, as long as everything on it.
    let same = |a: f32, b: f32| (a - b).abs() < 0.5;
    if dx.is_some() {
        for x in across(&now) {
            let on: Vec<&Rect> = others
                .iter()
                .filter(|o| across(o).iter().any(|&t| same(t, x)))
                .collect();
            if !on.is_empty() {
                let top = on.iter().map(|o| o.y).fold(now.y, f32::min);
                let foot = on.iter().map(|o| o.y + o.h).fold(now.y + now.h, f32::max);
                lines.push(((x, top), (x, foot)));
            }
        }
    }
    if dy.is_some() {
        for y in down(&now) {
            let on: Vec<&Rect> = others
                .iter()
                .filter(|o| down(o).iter().any(|&t| same(t, y)))
                .collect();
            if !on.is_empty() {
                let left = on.iter().map(|o| o.x).fold(now.x, f32::min);
                let right = on.iter().map(|o| o.x + o.w).fold(now.x + now.w, f32::max);
                lines.push(((left, y), (right, y)));
            }
        }
    }
    ((by_x, by_y), lines)
}

/// The part of a picture a box shows, as parts of the whole (left, top, width, height): its
/// crop, less what filling the box cuts off.
pub fn part_shown(crop: Option<[f32; 4]>, (iw, ih): (f32, f32), aspect: f32) -> [f32; 4] {
    let [x, y, w, h] = crop.unwrap_or([0.0, 0.0, 1.0, 1.0]);
    let (pw, ph) = ((w * iw).max(1.0), (h * ih).max(1.0));
    let own = pw / ph;
    if aspect <= 0.0 || (own / aspect - 1.0).abs() < 0.01 {
        return [x, y, w, h];
    }
    if own > aspect {
        let keep = w * aspect / own;
        [x + (w - keep) / 2.0, y, keep, h]
    } else {
        let keep = h * own / aspect;
        [x, y + (h - keep) / 2.0, w, keep]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn things_line_up_inside_the_box_round_them() {
        let all = [r(10.0, 0.0, 100.0, 50.0), r(60.0, 80.0, 20.0, 20.0)];
        assert_eq!(align(&all, Side::Left), vec![(10.0, 0.0), (10.0, 80.0)]);
        assert_eq!(align(&all, Side::Right), vec![(10.0, 0.0), (90.0, 80.0)]);
        assert_eq!(align(&all, Side::Centre), vec![(10.0, 0.0), (50.0, 80.0)]);
        assert_eq!(align(&all, Side::Top), vec![(10.0, 0.0), (60.0, 0.0)]);
        assert_eq!(align(&all, Side::Middle), vec![(10.0, 25.0), (60.0, 40.0)]);
        assert_eq!(align(&all, Side::Bottom), vec![(10.0, 50.0), (60.0, 80.0)]);
        assert!(align(&[], Side::Left).is_empty());
    }

    #[test]
    fn tidying_keeps_rows_and_never_overlaps() {
        // Two crooked rows of three.
        let crooked = [
            r(0.0, 5.0, 100.0, 60.0),
            r(230.0, -8.0, 100.0, 60.0),
            r(118.0, 12.0, 100.0, 60.0),
            r(12.0, 95.0, 100.0, 60.0),
            r(120.0, 104.0, 100.0, 60.0),
            r(250.0, 88.0, 100.0, 60.0),
        ];
        let at = tidy(&crooked);
        assert_eq!(at[0], (0.0, -8.0));
        assert_eq!(at[2], (124.0, -8.0), "in the order they were in");
        assert_eq!(at[1], (248.0, -8.0));
        assert_eq!(at[3], (0.0, 76.0));
        assert_eq!(at[5], (248.0, 76.0));

        // A pile, and one long string, both come out in rows with nothing over another.
        let pile: Vec<Rect> = (0..9)
            .map(|i| r(i as f32, i as f32, 200.0, 120.0))
            .collect();
        let string: Vec<Rect> = (0..12)
            .map(|i| r(i as f32 * 500.0, 0.0, 200.0, 120.0))
            .collect();
        for set in [pile, string] {
            let at = tidy(&set);
            let now: Vec<Rect> = set
                .iter()
                .zip(&at)
                .map(|(s, a)| Rect {
                    x: a.0,
                    y: a.1,
                    ..*s
                })
                .collect();
            for (i, a) in now.iter().enumerate() {
                assert!(now[i + 1..].iter().all(|b| !a.meets(b)), "{now:?}");
            }
            let all = around(now).unwrap();
            assert!(all.h > 130.0, "more than one row: {all:?}");
        }
    }

    #[test]
    fn what_you_move_goes_the_last_bit_by_itself() {
        let others = [r(0.0, 0.0, 100.0, 100.0)];
        let ((dx, dy), lines) = snap(r(4.0, 300.0, 50.0, 50.0), &others, 6.0);
        assert_eq!((dx, dy), (-4.0, 0.0));
        assert_eq!(
            lines,
            vec![
                // Its right side is where the other's middle is: 50.
                ((0.0, 0.0), (0.0, 350.0)),
                ((50.0, 0.0), (50.0, 350.0))
            ]
        );
        let (by, lines) = snap(r(20.0, 300.0, 47.0, 50.0), &others, 6.0);
        assert_eq!(by, (0.0, 0.0));
        assert!(lines.is_empty());
        assert_eq!(snap(r(0.0, 0.0, 1.0, 1.0), &[], 6.0), ((0.0, 0.0), vec![]));
    }

    #[test]
    fn a_box_shows_its_crop_less_what_filling_it_cuts() {
        assert_eq!(part_shown(None, (200.0, 100.0), 2.0), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(part_shown(None, (200.0, 100.0), 1.0), [0.25, 0.0, 0.5, 1.0]);
        let half = Some([0.5, 0.0, 0.5, 1.0]);
        assert_eq!(part_shown(half, (200.0, 100.0), 1.0), [0.5, 0.0, 0.5, 1.0]);
        assert_eq!(part_shown(half, (200.0, 100.0), 2.0), [0.5, 0.25, 0.5, 0.5]);
    }
}
