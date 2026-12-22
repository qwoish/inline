//! What windows are on the screen, from the top down, and whose they are.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GWL_EXSTYLE, GetClassNameW, GetWindowDisplayAffinity,
    GetWindowLongW, GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PCWSTR, PWSTR, w};

/// A rectangle in whole pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }
    pub fn sized(width: i32, height: i32) -> Self {
        Self::new(0, 0, width, height)
    }
    pub fn from(r: RECT) -> Self {
        Self::new(r.left, r.top, r.right, r.bottom)
    }
    pub fn rect(self) -> RECT {
        RECT {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
        }
    }
    pub fn width(self) -> i32 {
        self.right - self.left
    }
    pub fn height(self) -> i32 {
        self.bottom - self.top
    }
    pub fn moved(self, x: i32, y: i32) -> Self {
        Self::new(self.left + x, self.top + y, self.right + x, self.bottom + y)
    }
    pub fn grown(self, by: i32) -> Self {
        Self::new(
            self.left - by,
            self.top - by,
            self.right + by,
            self.bottom + by,
        )
    }
    /// What both cover, if anything.
    pub fn meet(self, o: Self) -> Option<Self> {
        let r = Self::new(
            self.left.max(o.left),
            self.top.max(o.top),
            self.right.min(o.right),
            self.bottom.min(o.bottom),
        );
        (r.width() > 0 && r.height() > 0).then_some(r)
    }
    /// The smallest one around both.
    pub fn around(self, o: Self) -> Self {
        Self::new(
            self.left.min(o.left),
            self.top.min(o.top),
            self.right.max(o.right),
            self.bottom.max(o.bottom),
        )
    }
    /// This, inside `from`, as the same place inside `to` at another size.
    pub fn scaled(self, from: Self, to: Self) -> Self {
        let x = |v: i32| {
            to.left
                + ((v - from.left) as f64 * to.width() as f64 / from.width().max(1) as f64).round()
                    as i32
        };
        let y = |v: i32| {
            to.top
                + ((v - from.top) as f64 * to.height() as f64 / from.height().max(1) as f64).round()
                    as i32
        };
        Self::new(x(self.left), y(self.top), x(self.right), y(self.bottom))
    }
}

/// One window on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnScreen {
    pub hwnd: isize,
    /// Its program's file name in lower case: `discord.exe`.
    pub exe: String,
    pub class: String,
    pub area: Area,
    /// The desktop itself, with the wallpaper.
    pub desktop: bool,
}

/// A program that has a window, or plays sound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// Its file name in lower case, which is what's remembered.
    pub exe: String,
    /// What it calls itself: `Discord`.
    pub name: String,
    pub path: PathBuf,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// The program a process runs.
pub fn path_of(pid: u32) -> Option<PathBuf> {
    // SAFETY: a handle for asking only, closed after; the buffer's length goes in with it.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let got =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        got.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(
            &buf[..len as usize],
        )))
    }
}

pub fn exe_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// What a program calls itself, from its file: `Google Chrome` for chrome.exe.
pub fn name_of(path: &Path) -> String {
    let stem = || {
        let s = path
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut c = s.chars();
        c.next()
            .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
            .unwrap_or_default()
    };
    let file = wide(&path.to_string_lossy());
    // SAFETY: the block is as big as Windows asked for, and what's read from it is copied
    // while it lives.
    let said = unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(file.as_ptr()), None);
        if size == 0 {
            return stem();
        }
        let mut block = vec![0u8; size as usize];
        if GetFileVersionInfoW(PCWSTR(file.as_ptr()), None, size, block.as_mut_ptr().cast())
            .is_err()
        {
            return stem();
        }
        let ask = |key: &str| {
            let key = wide(key);
            let (mut at, mut len) = (std::ptr::null_mut::<c_void>(), 0u32);
            VerQueryValueW(
                block.as_ptr().cast(),
                PCWSTR(key.as_ptr()),
                &mut at,
                &mut len,
            )
            .as_bool()
            .then_some((at, len))
            .filter(|(at, len)| !at.is_null() && *len > 0)
        };
        ask("\\VarFileInfo\\Translation").and_then(|(at, _)| {
            let lang = *(at as *const [u16; 2]);
            let key = format!(
                "\\StringFileInfo\\{:04x}{:04x}\\FileDescription",
                lang[0], lang[1]
            );
            let (at, len) = ask(&key)?;
            let text = std::slice::from_raw_parts(at as *const u16, len as usize);
            Some(
                String::from_utf16_lossy(text)
                    .trim_end_matches('\0')
                    .trim()
                    .to_string(),
            )
        })
    };
    said.filter(|s| !s.is_empty() && s.chars().count() <= 40)
        .unwrap_or_else(stem)
}

/// Reads the screen's windows again and again, remembering whose process is whose.
#[derive(Default)]
pub struct Eyes {
    programs: HashMap<u32, String>,
}

struct Found<'a> {
    eyes: &'a mut Eyes,
    out: Vec<OnScreen>,
}

fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: writes at most the buffer.
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Where a window's visible frame is, without the invisible border you can grab.
fn frame_of(hwnd: HWND) -> Option<Area> {
    let mut r = RECT::default();
    // SAFETY: writes one RECT.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut r as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
        .ok()?;
    }
    let a = Area::from(r);
    (a.width() > 0 && a.height() > 0).then_some(a)
}

