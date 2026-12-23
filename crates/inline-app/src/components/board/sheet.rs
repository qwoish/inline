//! Part of a board as one picture. What's on it is worked out on the
//! window's thread, where the fonts are; the drawing runs in the background from the original
//! files, with no window, so it's as sharp as they are.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use gpui::{Hsla, Rgba};
use inline_core::{Align, Crop, Dash, Ink, Mark, Vault};
use resvg::tiny_skia::{
    Color, FillRule, FilterQuality, LineCap, LineJoin, Paint, Path, PathBuilder, Pattern, Pixmap,
    PixmapPaint, Rect as SkRect, Shader, SpreadMode, Stroke, StrokeDash, Transform,
};
use resvg::usvg;

use super::Rect;
use super::arrange::part_shown;
use super::rough::{Op, Pt, Sketch};
use crate::theme::board as unit;

/// The longest side a picture of a board can have.
const LONGEST: f32 = 4000.0;
/// Words in it are at least this big when nothing on the board asks for more.
const LEAST_SCALE: f32 = 2.0;
/// Under this many pixels a frame's name moves above its frame and stays this size.
const NAME_PX: f32 = 30.0;

/// Words already broken into lines, as the board breaks them.
#[derive(Debug, Clone, PartialEq)]
pub struct Words {
    /// Each line, and how far down its foot is.
    pub lines: Vec<(String, f32)>,
    /// Where they start, are centred or end, as `align` says.
    pub x: f32,
    pub align: Align,
    pub family: &'static str,
    pub bold: bool,
    pub size: f32,
    pub colour: Hsla,
}

/// One thing on it, in board units.
pub enum Part {
    Slab {
        rect: Rect,
        corner: f32,
        colour: Hsla,
        edge: Option<Hsla>,
    },
    Drawn {
        sketch: Sketch,
        at: (f32, f32),
        ink: Ink,
        stroke: Hsla,
        fill: Option<(Hsla, Hsla)>,
    },
    Picture {
        path: PathBuf,
        /// Your marks on it, with what it takes to draw them.
        marks: Option<(Vault, String, Vec<Mark>)>,
        crop: Option<Crop>,
        rect: Rect,
        corner: f32,
        play: bool,
    },
    Words(Words),
    /// A frame's name, which goes above its frame when it would be too small to read.
    Name {
        frame: Rect,
        words: Words,
    },
}

/// What to draw: the part of the board, what's behind it, and everything on it, lowest first.
pub struct Sheet {
    pub area: Rect,
    pub ground: Hsla,
    pub parts: Vec<Part>,
}

