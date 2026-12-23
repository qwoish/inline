//! Inline's own snip: the screen stops the moment you press the key, and you
//! drag over the part you want. Windows' snipping app takes most of a second to start; this is
//! already here.
//!
//! It runs on a thread of its own with a plain window over every display, drawn with GDI from
//! one picture of the screen. Nothing it does waits for the rest of Inline, or holds it up.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_TRANSITIONS_FORCEDISABLED, DwmFlush,
    DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VIRTUAL_KEY, VK_DOWN, VK_ESCAPE, VK_LEFT,
    VK_RETURN, VK_RIGHT, VK_SHIFT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, w};

use crate::clipboard::{self, CapturedImage};
use crate::platform;

/// A picture that stands for the screen in a test run, so none is ever read.
pub const TEST_SCREEN: &str = "INLINE_SNIP_PICTURE";

/// Moved less than this, a press is a click.
const CLICK_PX: i32 = 4;
const INK: u32 = 0x00F4_F4F4;
const PILL: u32 = 0x002C_2C2C;
const HINT: &str = "Drag for a part.  Click a window.  Enter for the whole screen.  Esc to stop.";
const HINT_COLOUR: &str = "Click a colour to copy it.  Arrows move by a pixel.  Esc to stop.";
/// The loupe: this many pixels across, each this big, with this much round them.
const SEEN: i32 = 11;
const CELL: f32 = 12.0;
const FRAME: f32 = 6.0;
/// The line under them with the colour and its name.
const NAMED: f32 = 34.0;
/// How long the loupe says it's copied before it goes.
const SAYS_MS: u32 = 420;
/// When nothing opens after a snip unless you ask for it.
const HINT_NOTE: &str = "Drag for a part.  Click a window.  Enter for the whole screen.  Hold Shift to write about it.  Esc to stop.";

/// How a snip ended.
pub enum Snip {
    /// The picture, and whether Shift was down when it was taken.
    Taken(CapturedImage, bool),
    /// Left without taking anything.
    Left,
    /// The screen couldn't be read, so Windows' own snip has to do it.
    CannotSee,
}

pub struct Options {
    /// Says that Shift opens Quick capture with it.
    pub offer_note: bool,
    /// Something of Inline's was just put away and mustn't be in the picture.
    pub wait_a_frame: bool,
    pub to_clipboard: bool,
}

static OPEN: AtomicBool = AtomicBool::new(false);

/// Whether a test run gave a picture to snip from.
pub fn has_test_screen() -> bool {
    std::env::var_os(TEST_SCREEN).is_some()
}

/// Puts the snip over the screen. `done` runs on its thread when it's over. False when one is
/// already up.
pub fn open(options: Options, done: impl FnOnce(Snip) + Send + 'static) -> bool {
    if OPEN.swap(true, Ordering::SeqCst) {
        return false;
    }
    let started = std::thread::Builder::new()
        .name("snip".into())
        .spawn(move || {
            let end = run(&options);
            OPEN.store(false, Ordering::SeqCst);
            done(end);
        });
    if started.is_err() {
        OPEN.store(false, Ordering::SeqCst);
    }
    started.is_ok()
}

/// Puts a loupe over the screen to click one colour with. `done` runs on its thread with red,
/// green and blue, or nothing when you left. False when a snip is already up.
pub fn open_loupe(done: impl FnOnce(Option<[u8; 3]>) + Send + 'static) -> bool {
    if OPEN.swap(true, Ordering::SeqCst) {
        return false;
    }
    let started = std::thread::Builder::new()
        .name("loupe".into())
        .spawn(move || {
            let part = Stage::new(true).and_then(pick).flatten();
            OPEN.store(false, Ordering::SeqCst);
            done(part.and_then(|(_, _, rgb)| rgb.first_chunk().copied()));
        });
    if started.is_err() {
        OPEN.store(false, Ordering::SeqCst);
    }
    started.is_ok()
}

fn run(options: &Options) -> Snip {
    if options.wait_a_frame {
        // SAFETY: Waits until what was just hidden is off the screen.
        unsafe {
            let _ = DwmFlush();
            let _ = DwmFlush();
        }
    }
    let Some(mut stage) = Stage::new(false) else {
        return Snip::CannotSee;
    };
    if options.offer_note {
        stage.says = HINT_NOTE;
    }
    let Some(part) = pick(stage) else {
        return Snip::CannotSee;
    };
    let Some((width, height, rgb)) = part else {
        return Snip::Left;
    };
    // SAFETY: Only asks whether a key is down.
    let shift = unsafe { GetAsyncKeyState(VK_SHIFT.0.into()) } < 0;
    let Some(png) = clipboard::rgb_to_png(width, height, &rgb) else {
        return Snip::CannotSee;
    };
    let mut sequence = None;
    if options.to_clipboard && clipboard::copy_picture(&png, width, height, &rgb).is_ok() {
        sequence = Some(platform::clipboard_sequence());
    }
    Snip::Taken(CapturedImage::from_png_bytes(png, sequence), shift)
}

