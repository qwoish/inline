//! Hand-drawn strokes: a seeded port of Rough.js (MIT, the version Excalidraw 0.18 uses) for
//! lines, curves, rectangles, ellipses, diamonds and their hachure, cross-hatch and solid
//! fills, with Excalidraw's settings, and a small perfect-freehand (MIT) for the pen.
//!
//! Everything is in board units, from the shape's own corner, and comes out the same for the
//! same seed, so a shape never wiggles between frames.

use std::f32::consts::{PI, TAU};

pub type Pt = (f32, f32);

/// One step of a path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    Move(Pt),
    Line(Pt),
    /// A cubic curve: two controls, then where it ends.
    Curve(Pt, Pt, Pt),
}

/// A shape ready to paint, in this order: its fill, pencil lines in the fill's colour, its
/// outline, an arrow's heads (never dashed), and areas filled with the ink (a pen stroke).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sketch {
    pub fill: Vec<Vec<Pt>>,
    /// Hachure lines, drawn at half the stroke's width.
    pub hatch: Vec<Op>,
    pub stroke: Vec<Op>,
    pub heads: Vec<Op>,
    pub ink_fill: Vec<Vec<Pt>>,
}

/// Rough.js's random numbers: a Park–Miller generator, so a seed always draws alike.
#[derive(Debug, Clone)]
pub struct Rng(i32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Rng((seed % 0x7fff_fffe) as i32 + 1)
    }
    pub fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(48271);
        ((self.0 & 0x7fff_ffff) as f64 / 2_147_483_648.0) as f32
    }
}