/// The picture drawn: its size and its pixels, red, green and blue.
pub struct Drawn {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl Drawn {
    pub fn png(&self) -> Option<Vec<u8>> {
        crate::clipboard::rgb_to_png(self.width, self.height, &self.rgb)
    }
}

/// Draws it. Slow with many big pictures: call it off the window's thread.
pub fn draw(mut sheet: Sheet) -> Result<Drawn, String> {
    let too_big = || "That's too much for one picture.".to_string();
    // As sharp as the sharpest picture on it, and never over the longest side.
    let mut scale = LEAST_SCALE;
    for p in &sheet.parts {
        if let Part::Picture {
            path, crop, rect, ..
        } = p
            && let Ok((w, h)) = inline_core::image_size(path)
        {
            let part = part_shown(*crop, (w as f32, h as f32), rect.w / rect.h.max(1.0));
            scale = scale.max(w as f32 * part[2] / rect.w.max(1.0));
        }
    }
    let fits = |a: &Rect| LONGEST / a.w.max(a.h).max(1.0);
    let mut s = scale.min(fits(&sheet.area));
    // Names that move above their frame need room at the top.
    let above = |s: f32, w: &Words| w.size * s < NAME_PX;
    let top = sheet
        .parts
        .iter()
        .filter_map(|p| match p {
            Part::Name { frame, words } if above(s, words) => {
                Some(frame.y - NAME_PX * 1.8 / s - sheet.area.y)
            }
            _ => None,
        })
        .fold(0.0, f32::min);
    sheet.area.y += top;
    sheet.area.h -= top;
    s = s.min(fits(&sheet.area));

    let (w, h) = (
        (sheet.area.w * s).round().max(1.0) as u32,
        (sheet.area.h * s).round().max(1.0) as u32,
    );
    let mut map = Pixmap::new(w, h).ok_or_else(too_big)?;
    map.fill(colour_of(sheet.ground));
    let to = Transform::from_translate(-sheet.area.x, -sheet.area.y).post_scale(s, s);
    for part in &sheet.parts {
        match part {
            Part::Slab {
                rect,
                corner,
                colour,
                edge,
            } => {
                if let Some(p) = rounded(*rect, *corner) {
                    fill(&mut map, &p, *colour, to);
                    if let Some(c) = edge {
                        let line = Stroke {
                            width: 1.0,
                            ..Stroke::default()
                        };
                        map.stroke_path(&p, &paint(*c), &line, to, None);
                    }
                }
            }
            Part::Drawn {
                sketch,
                at,
                ink,
                stroke,
                fill,
            } => sketch_on(
                &mut map,
                sketch,
                ink,
                *stroke,
                *fill,
                to.pre_translate(at.0, at.1),
            ),
            Part::Picture { .. } => picture_on(&mut map, part, to, s),
            Part::Words(words) => words_on(&mut map, std::slice::from_ref(words), to),
            Part::Name { frame, words } => {
                if above(s, words) {
                    let size = NAME_PX / s;
                    let name = Words {
                        lines: vec![(
                            words.lines.first().map(|l| l.0.clone()).unwrap_or_default(),
                            frame.y - size * 0.55,
                        )],
                        x: frame.x,
                        size,
                        ..words.clone()
                    };
                    words_on(&mut map, &[name], to);
                } else {
                    words_on(&mut map, std::slice::from_ref(words), to);
                }
            }
        }
    }
    let mut rgb = Vec::with_capacity(map.data().len() / 4 * 3);
    // The ground covers all of it, so nothing is see-through.
    for px in map.data().as_chunks::<4>().0 {
        rgb.extend_from_slice(&px[..3]);
    }
    Ok(Drawn {
        width: w,
        height: h,
        rgb,
    })
}

fn colour_of(c: Hsla) -> Color {
    let c = Rgba::from(c);
    let v = |v: f32| v.clamp(0.0, 1.0);
    Color::from_rgba(v(c.r), v(c.g), v(c.b), v(c.a)).unwrap_or(Color::BLACK)
}

fn paint(c: Hsla) -> Paint<'static> {
    Paint {
        shader: Shader::SolidColor(colour_of(c)),
        anti_alias: true,
        ..Paint::default()
    }
}

fn fill(map: &mut Pixmap, p: &Path, c: Hsla, to: Transform) {
    map.fill_path(p, &paint(c), FillRule::Winding, to, None);
}

/// A box with round corners.
fn rounded(r: Rect, corner: f32) -> Option<Path> {
    let c = corner.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    if c < 0.01 {
        return Some(PathBuilder::from_rect(SkRect::from_xywh(
            r.x, r.y, r.w, r.h,
        )?));
    }
    // How far a curve's handles sit from the corner of a quarter circle.
    let k = c * 0.447_715;
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let mut b = PathBuilder::new();
    b.move_to(x0 + c, y0);
    b.line_to(x1 - c, y0);
    b.cubic_to(x1 - k, y0, x1, y0 + k, x1, y0 + c);
    b.line_to(x1, y1 - c);
    b.cubic_to(x1, y1 - k, x1 - k, y1, x1 - c, y1);
    b.line_to(x0 + c, y1);
    b.cubic_to(x0 + k, y1, x0, y1 - k, x0, y1 - c);
    b.line_to(x0, y0 + c);
    b.cubic_to(x0, y0 + k, x0 + k, y0, x0 + c, y0);
    b.close();
    b.finish()
}

