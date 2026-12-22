//! The picture of a screen, with some apps left out of it.
//!
//! Windows captures a whole display as it is. Where a hidden app shows, this draws the
//! windows behind (and over) it from captures of their own, so the app is simply missing.
//! Two things keep it from slipping through:
//!
//! - The picture is drawn `LATE`: a frame is used only when the list of windows is known up
//!   to a moment after it, and a hidden window counts wherever it was in that time.
//! - While a hidden window shrinks to the taskbar or grows out of it, which Windows animates
//!   outside the window's own place, the picture stands still.

use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongW, IsIconic, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

use crate::gpu::{Gpu, Texture};
use crate::screens::{Capture, Display};
use crate::windows_on_screen::{Area, Eyes, OnScreen};
use crate::{MS, Result};

/// How late the picture is drawn.
pub const LATE: i64 = 80 * MS;
/// How much the list of windows and the picture may be apart.
const APART: i64 = 40 * MS;
/// How long a list of windows is kept: longer than any picture that can still change.
const KEPT: i64 = 400 * MS;
/// How long Windows takes to fade a closing window or move one to the taskbar.
const FADE: i64 = 400 * MS;
/// How long a window behind may take to give its first picture.
const FIRST: i64 = 400 * MS;
/// A window's shadow reaches this far out of it.
const SHADOW: i32 = 40;
/// A window's round corners show what's behind it.
const CORNER: i32 = 9;

struct Behind {
    capture: Option<Capture>,
    picture: Option<Texture>,
    since: i64,
}

struct Look {
    at: i64,
    windows: Vec<OnScreen>,
    /// The parts of the screen where a hidden window shows.
    out: Vec<Area>,
}

pub struct Scene {
    gpu: Rc<Gpu>,
    pub display: Display,
    main: Capture,
    frames: VecDeque<(i64, Texture)>,
    spare: Vec<Texture>,
    eyes: Eyes,
    looks: VecDeque<Look>,
    behind: HashMap<isize, Behind>,
    hidden: Vec<String>,
    /// Where a hidden window just closed, and until when it can still be seen fading.
    fading: Vec<(Area, i64)>,
    /// Hidden windows in the taskbar.
    down: Vec<isize>,
    /// The picture stands still for frames between these.
    still: (i64, i64),
    pub canvas: Texture,
    before: Texture,
    drawn: bool,
}

/// Windows' own previews and messages, which can show a hidden app's window or words.
fn shows_others(w: &OnScreen) -> bool {
    matches!(
        w.class.as_str(),
        "TaskListThumbnailWnd" | "MultitaskingViewFrame" | "XamlExplorerHostIslandWindow"
    ) || (w.exe == "shellexperiencehost.exe" && w.class == "Windows.UI.Core.CoreWindow")
}