/// A seed from an id, so a shape keeps its wobble for good without storing one.
pub fn seed_of(id: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in id.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// How a shape is drawn, in Rough.js's terms.
#[derive(Debug, Clone, Copy)]
pub struct Opts {
    pub roughness: f32,
    pub bowing: f32,
    pub max_offset: f32,
    /// Draw each line twice, as a pencil would.
    pub multi: bool,
    /// Corners stay where they are; only the lines between them wander.
    pub keep_corners: bool,
    pub curve_fitting: f32,
    pub curve_steps: f32,
    pub hachure_angle: f32,
    pub hachure_gap: f32,
}

impl Opts {
    /// Excalidraw's settings for a stroke of this width, sloppiness (0, 1, 2) and style.
    pub fn excalidraw(width: f32, sloppiness: u8, solid_line: bool) -> Self {
        Opts {
            roughness: sloppiness as f32,
            bowing: 1.0,
            max_offset: 2.0,
            multi: solid_line,
            keep_corners: sloppiness < 2,
            curve_fitting: 0.95,
            curve_steps: 9.0,
            hachure_angle: -41.0,
            hachure_gap: width * 4.0,
        }
    }

    /// Excalidraw calms small shapes down so they don't turn to scribble.
    pub fn for_size(mut self, w: f32, h: f32, linear: bool) -> Self {
        let (big, small) = (w.abs().max(h.abs()), w.abs().min(h.abs()));
        let keep = (small >= 20.0 && big >= 50.0) || small >= 15.0 || (linear && big >= 50.0);
        if !keep {
            self.roughness = (self.roughness / if big < 10.0 { 3.0 } else { 2.0 }).min(2.5);
        }
        self
    }
}

/// A shape being drawn: its settings and its random numbers.
pub struct Rough {
    pub o: Opts,
    rng: Rng,
}

impl Rough {
    pub fn new(o: Opts, seed: u32) -> Self {
        Rough {
            o,
            rng: Rng::new(seed),
        }
    }

    fn offset(&mut self, min: f32, max: f32, gain: f32) -> f32 {
        self.o.roughness * gain * (self.rng.next() * (max - min) + min)
    }

    fn offset_opt(&mut self, x: f32, gain: f32) -> f32 {
        self.offset(-x, x, gain)
    }

    /// One wandering line, as Rough.js's `_line`.
    fn line(&mut self, a: Pt, b: Pt, start: bool, overlay: bool, out: &mut Vec<Op>) {
        let len_sq = (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2);
        let len = len_sq.sqrt();
        let gain = if len < 200.0 {
            1.0
        } else if len > 500.0 {
            0.4
        } else {
            -0.001_666_8 * len + 1.233_334
        };
        let mut off = self.o.max_offset;
        if off * off * 100.0 > len_sq {
            off = len / 10.0;
        }
        let half = off / 2.0;
        let diverge = 0.2 + self.rng.next() * 0.2;
        let mut mid_x = self.o.bowing * self.o.max_offset * (b.1 - a.1) / 200.0;
        let mut mid_y = self.o.bowing * self.o.max_offset * (a.0 - b.0) / 200.0;
        mid_x = self.offset_opt(mid_x, gain);
        mid_y = self.offset_opt(mid_y, gain);
        let keep = self.o.keep_corners;
        let r = if overlay { half } else { off };
        if start {
            let (dx, dy) = if keep {
                (0.0, 0.0)
            } else {
                (self.offset_opt(r, gain), self.offset_opt(r, gain))
            };
            out.push(Op::Move((a.0 + dx, a.1 + dy)));
        }
        let c1 = (
            mid_x + a.0 + (b.0 - a.0) * diverge + self.offset_opt(r, gain),
            mid_y + a.1 + (b.1 - a.1) * diverge + self.offset_opt(r, gain),
        );
        let c2 = (
            mid_x + a.0 + 2.0 * (b.0 - a.0) * diverge + self.offset_opt(r, gain),
            mid_y + a.1 + 2.0 * (b.1 - a.1) * diverge + self.offset_opt(r, gain),
        );
        let end = if keep {
            b
        } else {
            (
                b.0 + self.offset_opt(r, gain),
                b.1 + self.offset_opt(r, gain),
            )
        };
        out.push(Op::Curve(c1, c2, end));
    }

    /// A line drawn twice, unless the stroke is dashed or dotted.
    pub fn double_line(&mut self, a: Pt, b: Pt, out: &mut Vec<Op>) {
        self.line(a, b, true, false, out);
        if self.o.multi {
            self.line(a, b, true, true, out);
        }
    }

    /// A cubic curve drawn by hand, as Rough.js's `_bezierTo`.
    fn bezier(&mut self, from: Pt, c1: Pt, c2: Pt, to: Pt, out: &mut Vec<Op>) {
        let ros = [self.o.max_offset.max(1.0), self.o.max_offset.max(1.0) + 0.3];
        let times = if self.o.multi { 2 } else { 1 };
        let keep = self.o.keep_corners;
        for (i, r) in ros.iter().enumerate().take(times) {
            if i == 0 || keep {
                out.push(Op::Move(from));
            } else {
                let (dx, dy) = (self.offset_opt(ros[0], 1.0), self.offset_opt(ros[0], 1.0));
                out.push(Op::Move((from.0 + dx, from.1 + dy)));
            }
            let end = if keep {
                to
            } else {
                (
                    to.0 + self.offset_opt(*r, 1.0),
                    to.1 + self.offset_opt(*r, 1.0),
                )
            };
            let a = (
                c1.0 + self.offset_opt(*r, 1.0),
                c1.1 + self.offset_opt(*r, 1.0),
            );
            let b = (
                c2.0 + self.offset_opt(*r, 1.0),
                c2.1 + self.offset_opt(*r, 1.0),
            );
            out.push(Op::Curve(a, b, end));
        }
    }

    /// A smooth curve through points (Catmull-Rom as Rough.js's `_curve`).
    fn through(points: &[Pt], out: &mut Vec<Op>) {
        if points.len() < 4 {
            if let [a, .., z] = points {
                out.push(Op::Move(*a));
                out.push(Op::Line(*z));
            }
            return;
        }
        out.push(Op::Move(points[1]));
        for i in 1..points.len() - 2 {
            let (p0, p1, p2, p3) = (points[i - 1], points[i], points[i + 1], points[i + 2]);
            let c1 = (p1.0 + (p2.0 - p0.0) / 6.0, p1.1 + (p2.1 - p0.1) / 6.0);
            let c2 = (p2.0 + (p1.0 - p3.0) / 6.0, p2.1 + (p1.1 - p3.1) / 6.0);
            out.push(Op::Curve(c1, c2, p2));
        }
    }

    fn curve_with_offset(&mut self, points: &[Pt], off: f32, out: &mut Vec<Op>) {
        let Some(&first) = points.first() else {
            return;
        };
        let mut ps = Vec::with_capacity(points.len() + 2);
        for _ in 0..2 {
            ps.push((
                first.0 + self.offset_opt(off, 1.0),
                first.1 + self.offset_opt(off, 1.0),
            ));
        }
        for (i, p) in points.iter().enumerate().skip(1) {
            ps.push((
                p.0 + self.offset_opt(off, 1.0),
                p.1 + self.offset_opt(off, 1.0),
            ));
            if i == points.len() - 1 {
                ps.push((
                    p.0 + self.offset_opt(off, 1.0),
                    p.1 + self.offset_opt(off, 1.0),
                ));
            }
        }
        Self::through(&ps, out);
    }

    /// A hand-drawn curve through points, as Rough.js's `curve`.
    pub fn curve(&mut self, points: &[Pt], out: &mut Vec<Op>) {
        let r = self.o.roughness;
        self.curve_with_offset(points, 1.0 + r * 0.2, out);
        if self.o.multi {
            self.curve_with_offset(points, 1.5 * (1.0 + r * 0.22), out);
        }
    }

    /// Straight lines between points, closed or not.
    pub fn polyline(&mut self, points: &[Pt], close: bool, out: &mut Vec<Op>) {
        for w in points.windows(2) {
            self.double_line(w[0], w[1], out);
        }
        if close && points.len() > 2 {
            self.double_line(points[points.len() - 1], points[0], out);
        }
    }

    /// A polygon with round corners: straight sides, and a curve at each corner `r` long.
    /// Returns the outline's points too, for its fill.
    pub fn round_polygon(&mut self, corners: &[Pt], r: f32, out: &mut Vec<Op>) -> Vec<Pt> {
        let n = corners.len();
        let mut outline = Vec::new();
        // Where each corner's curve starts and ends.
        let cuts: Vec<(Pt, Pt)> = (0..n)
            .map(|i| {
                let (prev, at, next) = (corners[(i + n - 1) % n], corners[i], corners[(i + 1) % n]);
                let toward = |p: Pt| {
                    let d = (p.0 - at.0).hypot(p.1 - at.1).max(0.001);
                    let t = (r / d).min(0.5);
                    (at.0 + (p.0 - at.0) * t, at.1 + (p.1 - at.1) * t)
                };
                (toward(prev), toward(next))
            })
            .collect();
        for i in 0..n {
            let (_, leave) = cuts[i];
            let (arrive, _) = cuts[(i + 1) % n];
            let at = corners[(i + 1) % n];
            let (_, next_leave) = cuts[(i + 1) % n];
            self.double_line(leave, arrive, out);
            // A quadratic corner as a cubic one.
            let c1 = (
                arrive.0 + (at.0 - arrive.0) * 2.0 / 3.0,
                arrive.1 + (at.1 - arrive.1) * 2.0 / 3.0,
            );
            let c2 = (
                next_leave.0 + (at.0 - next_leave.0) * 2.0 / 3.0,
                next_leave.1 + (at.1 - next_leave.1) * 2.0 / 3.0,
            );
            self.bezier(arrive, c1, c2, next_leave, out);
            outline.push(leave);
            for s in 0..=6 {
                let t = s as f32 / 6.0;
                outline.push(cubic(arrive, c1, c2, next_leave, t));
            }
        }
        outline
    }

    /// An ellipse in the box `w` × `h`, as Rough.js's `ellipse`. Returns its outline too.
    pub fn ellipse(&mut self, w: f32, h: f32, out: &mut Vec<Op>) -> Vec<Pt> {
        let (cx, cy) = (w / 2.0, h / 2.0);
        let psq = (TAU * (((w / 2.0).powi(2) + (h / 2.0).powi(2)) / 2.0).sqrt()).sqrt();
        let steps = self
            .o
            .curve_steps
            .max(self.o.curve_steps / 200f32.sqrt() * psq)
            .ceil();
        let inc = TAU / steps;
        let fit = 1.0 - self.o.curve_fitting;
        let rx = (w / 2.0).abs();
        let ry = (h / 2.0).abs();
        let rx = rx + self.offset_opt(rx * fit, 1.0);
        let ry = ry + self.offset_opt(ry * fit, 1.0);
        let most = self.offset(0.4, 1.0, 1.0);
        let overlap = inc * self.offset(0.1, most, 1.0);
        let (all, core) = self.ellipse_points(inc, (cx, cy), rx, ry, 1.0, overlap);
        Self::through(&all, out);
        if self.o.multi && self.o.roughness != 0.0 {
            let (all2, _) = self.ellipse_points(inc, (cx, cy), rx, ry, 1.5, 0.0);
            Self::through(&all2, out);
        }
        core
    }

    fn ellipse_points(
        &mut self,
        inc: f32,
        c: Pt,
        rx: f32,
        ry: f32,
        off: f32,
        overlap: f32,
    ) -> (Vec<Pt>, Vec<Pt>) {
        let mut all = Vec::new();
        let mut core = Vec::new();
        let at = |a: f32, k: f32| (c.0 + k * rx * a.cos(), c.1 + k * ry * a.sin());
        if self.o.roughness == 0.0 {
            let inc = inc / 4.0;
            all.push(at(-inc, 1.0));
            let mut a = 0.0;
            while a <= TAU {
                core.push(at(a, 1.0));
                all.push(at(a, 1.0));
                a += inc;
            }
            all.push(at(0.0, 1.0));
            all.push(at(inc, 1.0));
            return (all, core);
        }
        let rad = self.offset_opt(0.5, 1.0) - PI / 2.0;
        let jitter =
            |s: &mut Self, p: Pt| (p.0 + s.offset_opt(off, 1.0), p.1 + s.offset_opt(off, 1.0));
        let p = at(rad - inc, 0.9);
        all.push(jitter(self, p));
        let end = TAU + rad - 0.01;
        let mut a = rad;
        while a < end {
            let p = jitter(self, at(a, 1.0));
            core.push(p);
            all.push(p);
            a += inc;
        }
        let p = at(rad + TAU + overlap * 0.5, 1.0);
        all.push(jitter(self, p));
        let p = at(rad + overlap, 0.98);
        all.push(jitter(self, p));
        let p = at(rad + overlap * 0.5, 0.9);
        all.push(jitter(self, p));
        (all, core)
    }

    /// Pencil lines across a polygon, at Rough.js's slant; `cross` adds the other way.
    pub fn hachure(&mut self, polygon: &[Pt], cross: bool, out: &mut Vec<Op>) {
        let gap = self.o.hachure_gap.max(0.5);
        let angle = self.o.hachure_angle;
        for a in if cross {
            vec![angle, angle + 90.0]
        } else {
            vec![angle]
        } {
            for (p, q) in hatch_lines(polygon, gap, a) {
                // Rough.js draws fill lines twice too.
                self.double_line(p, q, out);
            }
        }
    }

    /// A solid fill's outline, nudged a little, as Rough.js's `solidFillPolygon`.
    pub fn solid(&mut self, polygon: &[Pt]) -> Vec<Pt> {
        let off = self.o.max_offset;
        polygon
            .iter()
            .map(|p| {
                (
                    p.0 + self.offset_opt(off, 1.0),
                    p.1 + self.offset_opt(off, 1.0),
                )
            })
            .collect()
    }
}

/// A point on a cubic curve.
pub fn cubic(a: Pt, b: Pt, c: Pt, d: Pt, t: f32) -> Pt {
    let u = 1.0 - t;
    (
        u * u * u * a.0 + 3.0 * u * u * t * b.0 + 3.0 * u * t * t * c.0 + t * t * t * d.0,
        u * u * u * a.1 + 3.0 * u * u * t * b.1 + 3.0 * u * t * t * c.1 + t * t * t * d.1,
    )
}

/// The parts of parallel lines `gap` apart, at `degrees`, that lie inside a polygon.
pub fn hatch_lines(polygon: &[Pt], gap: f32, degrees: f32) -> Vec<(Pt, Pt)> {
    if polygon.len() < 3 {
        return Vec::new();
    }
    // Turn the polygon so the lines run level, cut it with rows, and turn the cuts back.
    let (s, c) = (-degrees.to_radians()).sin_cos();
    let turn = |p: Pt, s: f32, c: f32| (p.0 * c - p.1 * s, p.0 * s + p.1 * c);
    let pts: Vec<Pt> = polygon.iter().map(|&p| turn(p, s, c)).collect();
    let (y0, y1) = pts
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
    let mut out = Vec::new();
    // More lines than anyone could see wouldn't be drawn in time.
    let gap = gap.max((y1 - y0) / 4000.0);
    let mut y = y0 + gap / 2.0;
    let mut xs = Vec::new();
    while y < y1 {
        xs.clear();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            if (a.1 <= y) != (b.1 <= y) {
                xs.push(a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0));
            }
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        for [a, b] in xs.as_chunks::<2>().0 {
            if b - a > 0.5 {
                out.push((turn((*a, y), -s, c), turn((*b, y), -s, c)));
            }
        }
        y += gap;
    }
    out
}