fn polygon(points: &[Pt]) -> Option<Path> {
    let mut b = PathBuilder::new();
    let (first, rest) = points.split_first()?;
    b.move_to(first.0, first.1);
    for p in rest {
        b.line_to(p.0, p.1);
    }
    b.close();
    b.finish()
}

fn path_of(ops: &[Op]) -> Option<Path> {
    let mut b = PathBuilder::new();
    for op in ops {
        match *op {
            Op::Move(p) => b.move_to(p.0, p.1),
            Op::Line(p) => b.line_to(p.0, p.1),
            Op::Curve(c1, c2, e) => b.cubic_to(c1.0, c1.1, c2.0, c2.1, e.0, e.1),
        }
    }
    b.finish()
}

/// A hand-drawn shape, the way [`super::ink::paint`] draws it in the window.
fn sketch_on(
    map: &mut Pixmap,
    s: &Sketch,
    ink: &Ink,
    stroke: Hsla,
    fills: Option<(Hsla, Hsla)>,
    to: Transform,
) {
    let line = |width: f32| Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    if let Some((wash, hatch)) = fills {
        for p in s.fill.iter().filter_map(|a| polygon(a)) {
            fill(map, &p, wash, to);
        }
        if let Some(p) = path_of(&s.hatch) {
            map.stroke_path(&p, &paint(hatch), &line(ink.width.units() / 2.0), to, None);
        }
    }
    let mut w = ink.width.units();
    let dash = match ink.dash {
        Dash::Solid => None,
        Dash::Dashed => Some(vec![8.0, 8.0 + w]),
        Dash::Dotted => Some(vec![1.5, 6.0 + w]),
    };
    if dash.is_some() {
        w += 0.5;
    }
    if let Some(p) = path_of(&s.stroke) {
        let mut l = line(w);
        if let Some(d) = dash {
            l.line_cap = LineCap::Butt;
            l.dash = StrokeDash::new(d, 0.0);
        }
        map.stroke_path(&p, &paint(stroke), &l, to, None);
    }
    if let Some(p) = path_of(&s.heads) {
        map.stroke_path(&p, &paint(stroke), &line(w), to, None);
    }
    for p in s.ink_fill.iter().filter_map(|a| polygon(a)) {
        fill(map, &p, stroke, to);
    }
}