fn cloaked(hwnd: HWND) -> bool {
    let mut v = 0u32;
    // SAFETY: writes one number.
    unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut v as *mut u32).cast(), 4).is_ok() && v != 0
    }
}

/// Whose window it is. A Store app's frame belongs to Windows, and the app's own window is
/// inside it.
fn pid_of(hwnd: HWND, class: &str) -> u32 {
    let mut pid = 0;
    // SAFETY: only asks about windows.
    unsafe {
        let mut of = hwnd;
        if class == "ApplicationFrameWindow"
            && let Ok(inner) =
                FindWindowExW(Some(hwnd), None, w!("Windows.UI.Core.CoreWindow"), None)
        {
            of = inner;
        }
        GetWindowThreadProcessId(of, Some(&mut pid));
    }
    pid
}

unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
    // SAFETY: `found` is the list `look` holds for the whole walk; the rest only asks.
    unsafe {
        let found = &mut *(found.0 as *mut Found);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || cloaked(hwnd) {
            return true.into();
        }
        // Already left out of every capture, such as Inline's own timer.
        let mut affinity = 0;
        if GetWindowDisplayAffinity(hwnd, &mut affinity).is_ok() && affinity != 0 {
            return true.into();
        }
        let Some(area) = frame_of(hwnd) else {
            return true.into();
        };
        let class = class_of(hwnd);
        let pid = pid_of(hwnd, &class);
        let exe = found
            .eyes
            .programs
            .entry(pid)
            .or_insert_with(|| path_of(pid).map(|p| exe_of(&p)).unwrap_or_default())
            .clone();
        found.out.push(OnScreen {
            hwnd: hwnd.0 as isize,
            exe,
            desktop: class == "Progman" || class == "WorkerW",
            class,
            area,
        });
    }
    true.into()
}

impl Eyes {
    /// Every window that shows now, the front one first.
    pub fn look(&mut self) -> Vec<OnScreen> {
        // A process's number can be used again by another one.
        if self.programs.len() > 400 {
            self.programs.clear();
        }
        let mut found = Found {
            eyes: self,
            out: Vec::new(),
        };
        // SAFETY: `found` outlives the walk.
        unsafe {
            let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut Found as isize));
        }
        found.out
    }
}

/// The programs with a window you could want to hide, by name.
pub fn apps_on_screen() -> Vec<App> {
    unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
        // SAFETY: `out` is the list below, which outlives the walk; the rest only asks.
        unsafe {
            let out = &mut *(out.0 as *mut Vec<u32>);
            let tool = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
            if IsWindowVisible(hwnd).as_bool()
                && !tool
                && !cloaked(hwnd)
                && GetWindowTextLengthW(hwnd) > 0
            {
                let class = class_of(hwnd);
                if class != "Progman" {
                    out.push(pid_of(hwnd, &class));
                }
            }
        }
        true.into()
    }
    let mut pids: Vec<u32> = Vec::new();
    // SAFETY: the list outlives the walk.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut pids as *mut Vec<u32> as isize));
    }
    named(pids)
}

/// Each program once, by name.
pub fn named(mut pids: Vec<u32>) -> Vec<App> {
    pids.sort_unstable();
    pids.dedup();
    let mut out: Vec<App> = Vec::new();
    for path in pids.into_iter().filter_map(path_of) {
        let exe = exe_of(&path);
        if !out.iter().any(|a| a.exe == exe) {
            out.push(App {
                exe,
                name: name_of(&path),
                path,
            });
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// Keeps one of this program's own windows out of every recording and screenshot, or lets it
/// back in. You still see it.
pub fn leave_out_of_recordings(hwnd: isize, out: bool) -> bool {
    let how = if out {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    // SAFETY: Windows checks the handle, and says no for another program's window.
    unsafe { SetWindowDisplayAffinity(HWND(hwnd as *mut c_void), how).is_ok() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_meet_grow_and_scale() {
        let a = Area::new(0, 0, 100, 50);
        assert_eq!(
            a.meet(Area::new(80, 40, 200, 200)),
            Some(Area::new(80, 40, 100, 50))
        );
        assert_eq!(a.meet(Area::new(100, 0, 200, 50)), None);
        assert_eq!(a.grown(5), Area::new(-5, -5, 105, 55));
        assert_eq!(
            a.around(Area::new(90, 60, 95, 70)),
            Area::new(0, 0, 100, 70)
        );
        // From the second screen to a video half its size.
        let screen = Area::new(1920, 0, 3840, 1080);
        let video = Area::sized(960, 540);
        assert_eq!(
            Area::new(1920, 540, 2880, 1080).scaled(screen, video),
            Area::new(0, 270, 480, 540)
        );
    }

    #[test]
    fn a_program_says_its_name() {
        let shell = Path::new(r"C:\Windows\explorer.exe");
        assert_eq!(exe_of(shell), "explorer.exe");
        assert_eq!(name_of(shell), "Windows Explorer");
        assert_eq!(name_of(Path::new(r"C:\nowhere\thing.exe")), "Thing");
    }
}