/// A pen stroke as a filled outline, after perfect-freehand: smoothed, thinner where the
/// pen moved fast, with round ends. `size` is the stroke's full width at its thickest.
pub fn pen_outline(points: &[Pt], size: f32) -> Vec<Pt> {
    let Some(&first) = points.first() else {
        return Vec::new();
    };
    // Streamline: each point eases toward the pen.
    let mut smooth: Vec<Pt> = vec![first];
    for &p in &points[1..] {
        let last = *smooth.last().unwrap_or(&first);
        let q = (
            last.0 + (p.0 - last.0) * 0.575,
            last.1 + (p.1 - last.1) * 0.575,
        );
        if (q.0 - last.0).hypot(q.1 - last.1) > 0.3 {
            smooth.push(q);
        }
    }
    if let Some(&end) = points.last() {
        smooth.push(end);
    }
    let r_full = size / 2.0;
    if smooth.len() < 3 {
        // A dot.
        let c = smooth[0];
        return (0..16)
            .map(|i| {
                let a = i as f32 / 16.0 * TAU;
                (c.0 + r_full * a.cos(), c.1 + r_full * a.sin())
            })
            .collect();
    }
    // Simulated pressure: slow is heavy, fast is light.
    let mut pressure = 0.5f32;
    let mut radii = Vec::with_capacity(smooth.len());
    for i in 0..smooth.len() {
        let d = if i == 0 {
            0.0
        } else {
            (smooth[i].0 - smooth[i - 1].0).hypot(smooth[i].1 - smooth[i - 1].1)
        };
        let speed = (d / size).min(1.0);
        let rp = (1.0 - speed).min(1.0);
        pressure = (pressure + (rp - pressure) * speed * 0.275).clamp(0.0, 1.0);
        let thin = 0.6;
        let eased = ((0.5 - thin * (0.5 - pressure)) * PI / 2.0).sin();
        radii.push((r_full * eased).max(0.4));
    }
    let n = smooth.len();
    let mut left = Vec::with_capacity(n);
    let mut right = Vec::with_capacity(n);
    for i in 0..n {
        let a = smooth[i.saturating_sub(1)];
        let b = smooth[(i + 1).min(n - 1)];
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx.hypot(dy).max(0.0001);
        let (nx, ny) = (-dy / len, dx / len);
        let p = smooth[i];
        let r = radii[i];
        left.push((p.0 + nx * r, p.1 + ny * r));
        right.push((p.0 - nx * r, p.1 - ny * r));
    }
    let cap = |c: Pt, from: Pt, r: f32, out: &mut Vec<Pt>| {
        // Half a circle from `from` round `c`.
        let a0 = (from.1 - c.1).atan2(from.0 - c.0);
        for s in 1..8 {
            let a = a0 + s as f32 / 8.0 * PI;
            out.push((c.0 + r * a.cos(), c.1 + r * a.sin()));
        }
    };
    let mut out = left.clone();
    cap(smooth[n - 1], left[n - 1], radii[n - 1], &mut out);
    out.extend(right.iter().rev());
    cap(smooth[0], right[0], radii[0], &mut out);
    out
}