/// A picture from its original, cut to what the board shows of it.
fn picture_on(map: &mut Pixmap, part: &Part, to: Transform, s: f32) {
    let Part::Picture {
        path,
        marks,
        crop,
        rect,
        corner,
        play,
    } = part
    else {
        return;
    };
    // On whole pixels, so its edges stay sharp.
    let mut p0 = resvg::tiny_skia::Point::from_xy(rect.x, rect.y);
    to.map_point(&mut p0);
    let (x, y) = (p0.x.round(), p0.y.round());
    let (w, h) = (
        (rect.w * s).round().max(1.0) as u32,
        (rect.h * s).round().max(1.0) as u32,
    );
    let marked = marks.as_ref().and_then(|(vault, rel, marks)| {
        let png = vault.markup_png(rel, marks).ok()?;
        image::load_from_memory(&png).ok()
    });
    let shown = marked.or_else(|| crate::clipboard::picture_of(path, LONGEST as u32));
    let here = Transform::from_translate(x, y);
    let at_0 = Rect {
        x: 0.0,
        y: 0.0,
        w: w as f32,
        h: h as f32,
    };
    let Some(shape) = rounded(at_0, corner * s) else {
        return;
    };
    let picture = shown.and_then(|img| {
        let (iw, ih) = (img.width(), img.height());
        let [px, py, pw, ph] = part_shown(*crop, (iw as f32, ih as f32), rect.w / rect.h.max(1.0));
        let cut = |v: f32, of: u32| ((v * of as f32).round() as u32).min(of.saturating_sub(1));
        let (cx, cy) = (cut(px, iw), cut(py, ih));
        let (cw, ch) = (
            ((pw * iw as f32).round() as u32).clamp(1, iw - cx),
            ((ph * ih as f32).round() as u32).clamp(1, ih - cy),
        );
        let part = img.crop_imm(cx, cy, cw, ch);
        let small = if (cw, ch) == (w, h) {
            part.to_rgba8()
        } else {
            part.resize_exact(w, h, image::imageops::FilterType::CatmullRom)
                .to_rgba8()
        };
        let mut pix = Pixmap::new(w, h)?;
        for (to, from) in pix.pixels_mut().iter_mut().zip(small.pixels()) {
            let [r, g, b, a] = from.0;
            *to = resvg::tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
        }
        Some(pix)
    });
    match &picture {
        Some(pix) => {
            let brush = Paint {
                shader: Pattern::new(
                    pix.as_ref(),
                    SpreadMode::Pad,
                    FilterQuality::Nearest,
                    1.0,
                    Transform::identity(),
                ),
                anti_alias: true,
                ..Paint::default()
            };
            map.fill_path(&shape, &brush, FillRule::Winding, here, None);
        }
        None => fill(map, &shape, gpui::black().opacity(0.2), here),
    }
    if *play {
        // The round mark a video has on the board, at its foot.
        let (cx, cy, r) = (23.0 * s, h as f32 - 23.0 * s, 13.0 * s);
        if let Some(c) = PathBuilder::from_circle(cx, cy, r) {
            fill(map, &c, gpui::black().opacity(unit::PLAY_BADGE), here);
        }
        let t = 5.0 * s;
        if let Some(p) = polygon(&[(cx - t * 0.7, cy - t), (cx + t, cy), (cx - t * 0.7, cy + t)]) {
            fill(map, &p, gpui::white(), here);
        }
    }
}

/// Our own fonts, and Windows' as well once some words need a letter ours don't have.
fn fonts(all: bool) -> Arc<usvg::fontdb::Database> {
    static OURS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    static ALL: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    let cell = if all { &ALL } else { &OURS };
    cell.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        for f in crate::assets::fonts() {
            db.load_font_data(f.to_vec());
        }
        if all {
            db.load_system_fonts();
        }
        Arc::new(db)
    })
    .clone()
}

/// Letters our own fonts have: Latin, and the marks used in writing.
fn plain(c: char) -> bool {
    matches!(c, '\t' | '\n' | ' '..='\u{17f}' | '\u{2010}'..='\u{2026}' | '\u{20ac}' | '\u{2122}')
}

/// The words as an SVG the size of the whole picture.
fn words_svg(all: &[Words], to: Transform, w: u32, h: u32) -> String {
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\"><g transform=\"matrix({} 0 0 {} {} {})\">",
        to.sx, to.sy, to.tx, to.ty
    );
    for t in all {
        let c = Rgba::from(t.colour);
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let _ = write!(
            svg,
            "<g font-family=\"{}\" font-size=\"{}\" font-weight=\"{}\" text-anchor=\"{}\" fill=\"#{:02x}{:02x}{:02x}\" fill-opacity=\"{}\">",
            t.family,
            t.size,
            if t.bold { 600 } else { 400 },
            match t.align {
                Align::Left => "start",
                Align::Center => "middle",
                Align::Right => "end",
            },
            byte(c.r),
            byte(c.g),
            byte(c.b),
            c.a
        );
        for (line, foot) in t.lines.iter().filter(|l| !l.0.trim().is_empty()) {
            let _ = write!(
                svg,
                "<text xml:space=\"preserve\" x=\"{}\" y=\"{foot}\">",
                t.x
            );
            for c in line.chars() {
                match c {
                    '&' => svg.push_str("&amp;"),
                    '<' => svg.push_str("&lt;"),
                    '>' => svg.push_str("&gt;"),
                    '\t' => svg.push(' '),
                    c if c.is_control() => {}
                    c => svg.push(c),
                }
            }
            svg.push_str("</text>");
        }
        svg.push_str("</g>");
    }
    svg.push_str("</g></svg>");
    svg
}