/// A picture in memory that GDI draws on, four bytes a pixel, top row first.
struct Sheet {
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    bits: *mut u32,
    w: i32,
    h: i32,
}

impl Sheet {
    fn new(w: i32, h: i32) -> Option<Self> {
        if w <= 0 || h <= 0 {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: A drawing surface of our own; `info` describes it, and `drop` gives back
        // everything made here.
        unsafe {
            let dc = CreateCompatibleDC(None);
            match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bitmap) if !bits.is_null() => Some(Self {
                    dc,
                    bitmap,
                    before: SelectObject(dc, bitmap.into()),
                    bits: bits.cast(),
                    w,
                    h,
                }),
                _ => {
                    let _ = DeleteDC(dc);
                    None
                }
            }
        }
    }

    fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: The section holds w × h pixels of four bytes for as long as `self` lives,
        // and GDI is done with them after the flush.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize)
        }
    }

    fn copy(&self, from: &Sheet, part: &RECT) {
        let (w, h) = (part.right - part.left, part.bottom - part.top);
        if w > 0 && h > 0 {
            // SAFETY: Copies between two surfaces of ours; GDI cuts the part to both.
            unsafe {
                let _ = BitBlt(
                    self.dc,
                    part.left,
                    part.top,
                    w,
                    h,
                    Some(from.dc),
                    part.left,
                    part.top,
                    SRCCOPY,
                );
            }
        }
    }

    fn fill(&self, part: RECT, colour: u32) {
        // SAFETY: Fills our own surface with a brush made and deleted here.
        unsafe {
            let brush = CreateSolidBrush(COLORREF(colour));
            FillRect(self.dc, &part, brush);
            let _ = DeleteObject(brush.into());
        }
    }

    /// A plain rounded shape with smooth edges.
    fn pill(&mut self, at: RECT, radius: f32, colour: u32) {
        let (w, h) = (self.w, self.h);
        let pixels = self.pixels();
        let (hw, hh) = (
            (at.right - at.left) as f32 / 2.0,
            (at.bottom - at.top) as f32 / 2.0,
        );
        let (cx, cy) = (at.left as f32 + hw, at.top as f32 + hh);
        for y in at.top.max(0)..at.bottom.min(h) {
            for x in at.left.max(0)..at.right.min(w) {
                let dx = ((x as f32 + 0.5 - cx).abs() - hw + radius).max(0.0);
                let dy = ((y as f32 + 0.5 - cy).abs() - hh + radius).max(0.0);
                let cover = (radius - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
                let p = &mut pixels[(y * w + x) as usize];
                *p = blend(*p, colour, cover);
            }
        }
    }

    fn words(&self, words: &str, mut at: RECT, font: HFONT) {
        let mut wide: Vec<u16> = words.encode_utf16().collect();
        // SAFETY: Draws on our own surface; the font outlives the call and is taken out again.
        unsafe {
            let was = SelectObject(self.dc, font.into());
            SetBkMode(self.dc, TRANSPARENT);
            SetTextColor(self.dc, COLORREF(0x00ED_EDED));
            DrawTextW(
                self.dc,
                &mut wide,
                &mut at,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(self.dc, was);
        }
    }

    fn width_of(&self, words: &str, font: HFONT) -> i32 {
        let wide: Vec<u16> = words.encode_utf16().collect();
        let mut size = Default::default();
        // SAFETY: Measures only, with a font that outlives the call.
        unsafe {
            let was = SelectObject(self.dc, font.into());
            let _ = GetTextExtentPoint32W(self.dc, &wide, &mut size);
            SelectObject(self.dc, was);
        }
        size.cx
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // SAFETY: Gives back what `new` made, once.
        unsafe {
            SelectObject(self.dc, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

fn blend(under: u32, over: u32, cover: f32) -> u32 {
    let part = |shift: u32| {
        let (a, b) = (
            ((under >> shift) & 0xFF) as f32,
            ((over >> shift) & 0xFF) as f32,
        );
        ((a + (b - a) * cover).round() as u32) << shift
    };
    part(0) | part(8) | part(16)
}

fn meet(a: &RECT, b: &RECT) -> RECT {
    RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    }
}

fn around(a: &RECT, b: &RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

fn holds(r: &RECT, p: POINT) -> bool {
    (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y)
}

fn moved(r: RECT, x: i32, y: i32) -> RECT {
    RECT {
        left: r.left + x,
        top: r.top + y,
        right: r.right + x,
        bottom: r.bottom + y,
    }
}

/// The part between two corners, whichever way it was dragged.
fn between(a: POINT, b: POINT) -> RECT {
    RECT {
        left: a.x.min(b.x),
        top: a.y.min(b.y),
        right: a.x.max(b.x),
        bottom: a.y.max(b.y),
    }
}

struct Display {
    area: RECT,
    scale: f32,
}

/// Everything over the screen while a snip is up. Places count from the window's own corner.
struct Stage {
    /// Where it is on the desktop.
    area: RECT,
    /// What the hint at the top says.
    says: &'static str,
    /// Looking for one colour: nothing is dimmed, and a loupe goes with the mouse.
    loupe: bool,
    copied: bool,
    bright: Sheet,
    dim: Sheet,
    back: Sheet,
    displays: Vec<Display>,
    /// The windows on screen, the front one first.
    windows: Vec<RECT>,
    /// Where the mouse went down.
    from: Option<POINT>,
    mouse: POINT,
    /// The part shown bright, and all that's drawn round it.
    lit: RECT,
    drawn: RECT,
    /// The part to keep, once it's picked; empty when you left.
    end: Option<RECT>,
    over: bool,
}

impl Stage {
    fn new(loupe: bool) -> Option<Self> {
        let (area, bright, displays, windows) = match std::env::var_os(TEST_SCREEN) {
            Some(file) => test_screen(PathBuf::from(file))?,
            None => the_screen()?,
        };
        let (w, h) = (bright.w, bright.h);
        let mut bright = bright;
        // The loupe dims nothing.
        let mut dim = if loupe {
            Sheet::new(1, 1)
        } else {
            Sheet::new(w, h)
        }?;
        for (to, from) in dim.pixels().iter_mut().zip(bright.pixels().iter()) {
            // A little under half as bright.
            *to = ((from >> 1) & 0x007F_7F7F) - ((from >> 4) & 0x000F_0F0F);
        }
        let back = Sheet::new(w, h)?;
        let mut mouse = POINT::default();
        // SAFETY: Reads where the mouse is into a local.
        unsafe {
            let _ = GetCursorPos(&mut mouse);
        }
        mouse.x -= area.left;
        mouse.y -= area.top;
        let mut stage = Self {
            area,
            says: if loupe { HINT_COLOUR } else { HINT },
            loupe,
            copied: false,
            bright,
            dim,
            back,
            displays,
            windows,
            from: None,
            mouse,
            lit: RECT::default(),
            drawn: RECT::default(),
            end: None,
            over: false,
        };
        stage.lit = stage.under_mouse();
        let all = stage.all();
        stage.draw(all);
        Some(stage)
    }

    fn all(&self) -> RECT {
        RECT {
            left: 0,
            top: 0,
            right: self.back.w,
            bottom: self.back.h,
        }
    }

    fn display(&self) -> Option<&Display> {
        self.displays
            .iter()
            .find(|d| holds(&d.area, self.mouse))
            .or(self.displays.first())
    }

    /// The window a click takes, or the display where there's none.
    fn under_mouse(&self) -> RECT {
        if self.loupe {
            let (x, y) = (
                self.mouse.x.min(self.back.w - 1),
                self.mouse.y.min(self.back.h - 1),
            );
            return RECT {
                left: x,
                top: y,
                right: x + 1,
                bottom: y + 1,
            };
        }
        let screen = self.display().map_or(self.all(), |d| d.area);
        self.windows
            .iter()
            .find(|w| holds(w, self.mouse))
            .map_or(screen, |w| meet(w, &self.all()))
    }

    fn dragging(&self) -> bool {
        !self.loupe
            && self.from.is_some_and(|f| {
                (f.x - self.mouse.x).abs() >= CLICK_PX || (f.y - self.mouse.y).abs() >= CLICK_PX
            })
    }

    /// The mouse is here now. Gives the part to draw again.
    fn mouse_to(&mut self, x: i32, y: i32) -> Option<RECT> {
        self.mouse = POINT {
            x: x.clamp(0, self.back.w),
            y: y.clamp(0, self.back.h),
        };
        let lit = match self.from {
            Some(from) if self.dragging() => between(from, self.mouse),
            _ => self.under_mouse(),
        };
        if lit == self.lit || self.copied {
            return None;
        }
        self.lit = lit;
        let was = self.drawn;
        let all = self.all();
        let part = meet(&around(&was, &self.reach()), &all);
        self.draw(part);
        Some(part)
    }

    fn scale(&self) -> f32 {
        self.display().map_or(1.0, |d| d.scale)
    }

    /// The size written under the bright part, or over it at the bottom of the screen.
    fn label(&self) -> RECT {
        let k = self.scale();
        let (w, h, gap) = (
            (96.0 * k) as i32,
            (24.0 * k) as i32,
            (8.0 * k).round() as i32,
        );
        let edge = self.display().map_or(self.all(), |d| d.area);
        let below = self.lit.bottom + gap;
        let top = if below + h <= edge.bottom {
            below
        } else {
            (self.lit.bottom - gap - h).max(edge.top)
        };
        let left = self
            .lit
            .left
            .clamp(edge.left, (edge.right - w).max(edge.left));
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }

    /// Where the loupe is: beside the mouse, on the side where there's room.
    fn loupe_at(&self) -> RECT {
        let k = self.scale();
        let cells = SEEN * (CELL * k).round() as i32;
        let w = cells + 2 * (FRAME * k) as i32;
        let h = w + ((NAMED - FRAME) * k) as i32;
        let gap = (22.0 * k) as i32;
        let edge = self.display().map_or(self.all(), |d| d.area);
        let beside = |at: i32, size: i32, end: i32| match at + gap + size <= end {
            true => at + gap,
            false => at - gap - size,
        };
        let left = beside(self.lit.left, w, edge.right).max(edge.left);
        let top = beside(self.lit.top, h, edge.bottom).max(edge.top);
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }

    /// The pixels round the mouse, big, with the one it's on ringed and named.
    fn draw_loupe(&mut self) {
        let k = self.scale();
        let at = self.loupe_at();
        self.back.pill(at, 12.0 * k, PILL);
        let cell = (CELL * k).round() as i32;
        let pad = (FRAME * k) as i32;
        let (bw, bh) = (self.bright.w, self.bright.h);
        let (w, h) = (self.back.w, self.back.h);
        let (mx, my) = (self.lit.left, self.lit.top);
        let from = self.bright.pixels().as_ptr();
        let to = self.back.pixels();
        let side = SEEN * cell;
        let round = 7.0 * k;
        let half = side as f32 / 2.0;
        for y in 0..side {
            for x in 0..side {
                let (tx, ty) = (at.left + pad + x, at.top + pad + y);
                if !(0..w).contains(&tx) || !(0..h).contains(&ty) {
                    continue;
                }
                let (cx, cy) = (x / cell - SEEN / 2, y / cell - SEEN / 2);
                let (sx, sy) = (mx + cx, my + cy);
                let colour = if (0..bw).contains(&sx) && (0..bh).contains(&sy) {
                    // SAFETY: Inside the picture of the screen, which lives as long as `self`
                    // and isn't drawn on.
                    unsafe { *from.add((sy * bw + sx) as usize) }
                } else {
                    0x0014_1414
                };
                // The one it's on has a light ring in a dark one, to be seen on any colour.
                let (ix, iy) = (x % cell, y % cell);
                let from_edge = ix.min(iy).min(cell - 1 - ix).min(cell - 1 - iy);
                let line = k.round().max(1.0) as i32;
                let colour = match (cx, cy) == (0, 0) {
                    true if from_edge < line => 0x0010_1010,
                    true if from_edge < 2 * line => 0x00FF_FFFF,
                    _ => colour & 0x00FF_FFFF,
                };
                let dx = ((x as f32 + 0.5 - half).abs() - half + round).max(0.0);
                let dy = ((y as f32 + 0.5 - half).abs() - half + round).max(0.0);
                let cover = (round - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
                let p = &mut to[(ty * w + tx) as usize];
                *p = blend(*p, colour, cover);
            }
        }
        let Some((_, _, rgb)) = self.cut(self.lit) else {
            return;
        };
        let hex = format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
        let line = RECT {
            top: at.top + pad + side,
            ..at
        };
        let font = font(13.0 * k);
        if self.copied {
            self.back.words(&format!("Copied {hex}"), line, font);
        } else {
            let dot = (14.0 * k) as i32;
            let words = self.back.width_of(&hex, font);
            let gap = (8.0 * k) as i32;
            let left = (line.left + line.right - dot - gap - words) / 2;
            let top = (line.top + line.bottom - dot) / 2;
            let own = u32::from(rgb[0]) << 16 | u32::from(rgb[1]) << 8 | u32::from(rgb[2]);
            let swatch = RECT {
                left,
                top,
                right: left + dot,
                bottom: top + dot,
            };
            // A dark colour would vanish on the dark line without a rim.
            let rim = k.round().max(1.0) as i32;
            let outer = RECT {
                left: swatch.left - rim,
                top: swatch.top - rim,
                right: swatch.right + rim,
                bottom: swatch.bottom + rim,
            };
            self.back.pill(outer, 5.0 * k, 0x006A_6A6A);
            self.back.pill(swatch, 4.0 * k, own);
            let beside = RECT {
                left: left + dot + gap,
                right: left + dot + gap + words + 2,
                ..line
            };
            self.back.words(&hex, beside, font);
        }
        // SAFETY: The font was made above and nothing holds it any more.
        unsafe {
            let _ = DeleteObject(font.into());
        }
    }

    /// All that's drawn round the bright part.
    fn reach(&self) -> RECT {
        if self.loupe {
            return around(&self.loupe_at(), &self.hint_at());
        }
        let edge = (4.0 * self.scale()) as i32;
        let lit = RECT {
            left: self.lit.left - edge,
            top: self.lit.top - edge,
            right: self.lit.right + edge,
            bottom: self.lit.bottom + edge,
        };
        around(&lit, &self.label())
    }

    fn draw(&mut self, part: RECT) {
        if self.loupe {
            self.back.copy(&self.bright, &part);
            let font = font(13.0 * self.scale());
            self.hint(font, self.scale());
            // SAFETY: The font was made above and nothing holds it any more.
            unsafe {
                let _ = DeleteObject(font.into());
            }
            self.draw_loupe();
            self.drawn = self.reach();
            return;
        }
        self.back.copy(&self.dim, &part);
        // A window over nearly the whole display stays dim until you drag, or nothing would show
        // that a snip has begun.
        let size = |r: &RECT| i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
        let screen = self.display().map_or(self.all(), |d| d.area);
        if self.dragging() || size(&self.lit) * 10 < size(&screen) * 8 {
            self.back.copy(&self.bright, &meet(&self.lit, &part));
        }
        let k = self.scale();
        let t = (1.5 * k).round().max(1.0) as i32;
        let l = self.lit;
        for side in [
            (l.left - t, l.top - t, l.right + t, l.top),
            (l.left - t, l.bottom, l.right + t, l.bottom + t),
            (l.left - t, l.top, l.left, l.bottom),
            (l.right, l.top, l.right + t, l.bottom),
        ] {
            let (left, top, right, bottom) = side;
            self.back.fill(
                RECT {
                    left,
                    top,
                    right,
                    bottom,
                },
                INK,
            );
        }
        let font = font(13.0 * k);
        if self.dragging() {
            let at = self.label();
            self.back.pill(at, 6.0 * k, PILL);
            let size = format!("{} × {}", l.right - l.left, l.bottom - l.top);
            self.back.words(&size, at, font);
            self.drawn = self.reach();
        } else {
            self.hint(font, k);
            self.drawn = self.all();
        }
        // SAFETY: The font was made above and nothing holds it any more.
        unsafe {
            let _ = DeleteObject(font.into());
        }
    }

    fn hint_at(&self) -> RECT {
        let k = self.scale();
        let area = self.display().map_or(self.all(), |d| d.area);
        let font = font(13.0 * k);
        let w = self.back.width_of(self.says, font) + (32.0 * k) as i32;
        // SAFETY: The font was made above and nothing holds it any more.
        unsafe {
            let _ = DeleteObject(font.into());
        }
        let left = (area.left + area.right - w) / 2;
        let top = area.top + (28.0 * k) as i32;
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + (34.0 * k) as i32,
        }
    }

    /// What you can do, at the top of the display the mouse is on, until you start.
    fn hint(&mut self, font: HFONT, k: f32) {
        let at = self.hint_at();
        self.back.pill(at, 9.0 * k, PILL);
        self.back.words(self.says, at, font);
    }

    /// The picked part as it was on the screen: three bytes a pixel, red first.
    fn cut(&mut self, part: RECT) -> Option<(u32, u32, Vec<u8>)> {
        let part = meet(&part, &self.all());
        let (w, h) = (part.right - part.left, part.bottom - part.top);
        if w <= 0 || h <= 0 {
            return None;
        }
        let wide = self.bright.w as usize;
        let pixels = self.bright.pixels();
        let mut out = Vec::with_capacity((w * h * 3) as usize);
        for y in part.top..part.bottom {
            let row = y as usize * wide;
            for p in &pixels[row + part.left as usize..row + part.right as usize] {
                out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
            }
        }
        Some((w as u32, h as u32, out))
    }
}

fn font(px: f32) -> HFONT {
    // SAFETY: Makes a font from plain values; the caller deletes it.
    unsafe {
        CreateFontW(
            -(px.round() as i32),
            0,
            0,
            0,
            FW_MEDIUM.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            DEFAULT_PITCH.0 as u32,
            w!("Segoe UI"),
        )
    }
}

type Seen = (RECT, Sheet, Vec<Display>, Vec<RECT>);

/// Every display in one picture, and the windows on them.
fn the_screen() -> Option<Seen> {
    // SAFETY: Reads the desktop's size and pixels into a surface of our own. The callbacks get
    // pointers to locals that live until the calls return.
    unsafe {
        let (x, y) = (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
        );
        let (w, h) = (
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        );
        let sheet = Sheet::new(w, h)?;
        let screen = GetDC(None);
        let read = BitBlt(sheet.dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY);
        ReleaseDC(None, screen);
        read.ok()?;
        let mut displays: Vec<Display> = Vec::new();
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(add_display),
            LPARAM(&mut displays as *mut _ as isize),
        );
        let mut windows: Vec<RECT> = Vec::new();
        let _ = EnumWindows(
            Some(add_window),
            LPARAM(&mut windows as *mut Vec<RECT> as isize),
        );
        for d in &mut displays {
            d.area = moved(d.area, -x, -y);
        }
        for r in &mut windows {
            *r = moved(*r, -x, -y);
        }
        let area = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        Some((area, sheet, displays, windows))
    }
}

/// A picture in place of the screen, with one window in its middle.
fn test_screen(file: PathBuf) -> Option<Seen> {
    let picture = image::open(file).ok()?.to_rgb8();
    let (w, h) = (picture.width() as i32, picture.height() as i32);
    let mut sheet = Sheet::new(w, h)?;
    for (to, p) in sheet.pixels().iter_mut().zip(picture.pixels()) {
        *to = u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2]);
    }
    let area = between(POINT::default(), POINT { x: w, y: h });
    let window = RECT {
        left: w / 4,
        top: h / 4,
        right: w * 3 / 4,
        bottom: h * 3 / 4,
    };
    Some((
        area,
        sheet,
        vec![Display { area, scale: 1.0 }],
        vec![window],
    ))
}

// Unsafe because Windows calls it with the pointer given to EnumDisplayMonitors, which is the
// list there.
unsafe extern "system" fn add_display(
    monitor: HMONITOR,
    _: HDC,
    area: *mut RECT,
    list: LPARAM,
) -> BOOL {
    // SAFETY: Both pointers are good for the length of this call.
    unsafe {
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        (*(list.0 as *mut Vec<Display>)).push(Display {
            area: *area,
            scale: x as f32 / 96.0,
        });
    }
    true.into()
}

// Unsafe because Windows calls it with the pointer given to EnumWindows, which is the list
// there.
unsafe extern "system" fn add_window(hwnd: HWND, list: LPARAM) -> BOOL {
    // SAFETY: Reads a window Windows names into locals; the list lives until the call returns.
    unsafe {
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        let clicked_through =
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TRANSPARENT.0 as isize != 0;
        if !IsWindowVisible(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
            || cloaked != 0
            || clicked_through
            || is_desktop(hwnd)
        {
            return true.into();
        }
        let mut r = RECT::default();
        let seen = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut _ as *mut _,
            std::mem::size_of::<RECT>() as u32,
        );
        if (seen.is_ok() || GetWindowRect(hwnd, &mut r).is_ok())
            && r.right - r.left > 8
            && r.bottom - r.top > 8
        {
            (*(list.0 as *mut Vec<RECT>)).push(r);
        }
    }
    true.into()
}

/// The wallpaper and its icons, which stand for the whole display.
fn is_desktop(hwnd: HWND) -> bool {
    let mut name = [0u16; 32];
    // SAFETY: Reads a window's class into a local.
    let n = unsafe { GetClassNameW(hwnd, &mut name) };
    let name = String::from_utf16_lossy(&name[..n.max(0) as usize]);
    name == "Progman" || name == "WorkerW"
}

thread_local! {
    static STAGE: RefCell<Option<Stage>> = const { RefCell::new(None) };
}

type Cut = (u32, u32, Vec<u8>);

/// Shows it and waits until a part is picked: `None` when there's no window to be had,
/// `Some(None)` when you left.
fn pick(stage: Stage) -> Option<Option<Cut>> {
    let area = stage.area;
    STAGE.with(|s| *s.borrow_mut() = Some(stage));
    let class = w!("InlineSnip");
    // SAFETY: Makes, shows and runs a window of our own on this thread, and takes it down
    // before returning. The class lives in this program and is registered once.
    let shown = unsafe {
        let before = GetForegroundWindow();
        let instance = GetModuleHandleW(None).ok()?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance.into(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let made = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class,
            w!("Inline snip"),
            WS_POPUP,
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            None,
            None,
            Some(instance.into()),
            None,
        );
        match made {
            Ok(hwnd) => {
                let at_once = BOOL(1);
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_TRANSITIONS_FORCEDISABLED,
                    &at_once as *const _ as *const _,
                    std::mem::size_of::<BOOL>() as u32,
                );
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = UpdateWindow(hwnd);
                let _ = SetForegroundWindow(hwnd);
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                // Back to what you were in, unless you went somewhere else yourself.
                let front = GetForegroundWindow();
                if !before.is_invalid() && (front.is_invalid() || front == hwnd) {
                    let _ = SetForegroundWindow(before);
                }
                let _ = DestroyWindow(hwnd);
                true
            }
            Err(_) => false,
        }
    };
    let mut stage = STAGE.with(|s| s.borrow_mut().take())?;
    if !shown {
        return None;
    }
    Some(stage.end.and_then(|part| stage.cut(part)))
}

/// Ends it, with this part or with nothing.
fn finish(hwnd: HWND, part: Option<RECT>) {
    let first = STAGE.with(|s| {
        s.borrow_mut().as_mut().is_some_and(|s| {
            let first = !std::mem::replace(&mut s.over, true);
            if first {
                s.end = part;
            }
            first
        })
    });
    // Hiding it takes the keyboard from it, which ends it as well.
    if !first {
        return;
    }
    // SAFETY: Hides our own window and ends this thread's message loop.
    unsafe {
        let _ = ReleaseCapture();
        PostQuitMessage(0);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// The way an arrow key points.
fn arrow(key: usize) -> Option<(i32, i32)> {
    match VIRTUAL_KEY(key as u16) {
        VK_LEFT => Some((-1, 0)),
        VK_RIGHT => Some((1, 0)),
        VK_UP => Some((0, -1)),
        VK_DOWN => Some((0, 1)),
        _ => None,
    }
}

/// Ends it with this part. The loupe says first that the colour is copied.
fn take(hwnd: HWND, part: Option<RECT>) {
    let says = STAGE.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut().filter(|s| s.loupe && !s.copied)?;
        s.copied = true;
        let at = s.reach();
        s.draw(at);
        Some(at)
    });
    let Some(at) = says else {
        return finish(hwnd, part);
    };
    // SAFETY: Draws our own window again and has it told when the time is over.
    unsafe {
        let _ = InvalidateRect(Some(hwnd), Some(&at), false);
        let _ = SetTimer(Some(hwnd), 1, SAYS_MS, None);
    }
}

// Unsafe because Windows calls it as the window's procedure with raw arguments; it only reads
// them. Nothing that sends a message back here runs while the stage is borrowed.
unsafe extern "system" fn on_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let at = || {
        (
            (lp.0 & 0xFFFF) as i16 as i32,
            ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
        )
    };
    let with = |f: &mut dyn FnMut(&mut Stage)| {
        STAGE.with(|s| {
            if let Ok(mut s) = s.try_borrow_mut()
                && let Some(s) = s.as_mut()
            {
                f(s)
            }
        })
    };
    // SAFETY: Drawing on, and asking for messages to, our own window.
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let r = ps.rcPaint;
                with(&mut |s| {
                    let _ = BitBlt(
                        dc,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        Some(s.back.dc),
                        r.left,
                        r.top,
                        SRCCOPY,
                    );
                });
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            // It covers every display, whatever their scales.
            WM_DPICHANGED => LRESULT(0),
            WM_MOUSEMOVE => {
                let (x, y) = at();
                let mut again = None;
                with(&mut |s| again = s.mouse_to(x, y));
                if let Some(part) = again {
                    let _ = InvalidateRect(Some(hwnd), Some(&part), false);
                    let _ = UpdateWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let (x, y) = at();
                with(&mut |s| {
                    s.mouse_to(x, y);
                    s.from = Some(s.mouse);
                });
                SetCapture(hwnd);
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = at();
                let mut part = None;
                with(&mut |s| {
                    if s.from.is_some() {
                        s.mouse_to(x, y);
                        part = Some(s.lit);
                    }
                });
                if part.is_some() {
                    take(hwnd, part);
                }
                LRESULT(0)
            }
            WM_TIMER => {
                let mut part = None;
                with(&mut |s| part = Some(s.lit));
                finish(hwnd, part);
                LRESULT(0)
            }
            WM_KEYDOWN if arrow(wp.0).is_some() => {
                let mut loupe = false;
                with(&mut |s| loupe = s.loupe);
                let mut p = POINT::default();
                if let Some((x, y)) = arrow(wp.0).filter(|_| loupe)
                    && GetCursorPos(&mut p).is_ok()
                {
                    let _ = SetCursorPos(p.x + x, p.y + y);
                }
                LRESULT(0)
            }
            WM_RBUTTONDOWN | WM_CLOSE | WM_DISPLAYCHANGE | WM_KILLFOCUS => {
                finish(hwnd, None);
                LRESULT(0)
            }
            WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => {
                finish(hwnd, None);
                LRESULT(0)
            }
            WM_KEYDOWN if wp.0 == VK_RETURN.0 as usize => {
                let mut part = None;
                with(&mut |s| {
                    part = match s.loupe {
                        true => Some(s.lit),
                        false => s.display().map(|d| d.area),
                    }
                });
                take(hwnd, part);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loupe_takes_the_pixel_the_mouse_is_on() {
        let (_dir, mut s) = stage();
        s.loupe = true;
        s.says = "Pick";
        s.mouse_to(120, 33);
        assert_eq!(s.cut(s.lit).unwrap(), (1, 1, vec![120, 33, 7]));
        // The pixel is in the middle of the loupe, ringed.
        let at = s.loupe_at();
        assert!(at.left > 120 && at.right <= 400);
        let mid = |r: &RECT| (r.left + r.right) / 2;
        let (x, y) = (mid(&at), at.top + 6 + 66);
        let w = s.back.w;
        assert_eq!(
            s.back.pixels()[(y * w + x) as usize] & 0xFF_FFFF,
            0x0078_2107
        );
        // The last corner has a pixel too, and the loupe goes to the other side.
        s.mouse_to(4000, 4000);
        assert_eq!(s.cut(s.lit).unwrap().2, [143, 199, 7]);
        assert!(s.loupe_at().right < 400);
        assert_eq!(arrow(VK_LEFT.0.into()), Some((-1, 0)));
    }

    fn stage() -> (tempfile::TempDir, Stage) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("screen.png");
        image::RgbImage::from_fn(400, 200, |x, y| image::Rgb([x as u8, y as u8, 7]))
            .save(&file)
            .unwrap();
        let (area, bright, displays, windows) = test_screen(file).unwrap();
        let stage = Stage {
            area,
            says: HINT,
            loupe: false,
            copied: false,
            dim: Sheet::new(400, 200).unwrap(),
            back: Sheet::new(400, 200).unwrap(),
            bright,
            displays,
            windows,
            from: None,
            mouse: POINT { x: 0, y: 0 },
            lit: RECT::default(),
            drawn: RECT::default(),
            end: None,
            over: false,
        };
        (dir, stage)
    }

    #[test]
    fn a_drag_takes_that_part_as_it_was() {
        let (_dir, mut s) = stage();
        s.from = Some(POINT { x: 90, y: 60 });
        // Up and to the left, and past the edge.
        s.mouse_to(50, -20);
        assert_eq!((s.lit.left, s.lit.top), (50, 0));
        let (w, h, rgb) = s.cut(s.lit).unwrap();
        assert_eq!((w, h, rgb.len()), (40, 60, 40 * 60 * 3));
        assert_eq!(rgb[..3], [50, 0, 7]);
        assert_eq!(rgb[rgb.len() - 3..], [89, 59, 7]);
    }

    #[test]
    fn a_click_takes_the_window_or_the_whole_display() {
        let (_dir, mut s) = stage();
        s.mouse_to(200, 100);
        assert_eq!((s.lit.left, s.lit.right), (100, 300));
        s.from = Some(s.mouse);
        s.mouse_to(201, 101);
        assert_eq!((s.lit.left, s.lit.right), (100, 300), "a shaky click");
        s.from = None;
        s.mouse_to(5, 5);
        assert_eq!((s.lit.right, s.lit.bottom), (400, 200));
    }

    #[test]
    fn an_empty_part_is_nothing() {
        let (_dir, mut s) = stage();
        assert!(s.cut(RECT::default()).is_none());
    }
}