/// Where an arrow's two head lines start, as Excalidraw's "arrow" head: 20° each side,
/// at most 30 units long and at most half the last segment.
pub fn arrow_head(tail: Pt, tip: Pt, width: f32) -> [Pt; 2] {
    let (dx, dy) = (tip.0 - tail.0, tip.1 - tail.1);
    let len = dx.hypot(dy).max(0.0001);
    let size = (24.0 + width * 2.0).min(len * 0.5);
    let (ux, uy) = (dx / len, dy / len);
    let back = (tip.0 - ux * size, tip.1 - uy * size);
    let side = |deg: f32| {
        let (s, c) = deg.to_radians().sin_cos();
        let (vx, vy) = (back.0 - tip.0, back.1 - tip.1);
        (tip.0 + vx * c - vy * s, tip.1 + vx * s + vy * c)
    };
    [side(20.0), side(-20.0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_match_rough_js() {
        // Rough.js: seed = Math.imul(48271, seed); ((2**31 - 1) & seed) / 2**31, from seed 1.
        let mut r = Rng(1);
        let first = r.next();
        assert!((first - 48271.0 / 2_147_483_648.0).abs() < 1e-9);
        let second = r.next();
        let want = ((48271i64 * 48271) & 0x7fff_ffff) as f64 / 2_147_483_648.0;
        assert!((second as f64 - want).abs() < 1e-6);
    }

    #[test]
    fn a_seed_draws_the_same_every_time_and_another_draws_otherwise() {
        let draw = |seed| {
            let mut r = Rough::new(Opts::excalidraw(1.0, 1, true), seed);
            let mut ops = Vec::new();
            r.polyline(&[(0.0, 0.0), (200.0, 0.0), (200.0, 100.0)], true, &mut ops);
            ops
        };
        assert_eq!(draw(7), draw(7));
        assert_ne!(draw(7), draw(8));
    }

    #[test]
    fn architect_lines_are_straight_and_artist_ones_bow_but_keep_their_ends() {
        let line = |sloppy| {
            let mut r = Rough::new(Opts::excalidraw(1.0, sloppy, true), 42);
            let mut ops = Vec::new();
            r.double_line((0.0, 0.0), (300.0, 0.0), &mut ops);
            ops
        };
        for op in line(0) {
            match op {
                Op::Move(p) => assert_eq!(p, (0.0, 0.0)),
                Op::Curve(a, b, z) => {
                    assert_eq!(z, (300.0, 0.0));
                    assert!(a.1.abs() < 1e-4 && b.1.abs() < 1e-4, "{a:?} {b:?}");
                }
                Op::Line(_) => {}
            }
        }
        let artist = line(1);
        // Drawn twice, ends kept, the middle off the straight line.
        assert_eq!(artist.len(), 4);
        assert!(
            artist
                .iter()
                .any(|op| matches!(op, Op::Curve(a, _, _) if a.1.abs() > 0.05))
        );
        assert!(artist.iter().all(|op| match op {
            Op::Move(p) => *p == (0.0, 0.0),
            Op::Curve(_, _, z) => *z == (300.0, 0.0),
            Op::Line(_) => true,
        }));
        // Cartoonist moves the ends too.
        let cartoon = line(2);
        assert!(
            cartoon
                .iter()
                .any(|op| matches!(op, Op::Move(p) if *p != (0.0, 0.0)))
        );
    }

    #[test]
    fn a_dashed_stroke_is_drawn_once() {
        let mut r = Rough::new(Opts::excalidraw(1.0, 1, false), 3);
        let mut ops = Vec::new();
        r.double_line((0.0, 0.0), (100.0, 0.0), &mut ops);
        assert_eq!(ops.len(), 2);
    }

    #[test]
    fn hachure_stays_inside_and_runs_at_its_gap() {
        let square = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
        let lines = hatch_lines(&square, 4.0, -41.0);
        // A 100 square's diagonal spread is about 141; at 4 apart that's about 35 lines.
        assert!((30..=40).contains(&lines.len()), "{}", lines.len());
        for (a, b) in &lines {
            for p in [a, b] {
                assert!(
                    p.0 > -0.01 && p.0 < 100.01 && p.1 > -0.01 && p.1 < 100.01,
                    "{p:?}"
                );
            }
        }
        let cross = {
            let mut r = Rough::new(Opts::excalidraw(1.0, 0, true), 1);
            let mut one = Vec::new();
            let mut two = Vec::new();
            r.hachure(&square, false, &mut one);
            r.hachure(&square, true, &mut two);
            (one.len(), two.len())
        };
        assert!(cross.1 > cross.0 * 3 / 2);
    }

    #[test]
    fn an_ellipse_goes_all_the_way_round() {
        let mut r = Rough::new(Opts::excalidraw(1.0, 1, true), 9);
        let mut ops = Vec::new();
        let outline = r.ellipse(200.0, 100.0, &mut ops);
        assert!(outline.len() >= 9);
        let (x0, x1) = outline
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
        assert!(x0 < 15.0 && x1 > 185.0, "{x0} {x1}");
        assert!(ops.iter().filter(|o| matches!(o, Op::Move(_))).count() == 2);
    }

    #[test]
    fn round_corners_cut_each_corner() {
        let mut r = Rough::new(Opts::excalidraw(1.0, 0, true), 1);
        let mut ops = Vec::new();
        let outline = r.round_polygon(
            &[(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (0.0, 60.0)],
            15.0,
            &mut ops,
        );
        assert!(!outline.contains(&(0.0, 0.0)));
        assert!(outline.iter().all(|p| p.0 >= -0.01 && p.1 >= -0.01));
        assert!(
            outline
                .iter()
                .any(|p| (p.0 - 15.0).abs() < 0.01 && p.1.abs() < 0.01)
        );
    }

    #[test]
    fn a_pen_stroke_is_a_closed_outline_round_its_points() {
        let pts: Vec<Pt> = (0..40)
            .map(|i| (i as f32 * 5.0, (i as f32 * 0.3).sin() * 20.0))
            .collect();
        let out = pen_outline(&pts, 8.0);
        assert!(out.len() > pts.len());
        let (x0, x1) = out
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
        assert!(x0 < 0.0 && x1 > 195.0, "{x0} {x1}");
        // No point strays further than half the width from the line.
        assert!(out.iter().all(|p| p.1.abs() < 20.0 + 8.0));
        // A single press is a dot.
        assert_eq!(pen_outline(&[(5.0, 5.0)], 6.0).len(), 16);
    }

    #[test]
    fn an_arrow_head_sits_behind_the_tip() {
        let [a, b] = arrow_head((0.0, 0.0), (100.0, 0.0), 1.0);
        assert!(a.0 < 100.0 && b.0 < 100.0);
        assert!((a.1 + b.1).abs() < 1e-3, "the two sides mirror");
        assert!(a.1.abs() > 5.0);
    }
}