fn words_on(map: &mut Pixmap, all: &[Words], to: Transform) {
    // Only as big as the words, so a board with many of them doesn't draw all of itself
    // again for each.
    let Some((x0, y0, x1, y1)) = all
        .iter()
        .flat_map(|t| {
            t.lines.iter().map(move |(line, foot)| {
                // Wider than any font draws it, and never cut off.
                let wide = (line.chars().count() as f32 + 2.0) * t.size * 1.1;
                let left = match t.align {
                    Align::Left => t.x - t.size,
                    Align::Center => t.x - wide / 2.0,
                    Align::Right => t.x - wide,
                };
                (
                    left,
                    foot - t.size * 1.6,
                    left + wide + t.size,
                    foot + t.size,
                )
            })
        })
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
    else {
        return;
    };
    let px = |v: f32, by: f32, plus: f32| v * by + plus;
    let left = px(x0, to.sx, to.tx).floor().max(0.0);
    let top = px(y0, to.sy, to.ty).floor().max(0.0);
    let right = px(x1, to.sx, to.tx).ceil().min(map.width() as f32);
    let foot = px(y1, to.sy, to.ty).ceil().min(map.height() as f32);
    if right <= left || foot <= top {
        return;
    }
    let (w, h) = ((right - left) as u32, (foot - top) as u32);
    let other = all
        .iter()
        .flat_map(|t| &t.lines)
        .any(|(l, _)| l.chars().any(|c| !plain(c)));
    let options = usvg::Options {
        fontdb: fonts(other),
        ..usvg::Options::default()
    };
    let svg = words_svg(all, to.post_translate(-left, -top), w, h);
    let Ok(tree) = usvg::Tree::from_str(&svg, &options) else {
        return;
    };
    let Some(mut own) = Pixmap::new(w, h) else {
        return;
    };
    resvg::render(&tree, Transform::identity(), &mut own.as_mut());
    map.draw_pixmap(
        left as i32,
        top as i32,
        own.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(d: &Drawn, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * d.width + x) * 3) as usize;
        [d.rgb[i], d.rgb[i + 1], d.rgb[i + 2]]
    }

    fn area(w: f32, h: f32) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        }
    }

    fn words(text: &str) -> Words {
        Words {
            lines: vec![(text.into(), 60.0)],
            x: 10.0,
            align: Align::Left,
            family: unit::HAND,
            bold: false,
            size: 50.0,
            colour: gpui::white(),
        }
    }

    fn inked(d: &Drawn) -> usize {
        d.rgb.chunks(3).filter(|p| p[0] > 128).count()
    }

    #[test]
    fn a_picture_keeps_its_own_pixels_and_only_its_crop_shows() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("p.png");
        // Red at the left, green at the right.
        let img = image::RgbaImage::from_fn(800, 400, |x, _| {
            image::Rgba(if x < 400 {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 255]
            })
        });
        img.save(&file).unwrap();
        let sheet = |crop, w: f32| Sheet {
            area: area(w + 20.0, 120.0),
            ground: gpui::black(),
            parts: vec![Part::Picture {
                path: file.clone(),
                marks: None,
                crop,
                rect: Rect {
                    x: 10.0,
                    y: 10.0,
                    w,
                    h: 100.0,
                },
                corner: 0.0,
                play: false,
            }],
        };
        // 200 units show 800 pixels: four to one.
        let d = draw(sheet(None, 200.0)).unwrap();
        assert_eq!((d.width, d.height), (880, 480));
        assert_eq!(at(&d, 5, 5), [0, 0, 0]);
        assert_eq!(at(&d, 60, 200), [255, 0, 0]);
        assert_eq!(at(&d, 800, 200), [0, 255, 0]);
        let d = draw(sheet(Some([0.5, 0.0, 0.5, 1.0]), 100.0)).unwrap();
        assert_eq!(at(&d, 60, 200), [0, 255, 0], "only the right half");
    }

    #[test]
    fn it_never_goes_over_the_longest_side() {
        let d = draw(Sheet {
            area: area(9000.0, 3000.0),
            ground: gpui::white(),
            parts: vec![],
        })
        .unwrap();
        assert_eq!((d.width, d.height), (4000, 1333));
        assert!(d.png().is_some_and(|p| p.starts_with(b"\x89PNG")));
    }

    #[test]
    fn words_are_drawn_in_every_font_and_every_script() {
        for family in [unit::HAND, unit::NORMAL, unit::CODE, crate::theme::SANS] {
            let sheet = |text: &str| Sheet {
                area: area(400.0, 90.0),
                ground: gpui::black(),
                parts: vec![Part::Words(Words {
                    family,
                    ..words(text)
                })],
            };
            let some = inked(&draw(sheet("Loading & <b>")).unwrap());
            assert!(some > 1500, "{family}: {some}");
        }
        let sheet = Sheet {
            area: area(400.0, 90.0),
            ground: gpui::black(),
            parts: vec![Part::Words(words("日本語"))],
        };
        assert!(inked(&draw(sheet).unwrap()) > 1500, "Windows' fonts help");
    }

    #[test]
    fn a_name_too_small_to_read_goes_above_its_frame() {
        let sheet = |wide: f32| Sheet {
            area: Rect {
                x: 0.0,
                y: 100.0,
                w: wide,
                h: 600.0,
            },
            ground: gpui::black(),
            parts: vec![
                Part::Slab {
                    rect: Rect {
                        x: 0.0,
                        y: 100.0,
                        w: wide,
                        h: 600.0,
                    },
                    corner: 0.0,
                    colour: gpui::blue(),
                    edge: None,
                },
                Part::Name {
                    frame: Rect {
                        x: 0.0,
                        y: 100.0,
                        w: wide,
                        h: 600.0,
                    },
                    words: Words {
                        size: 17.0,
                        lines: vec![("Shooter menus".into(), 130.0)],
                        ..words("")
                    },
                },
            ],
        };
        // Big enough inside: the frame starts at the very top.
        let d = draw(sheet(900.0)).unwrap();
        assert_eq!(d.height, 1200);
        // Zoomed out, there's room above it with the name in it.
        let d = draw(sheet(8000.0)).unwrap();
        assert_eq!(d.width, 4000);
        assert!(d.height > 330, "{}", d.height);
        let top: usize = (0..36)
            .flat_map(|y| (0..300).map(move |x| (x, y)))
            .filter(|&(x, y)| at(&d, x, y) == [255, 255, 255])
            .count();
        assert!(top > 40, "{top}");
    }

    #[test]
    fn shapes_are_drawn_with_their_fill() {
        let ink = Ink {
            bg: Some("4".into()),
            ..Ink::default()
        };
        let sketch =
            super::super::ink::node_sketch(inline_core::NodeKind::Box, &ink, 100.0, 60.0, &[], 7);
        let d = draw(Sheet {
            area: area(120.0, 80.0),
            ground: gpui::black(),
            parts: vec![Part::Drawn {
                sketch,
                at: (10.0, 10.0),
                ink,
                stroke: gpui::white(),
                fill: Some((gpui::green(), gpui::green())),
            }],
        })
        .unwrap();
        assert!(inked(&d) > 400, "its outline");
        assert!(
            d.rgb.chunks(3).filter(|p| p[1] > 90 && p[0] < 60).count() > 400,
            "its fill"
        );
    }
}