fn is_taskbar(w: &OnScreen) -> bool {
    matches!(w.class.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

fn left_out(w: &OnScreen, hidden: &[String]) -> bool {
    !hidden.is_empty()
        && !w.desktop
        && !is_taskbar(w)
        && (shows_others(w) || hidden.contains(&w.exe))
}

/// Whether nothing can be seen through a window, as far as Windows says.
fn solid(w: &OnScreen) -> bool {
    if is_taskbar(w) {
        return true;
    }
    // SAFETY: only asks about a window.
    let ex = unsafe { GetWindowLongW(HWND(w.hwnd as *mut _), GWL_EXSTYLE) } as u32;
    let has = |f: u32| ex & f != 0;
    !(has(WS_EX_LAYERED.0)
        || has(WS_EX_TRANSPARENT.0)
        || (has(WS_EX_NOREDIRECTIONBITMAP.0)
            && (has(WS_EX_TOOLWINDOW.0) || has(WS_EX_NOACTIVATE.0))))
}

/// What's left of `from` once `cut` is taken out of it.
fn without(from: Area, cut: Area) -> Vec<Area> {
    let Some(c) = from.meet(cut) else {
        return vec![from];
    };
    [
        Area::new(from.left, from.top, from.right, c.top),
        Area::new(from.left, c.bottom, from.right, from.bottom),
        Area::new(from.left, c.top, c.left, c.bottom),
        Area::new(c.right, c.top, from.right, c.bottom),
    ]
    .into_iter()
    .filter(|a| a.width() > 0 && a.height() > 0)
    .collect()
}

/// Where hidden windows can be seen on `screen`. `windows` is from the top down.
fn seen(
    windows: &[OnScreen],
    screen: Area,
    out: impl Fn(&OnScreen) -> bool,
    solid: impl Fn(&OnScreen) -> bool,
) -> Vec<Area> {
    let mut parts: Vec<Area> = Vec::new();
    let mut over: Vec<Area> = Vec::new();
    for w in windows {
        if out(w) {
            let mut left: Vec<Area> = w.area.grown(SHADOW).meet(screen).into_iter().collect();
            for a in &over {
                // All of it but its round corners.
                for cut in [
                    Area::new(a.left + CORNER, a.top, a.right - CORNER, a.bottom),
                    Area::new(a.left, a.top + CORNER, a.right, a.bottom - CORNER),
                ] {
                    left = left.into_iter().flat_map(|p| without(p, cut)).collect();
                }
            }
            parts.extend(left);
        } else if !w.desktop && w.area.meet(screen).is_some() && solid(w) {
            over.push(w.area);
        }
    }
    parts
}

impl Scene {
    pub fn new(gpu: Rc<Gpu>, display: &str, width: u32, height: u32) -> Result<Self> {
        let (main, display) = Capture::display(&gpu, display)?;
        let (canvas, before) = (gpu.texture(width, height)?, gpu.texture(width, height)?);
        gpu.clear(&canvas, [0.0; 3]);
        Ok(Self {
            gpu,
            display,
            main,
            frames: VecDeque::new(),
            spare: Vec::new(),
            eyes: Eyes::default(),
            looks: VecDeque::new(),
            behind: HashMap::new(),
            hidden: Vec::new(),
            fading: Vec::new(),
            down: Vec::new(),
            still: (0, 0),
            canvas,
            before,
            drawn: false,
        })
    }

    /// Records another display into a picture of the same size.
    pub fn switch(&mut self, display: &str) -> Result<()> {
        let (main, display) = Capture::display(&self.gpu, display)?;
        self.main = main;
        self.display = display;
        self.frames.clear();
        self.spare.clear();
        self.looks.clear();
        self.behind.clear();
        self.fading.clear();
        Ok(())
    }

    pub fn hide(&mut self, exes: &[String]) {
        self.hidden = exes.iter().map(|e| e.to_lowercase()).collect();
        self.looks.clear();
        self.fading.clear();
        self.down.clear();
        if self.hidden.is_empty() {
            self.behind.clear();
        }
    }

    /// Where the display's picture goes on the canvas: all of it, or with bars when its shape
    /// is another one.
    fn place(&self) -> Area {
        fit(
            self.display.width,
            self.display.height,
            self.canvas.width as i32,
            self.canvas.height as i32,
        )
    }

    /// Takes in what's new and draws the picture as it was `LATE` before `now`. False until
    /// there is one.
    pub fn draw(&mut self, now: i64) -> bool {
        let mut fresh = self.spare.pop();
        if let Some(when) = self.main.newest(&self.gpu, &mut fresh)
            && let Some(t) = fresh.take()
        {
            self.frames.push_back((when, t));
        }
        self.spare.extend(fresh);
        self.look(now);

        let at = now - LATE;
        while self.frames.len() > 1 && self.frames[1].0 <= at {
            if let Some((_, t)) = self.frames.pop_front()
                && self.spare.len() < 4
            {
                self.spare.push(t);
            }
        }
        let Some((taken, frame)) = self.frames.front().filter(|(when, _)| *when <= at) else {
            return self.drawn;
        };
        if self.drawn && at >= self.still.0 && at < self.still.1 {
            return true;
        }
        let (taken, frame) = (*taken, frame.clone());
        // Every list since the picture was taken, not since the time it's drawn for: it can
        // be a frame older than that, with the hidden window still where it was.
        let mut out: Vec<Area> = self
            .looks
            .iter()
            .filter(|l| l.at >= taken - APART)
            .flat_map(|l| l.out.iter().copied())
            .collect();
        self.fading.retain(|(_, until)| *until > at);
        out.extend(self.fading.iter().map(|(a, _)| *a));

        self.gpu.copy(&self.canvas, &self.before.raw);
        let all = Area::sized(self.canvas.width as i32, self.canvas.height as i32);
        let place = self.place();
        if place != all {
            self.gpu.clear(&self.canvas, [0.0; 3]);
        }
        let whole = |t: &Texture| Area::sized(t.width as i32, t.height as i32);
        self.gpu
            .draw(&frame, whole(&frame), &self.canvas, place, place);
        if !out.is_empty() {
            self.patch(now, &out, &frame, place);
        }
        self.drawn = true;
        true
    }

    /// Reads the windows, and gets captures going for those behind a hidden one.
    fn look(&mut self, now: i64) {
        if self.hidden.is_empty() {
            return;
        }
        let screen = self.display.area();
        let windows = self.eyes.look();
        let is_out = |w: &OnScreen| left_out(w, &self.hidden);
        let out = seen(&windows, screen, is_out, solid);

        if let Some(last) = self.looks.back() {
            for w in last.windows.iter().filter(|w| is_out(w)) {
                match windows.iter().find(|n| n.hwnd == w.hwnd) {
                    None => {
                        // SAFETY: only asks about a window, which may be gone.
                        if unsafe { IsIconic(HWND(w.hwnd as *mut _)) }.as_bool() {
                            self.still = (now - 40 * MS, now + FADE);
                            self.down.push(w.hwnd);
                        }
                        self.fading.push((w.area.grown(SHADOW), now + FADE));
                    }
                    // Snapped or made big: Windows slides it from one place to the other.
                    Some(n)
                        if (n.area.width(), n.area.height())
                            != (w.area.width(), w.area.height()) =>
                    {
                        self.fading
                            .push((w.area.around(n.area).grown(SHADOW), now + FADE));
                    }
                    Some(_) => {}
                }
            }
            for w in windows.iter().filter(|w| is_out(w)) {
                if let Some(i) = self.down.iter().position(|h| *h == w.hwnd) {
                    self.down.swap_remove(i);
                    self.still = (now - 40 * MS, now + FADE);
                }
            }
        }

        // Everything that shares its place with a hidden window, whether or not that shows.
        let near: Vec<Area> = windows
            .iter()
            .filter(|w| is_out(w))
            .filter_map(|w| w.area.grown(SHADOW).meet(screen))
            .chain(self.fading.iter().map(|(a, _)| *a))
            .collect();
        let wanted: Vec<isize> = windows
            .iter()
            .filter(|w| !is_out(w) && near.iter().any(|a| a.meet(w.area).is_some()))
            .map(|w| w.hwnd)
            .collect();
        self.behind.retain(|h, _| wanted.contains(h));
        for hwnd in wanted {
            let b = self.behind.entry(hwnd).or_insert_with(|| Behind {
                capture: Capture::window(&self.gpu, hwnd).ok(),
                picture: None,
                since: now,
            });
            if let Some(c) = &mut b.capture {
                c.newest(&self.gpu, &mut b.picture);
            }
        }
        self.looks.push_back(Look {
            at: now,
            windows,
            out,
        });
        while self.looks.len() > 2 && self.looks[1].at < now - KEPT {
            self.looks.pop_front();
        }
    }

    /// Draws `out` again without the hidden apps.
    fn patch(&mut self, now: i64, out: &[Area], frame: &Texture, place: Area) {
        let screen = self.display.area();
        let Some(look) = self.looks.back() else {
            return;
        };
        let over: Vec<&OnScreen> = look
            .windows
            .iter()
            .rev()
            .filter(|w| !left_out(w, &self.hidden) && w.area.meet(screen).is_some())
            .collect();
        let whole = |t: &Texture| Area::sized(t.width as i32, t.height as i32);
        for part in out {
            let Some(part) = part.meet(screen) else {
                continue;
            };
            let only = part.scaled(screen, place);
            let here: Vec<&&OnScreen> = over
                .iter()
                .filter(|w| w.area.meet(part).is_some())
                .collect();
            // One of them has no picture yet: what was there a moment ago is still right.
            let waiting = here.iter().any(|w| {
                self.behind.get(&w.hwnd).is_none_or(|b| {
                    b.picture.is_none() && b.capture.is_some() && now - b.since < FIRST
                })
            });
            let at = Area::sized(self.canvas.width as i32, self.canvas.height as i32);
            if waiting && self.drawn {
                self.gpu
                    .draw(&self.before, whole(&self.before), &self.canvas, at, only);
                continue;
            }
            self.gpu.fill(&self.canvas, only, [0.04; 3]);
            for w in here {
                match self.behind.get(&w.hwnd).and_then(|b| b.picture.as_ref()) {
                    Some(p) => self.gpu.draw(
                        p,
                        whole(p),
                        &self.canvas,
                        w.area.scaled(screen, place),
                        only,
                    ),
                    // Windows won't capture it alone, but it's in front of the hidden one, so
                    // the display's own picture of it is right.
                    None if is_taskbar(w) => {
                        if let Some(o) = w.area.scaled(screen, place).meet(only) {
                            self.gpu.draw(frame, whole(frame), &self.canvas, place, o);
                        }
                    }
                    None => {}
                }
            }
        }
    }
}

/// A `w` × `h` picture as big as it can be, centred in `tw` × `th`.
pub fn fit(w: i32, h: i32, tw: i32, th: i32) -> Area {
    let (w, h) = (w.max(1) as i64, h.max(1) as i64);
    let (nw, nh) = if w * th as i64 > h * tw as i64 {
        (tw as i64, (h * tw as i64 / w).max(1))
    } else {
        ((w * th as i64 / h).max(1), th as i64)
    };
    Area::sized(nw as i32, nh as i32).moved((tw - nw as i32) / 2, (th - nh as i32) / 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(exe: &str, area: Area) -> OnScreen {
        OnScreen {
            hwnd: 1,
            exe: exe.into(),
            class: "Window".into(),
            area,
            desktop: false,
        }
    }

    fn covered(parts: &[Area], x: i32, y: i32) -> bool {
        parts
            .iter()
            .any(|a| a.left <= x && x < a.right && a.top <= y && y < a.bottom)
    }

    const SCREEN: Area = Area {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    #[test]
    fn a_hidden_window_in_front_is_taken_out_with_its_shadow() {
        let all = [
            window("discord.exe", Area::new(500, 200, 900, 600)),
            window("chrome.exe", Area::new(100, 100, 1500, 900)),
        ];
        let out = seen(&all, SCREEN, |w| w.exe == "discord.exe", |_| true);
        assert!(covered(&out, 500, 200) && covered(&out, 899, 599) && covered(&out, 470, 180));
        assert!(!covered(&out, 440, 180));
    }

    #[test]
    fn one_that_s_covered_changes_nothing_so_the_mouse_still_shows() {
        let all = [
            window("chrome.exe", Area::new(0, 0, 1920, 1040)),
            window("taskbar", Area::new(0, 1040, 1920, 1080)),
            window("discord.exe", Area::new(500, 200, 900, 600)),
        ];
        assert_eq!(seen(&all, SCREEN, |w| w.exe == "discord.exe", |_| true), []);
        // Unless what covers it can be seen through.
        assert!(!seen(&all, SCREEN, |w| w.exe == "discord.exe", |_| false).is_empty());
    }

    #[test]
    fn the_round_corners_of_a_window_over_it_are_still_drawn_again() {
        let all = [
            window("chrome.exe", Area::new(400, 100, 1000, 500)),
            window("discord.exe", Area::new(500, 200, 1200, 900)),
        ];
        let out = seen(&all, SCREEN, |w| w.exe == "discord.exe", |_| true);
        assert!(
            covered(&out, 999, 499),
            "Chrome's corner has Discord behind it"
        );
        assert!(!covered(&out, 800, 400) && covered(&out, 1100, 800));
    }

    #[test]
    fn taking_a_piece_out_leaves_the_rest() {
        let left = without(Area::sized(100, 100), Area::new(20, 30, 60, 70));
        let size: i32 = left.iter().map(|a| a.width() * a.height()).sum();
        assert_eq!(size, 100 * 100 - 40 * 40);
        assert_eq!(
            without(Area::sized(10, 10), Area::new(20, 20, 30, 30)),
            [Area::sized(10, 10)]
        );
        assert_eq!(without(Area::sized(10, 10), Area::sized(10, 10)), []);
    }

    #[test]
    fn another_shape_of_screen_gets_bars() {
        assert_eq!(fit(1920, 1080, 1920, 1080), Area::sized(1920, 1080));
        assert_eq!(fit(1080, 1920, 1920, 1080), Area::new(656, 0, 1263, 1080));
        assert_eq!(fit(2560, 1080, 1920, 1080), Area::new(0, 135, 1920, 945));
    }
}
