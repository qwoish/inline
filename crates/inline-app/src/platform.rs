//! Windows platform integration: system theme detection, Reduce motion, single instance,
//! start-at-login registry key, monitor-under-cursor positioning, external editor launch, the
//! hotkey recorder's key capture and the snip's helpers.

use std::cell::RefCell;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::process::Command;

use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT,
    WPARAM,
};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_CLOAK, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow, RDW_INTERNALPAINT, RedrawWindow,
};
use windows::Win32::System::DataExchange::{
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, RegisterClipboardFormatW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows::Win32::System::Threading::{
    AttachThreadInput, CreateMutexW, GetCurrentThreadId, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU,
    VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SNAPSHOT,
};
use windows::Win32::UI::Shell::{
    DefSubclassProc, RemoveWindowSubclass, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
    SHELLEXECUTEINFOW, SetWindowSubclass, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, EnumWindows, GWL_EXSTYLE, GetClientRect,
    GetCursorPos, GetForegroundWindow, GetPropW, GetWindowLongPtrW, GetWindowPlacement,
    GetWindowRect, GetWindowThreadProcessId, HWND_BOTTOM, HWND_TOPMOST, IsIconic, IsWindowVisible,
    IsZoomed, PostMessageW, RegisterWindowMessageW, RemovePropW, SPI_GETCLIENTAREAANIMATION,
    SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWMAXIMIZED, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetForegroundWindow, SetPropW, SetWindowLongPtrW,
    SetWindowPlacement, SetWindowPos, ShowWindow, SystemParametersInfoW, WINDOWPLACEMENT, WM_CHAR,
    WM_DEADCHAR, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_KEYDOWN, WM_KEYUP, WM_NCDESTROY,
    WM_QUERYENDSESSION, WM_SYSCHAR, WM_SYSDEADCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WPF_RESTORETOMAXIMIZED, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PCWSTR, PWSTR, w};

use crate::hotkey_tray::AppEvent;
use crate::keys::Mods;
use crate::settings::KeptPlace;

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Reads Windows `AppsUseLightTheme` (0 = dark, 1 = light). Returns `true` when dark.
pub fn windows_prefers_dark() -> bool {
    let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let value_name = wide("AppsUseLightTheme");
    let mut hkey = HKEY::default();
    // SAFETY: Standard Win32 read-only registry query against HKCU.
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut data: u32 = 1;
        let mut data_len: u32 = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_DWORD;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(value_name.as_ptr()),
            None,
            Some(&mut kind),
            Some((&mut data as *mut u32).cast::<u8>()),
            Some(&mut data_len),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        ok && data == 0
    }
}

/// True when Windows "Animation effects" / client-area animations are disabled.
pub fn reduce_motion_enabled() -> bool {
    let mut enabled: i32 = 1;
    // SAFETY: Standard Win32 SystemParametersInfoW query with BOOL output buffer.
    unsafe {
        let ok = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut enabled as *mut i32).cast()),
            Default::default(),
        )
        .is_ok();
        ok && enabled == 0
    }
}

/// Extracts the raw Win32 `HWND` from a GPUI `Window`.
pub fn hwnd_of(window: &Window) -> Option<isize> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
        _ => None,
    }
}

/// Part of a click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mouse {
    Move,
    /// A move with the left button held, as in a drag.
    Drag,
    Down,
    Up,
}

/// Tells one of Inline's own windows the mouse did something, for test runs. `at` is in the
/// window's device px. The message goes to that window only: no desktop input, no real
/// pointer, no focus change.
pub fn post_mouse_to_own(
    raw_hwnd: isize,
    part: Mouse,
    button: Option<gpui::MouseButton>,
    at: (i32, i32),
) {
    use gpui::MouseButton::{Middle, Navigate, Right};
    use gpui::NavigationDirection::{Back, Forward};
    use windows::Win32::UI::WindowsAndMessaging as msg;
    // The side buttons say which one in the high word: XBUTTON1 back, XBUTTON2 forward.
    let (what, side) = match (part, button) {
        (Mouse::Move | Mouse::Drag, _) => (msg::WM_MOUSEMOVE, 0),
        (Mouse::Down, Some(Right)) => (msg::WM_RBUTTONDOWN, 0),
        (Mouse::Up, Some(Right)) => (msg::WM_RBUTTONUP, 0),
        (Mouse::Down, Some(Middle)) => (msg::WM_MBUTTONDOWN, 0),
        (Mouse::Up, Some(Middle)) => (msg::WM_MBUTTONUP, 0),
        (Mouse::Down, Some(Navigate(Back))) => (msg::WM_XBUTTONDOWN, 1),
        (Mouse::Up, Some(Navigate(Back))) => (msg::WM_XBUTTONUP, 1),
        (Mouse::Down, Some(Navigate(Forward))) => (msg::WM_XBUTTONDOWN, 2),
        (Mouse::Up, Some(Navigate(Forward))) => (msg::WM_XBUTTONUP, 2),
        (Mouse::Down, _) => (msg::WM_LBUTTONDOWN, 0),
        (Mouse::Up, _) => (msg::WM_LBUTTONUP, 0),
    };
    let place = LPARAM(((at.1 as isize & 0xffff) << 16) | (at.0 as isize & 0xffff));
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Posting a plain mouse message to our own window, with no pointers in it.
    unsafe {
        if owned_by_us(hwnd) {
            // MK_LBUTTON, so GPUI sees the button held while it moves.
            let held = if part == Mouse::Drag { 0x0001 } else { 0 };
            let _ = msg::PostMessageW(Some(hwnd), what, WPARAM(held | (side << 16)), place);
        }
    }
}

/// Whether the left mouse button is down, as far as this thread's messages say.
pub fn left_button_held() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_LBUTTON;
    // SAFETY: Reads this thread's own key state.
    unsafe { GetKeyState(i32::from(VK_LBUTTON.0)) < 0 }
}

/// Whether Space is down, as far as this thread's messages say.
pub fn space_held() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_SPACE;
    // SAFETY: Reads this thread's own key state.
    unsafe { GetKeyState(i32::from(VK_SPACE.0)) < 0 }
}

/// Whether this thread's windows are on a desktop other than yours, as in `desk.py`'s tests,
/// where nothing can reach your windows or your mouse.
pub fn on_a_desktop_of_its_own() -> bool {
    use windows::Win32::System::StationsAndDesktops::{
        GetThreadDesktop, GetUserObjectInformationW, UOI_NAME,
    };
    let mut name = [0u16; 64];
    // SAFETY: a read-only query of this thread's desktop into a buffer of the size given; the
    // handle isn't ours to close.
    let got = unsafe {
        GetThreadDesktop(GetCurrentThreadId()).and_then(|d| {
            GetUserObjectInformationW(
                HANDLE(d.0),
                UOI_NAME,
                Some(name.as_mut_ptr().cast()),
                std::mem::size_of_val(&name) as u32,
                None,
            )
        })
    };
    let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
    got.is_ok() && !String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case("default")
}

/// Says Shift is held, or let go, for this thread only, for test runs. GPUI reads Shift with
/// `GetKeyState`, which answers from the calling thread's own key state, so this changes what
/// Inline's window sees and nothing else: no key is sent anywhere.
pub fn hold_shift_in_this_thread(down: bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardState, SetKeyboardState, VK_LSHIFT, VK_SHIFT,
    };
    let mut keys = [0u8; 256];
    // SAFETY: Reading and writing this thread's own 256-byte key state array.
    unsafe {
        if GetKeyboardState(&mut keys).is_ok() {
            let v = if down { 0x80 } else { 0 };
            keys[VK_SHIFT.0 as usize] = v;
            keys[VK_LSHIFT.0 as usize] = v;
            let _ = SetKeyboardState(&keys);
        }
    }
}

/// Turns the mouse wheel over one of Inline's own windows, for test runs: `notches` up (more
/// than 0) or down. `at` is in the window's device px; Windows sends the wheel in screen px.
pub fn post_wheel_to_own(raw_hwnd: isize, at: (i32, i32), notches: i32) {
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::WindowsAndMessaging as msg;
    let hwnd = HWND(raw_hwnd as *mut _);
    let mut p = POINT { x: at.0, y: at.1 };
    let delta = (notches * 120) as i16 as u16 as usize;
    // SAFETY: Reading our own window's place into a local, then posting it a plain wheel
    // message with no pointers in it.
    unsafe {
        if owned_by_us(hwnd) && ClientToScreen(hwnd, &mut p).as_bool() {
            let place = LPARAM(((p.y as isize & 0xffff) << 16) | (p.x as isize & 0xffff));
            let _ = msg::PostMessageW(Some(hwnd), msg::WM_MOUSEWHEEL, WPARAM(delta << 16), place);
        }
    }
}

/// Whether a window belongs to this process.
///
/// # Safety
/// Safe for any value: Windows checks the handle.
unsafe fn owned_by_us(hwnd: HWND) -> bool {
    let mut pid = 0;
    // SAFETY: `pid` outlives the call, and a bad handle only leaves it at 0.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid == std::process::id()
}

/// Shows and focuses a window, restoring it if minimized or hidden without un-maximizing it.
/// If its monitor is gone, it moves to one that's there. Call it outside a GPUI update.
pub fn show_and_focus_window(raw_hwnd: isize) {
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Showing and focusing our own GPUI window HWND, attaching thread input briefly
    // only if Windows blocks SetForegroundWindow from another foreground thread.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
    }
    keep_on_screen(raw_hwnd);
    bring_to_front(hwnd);
}

/// Brings our window to the front, attaching thread input briefly only if Windows blocks
/// `SetForegroundWindow` because another app is in front (after a snip, for example).
fn bring_to_front(hwnd: HWND) {
    // SAFETY: Focusing our own window; the input attachment is undone straight away.
    unsafe {
        let _ = BringWindowToTop(hwnd);
        if !SetForegroundWindow(hwnd).as_bool() {
            let fg = GetForegroundWindow();
            let fg_tid = if !fg.0.is_null() {
                GetWindowThreadProcessId(fg, None)
            } else {
                0
            };
            let cur_tid = GetCurrentThreadId();
            if fg_tid != 0 && fg_tid != cur_tid {
                let attached = AttachThreadInput(fg_tid, cur_tid, true).as_bool();
                let _ = BringWindowToTop(hwnd);
                let _ = SetForegroundWindow(hwnd);
                if attached {
                    let _ = AttachThreadInput(fg_tid, cur_tid, false);
                }
            }
        }
    }
}

/// Whether our window is the one you're working in: the Show hotkey hides it then, and
/// brings it up when it's hidden, minimized or behind another window.
pub fn in_front(raw_hwnd: isize) -> bool {
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Read-only Win32 visibility/focus queries on our own window HWND.
    unsafe {
        IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
            && GetForegroundWindow() == hwnd
    }
}

/// Whether anyone could see our window: not in the tray, not minimised.
pub fn on_show(raw_hwnd: isize) -> bool {
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Read-only Win32 visibility queries on our own window HWND.
    unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() }
}

/// Hides a window without destroying its DirectX swapchain (for instant Capture toggle).
pub fn hide_window(raw_hwnd: isize) {
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Hiding our own pre-warmed GPUI window HWND.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// Shows the Quick capture window over everything, centred 28% from the top of the monitor the
/// mouse is on and inside its work area. `width` and `height` are what it
/// draws, in px at 100%: the monitor's scale and the window's frame are added here.
///
/// Call it outside a GPUI update: GPUI drops the size and place messages this sends if it's
/// busy, and then draws at the old size.
pub fn show_capture_on_cursor_monitor(raw_hwnd: isize, width: f32, height: f32) {
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Reading the cursor and a monitor, then placing and showing our own window.
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let Some(work) = work_area(monitor) else {
            show_and_focus_window(raw_hwnd);
            return;
        };
        if MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) != monitor {
            // There first, so the window has that monitor's scale when it's measured.
            let _ = SetWindowPos(
                hwnd,
                None,
                work.left,
                work.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let (mut outer, mut inner) = (RECT::default(), RECT::default());
        let _ = GetWindowRect(hwnd, &mut outer);
        let _ = GetClientRect(hwnd, &mut inner);
        let frame_w = (outer.right - outer.left) - inner.right;
        let frame_h = (outer.bottom - outer.top) - inner.bottom;
        let w = (width * scale).round() as i32 + frame_w.max(0);
        let h = (height * scale).round() as i32 + frame_h.max(0);
        let x = work.left + (work.right - work.left - w) / 2;
        let y = work.top + ((work.bottom - work.top) as f32 * 0.28) as i32;
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x.max(work.left),
            y.min(work.bottom - h).max(work.top),
            w,
            h,
            SWP_SHOWWINDOW,
        );
    }
    bring_to_front(hwnd);
}

/// A monitor's area without the taskbar.
fn work_area(monitor: HMONITOR) -> Option<RECT> {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` has its size set and outlives the call.
    unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() }.then_some(info.rcWork)
}

/// Where a window of this size and place fits in a work area. `whole`: all of it, made
/// smaller if it must be. Otherwise only so much that its title bar can be reached. `frame`
/// is the invisible edge Windows keeps round a window, which may hang over.
fn fit_rect(r: RECT, work: RECT, frame: i32, whole: bool) -> RECT {
    let (mut w, mut h) = (r.right - r.left, r.bottom - r.top);
    let (mut x, mut y) = (r.left, r.top);
    if whole {
        w = w.min(work.right - work.left + 2 * frame);
        h = h.min(work.bottom - work.top + frame);
        x = x.min(work.right + frame - w).max(work.left - frame);
        y = y.min(work.bottom + frame - h).max(work.top);
    } else {
        // A hand's width of the title bar.
        let grip = 12 * frame.max(8);
        x = x.min(work.right - grip).max(work.left + grip - w);
        y = y.min(work.bottom - 6 * frame.max(8)).max(work.top);
    }
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

/// Moves our window so its title bar can be reached, and makes one that's bigger than its
/// screen fit. Does nothing for a maximized or minimized one. Call it outside a GPUI update.
fn keep_on_screen(raw_hwnd: isize) {
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Reading and setting our own window's place.
    unsafe {
        if IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return;
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return;
        }
        let Some(work) = work_area(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)) else {
            return;
        };
        let frame = (8 * GetDpiForWindow(hwnd).max(96) / 96) as i32;
        let bigger = r.right - r.left > work.right - work.left + 2 * frame
            || r.bottom - r.top > work.bottom - work.top + 2 * frame;
        let to = fit_rect(r, work, frame, bigger);
        if to != r {
            let _ = SetWindowPos(
                hwnd,
                None,
                to.left,
                to.top,
                to.right - to.left,
                to.bottom - to.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

/// Where our window is and how big, to open there next time. None while it isn't showing.
pub fn place_of(raw_hwnd: isize) -> Option<KeptPlace> {
    let hwnd = HWND(raw_hwnd as *mut _);
    let mut p = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SAFETY: Reading our own window; `p` has its size set and outlives the call.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || GetWindowPlacement(hwnd, &mut p).is_err() {
            return None;
        }
    }
    let r = p.rcNormalPosition;
    Some(KeptPlace {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
        maximized: p.showCmd == SW_SHOWMAXIMIZED.0 as u32
            || p.flags.contains(WPF_RESTORETOMAXIMIZED),
    })
}

/// Shows our window for the first time: where it was last time, or `size` (px at 100%) in
/// the middle of the main screen, made smaller if that screen is. Call it
/// outside a GPUI update.
pub fn open_window_at(raw_hwnd: isize, kept: Option<KeptPlace>, size: (f32, f32)) {
    let hwnd = HWND(raw_hwnd as *mut _);
    let sane = kept.filter(|k| {
        k.right.saturating_sub(k.left) >= 200
            && k.bottom.saturating_sub(k.top) >= 200
            && [k.left, k.top, k.right, k.bottom]
                .iter()
                .all(|v| v.abs() < 100_000)
    });
    // SAFETY: Reading the main monitor and placing our own window.
    unsafe {
        if let Some(k) = sane {
            let p = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                showCmd: if k.maximized {
                    SW_SHOWMAXIMIZED.0 as u32
                } else {
                    SW_SHOWNORMAL.0 as u32
                },
                rcNormalPosition: RECT {
                    left: k.left,
                    top: k.top,
                    right: k.right,
                    bottom: k.bottom,
                },
                ..Default::default()
            };
            // Twice: arriving on a monitor with another scale, the window is resized for
            // it, and the size kept is already that monitor's.
            let _ = SetWindowPlacement(hwnd, &p);
            let _ = SetWindowPlacement(hwnd, &p);
        } else {
            let main = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            if let Some(work) = work_area(main) {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    work.left,
                    work.top,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                let frame = (8.0 * scale).round() as i32;
                let w = (size.0 * scale).round() as i32 + 2 * frame;
                let h = (size.1 * scale).round() as i32 + frame;
                let x = work.left + (work.right - work.left - w) / 2;
                let y = work.top + (work.bottom - work.top - h) / 2;
                let to = fit_rect(
                    RECT {
                        left: x,
                        top: y,
                        right: x + w,
                        bottom: y + h,
                    },
                    work,
                    frame,
                    true,
                );
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    to.left,
                    to.top,
                    to.right - to.left,
                    to.bottom - to.top,
                    SWP_NOZORDER | SWP_SHOWWINDOW,
                );
            }
        }
    }
    show_and_focus_window(raw_hwnd);
}

// ---- What other programs and Windows say to our windows ------------------------------------

const WINDOW_HOOK_ID: usize = 0x1E_31;
/// Marks Inline's own main window, so a second start never mistakes another window called
/// "Inline" for it.
const MAIN_MARK: PCWSTR = w!("InlineMainWindow");

/// "Show yourself", from a second start. Setup asks "quit" with [`inline_core::install::ASK_QUIT`].
fn ask_show() -> u32 {
    static MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    // SAFETY: Registers a constant, NUL-terminated name.
    *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(w!("InlineShow")) })
}

fn ask_quit() -> u32 {
    static MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let name = wide(inline_core::install::ASK_QUIT);
    // SAFETY: The name is NUL-terminated and outlives the call.
    *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(PCWSTR(name.as_ptr())) })
}

/// Listens on one of our windows before GPUI does. A hidden window stays hidden when a
/// monitor goes: GPUI shows any window whose monitor went, hidden or not.
/// With `main`, the window is marked as Inline's main one, and a second start or Setup can
/// ask it to show or quit. The window lasts as long as Inline, and so does what's kept here.
pub fn watch_window(raw_hwnd: isize, main: Option<async_channel::Sender<AppEvent>>) {
    let hwnd = HWND(raw_hwnd as *mut _);
    let is_main = main.is_some();
    let kept = Box::into_raw(Box::new(main)) as usize;
    // SAFETY: Subclassing our own window on its own thread. `kept` is never freed, so the
    // procedure can read it whenever a message comes.
    unsafe {
        if is_main {
            let _ = SetPropW(hwnd, MAIN_MARK, Some(HANDLE(hwnd.0)));
        }
        let _ = SetWindowSubclass(hwnd, Some(window_hook_proc), WINDOW_HOOK_ID, kept);
    }
}

/// The window that listens, and what it does then.
type SessionEnds = (isize, Box<dyn Fn(bool)>);

thread_local! {
    static SESSION_ENDS: RefCell<Option<SessionEnds>> = const { RefCell::new(None) };
}

/// What to do when Windows goes off or signs you out: once when it asks (false), and once when
/// it's sure (true). It has to be done when it comes back, so it runs right there, on the
/// window's own thread.
pub fn on_session_end(raw_hwnd: isize, f: impl Fn(bool) + 'static) {
    SESSION_ENDS.with(|s| *s.borrow_mut() = Some((raw_hwnd, Box::new(f))));
}

/// Whether this window is the one that listens for the end of the session.
fn hears_the_end(hwnd: HWND) -> bool {
    SESSION_ENDS.with(|s| {
        s.try_borrow()
            .is_ok_and(|s| s.as_ref().is_some_and(|(h, _)| *h == hwnd.0 as isize))
    })
}

fn session_ends(hwnd: HWND, now: bool) {
    // SAFETY: our own window; the reason is NUL-terminated and copied by Windows.
    unsafe {
        if now {
            let _ = ShutdownBlockReasonCreate(hwnd, w!("Keeping what you were writing"));
        }
        // Never a panic into Windows: GPUI would be in the middle of something else.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            SESSION_ENDS.with(|s| {
                if let Some((_, f)) = s.borrow().as_ref() {
                    f(now);
                }
            });
        }));
        if now {
            let _ = ShutdownBlockReasonDestroy(hwnd);
        }
    }
}

/// # Safety
/// Called by Windows with the pointer [`watch_window`] left, which is never freed.
unsafe extern "system" fn window_hook_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    kept: usize,
) -> LRESULT {
    // SAFETY: See above; the rest reads our own window or passes the message on.
    unsafe {
        if msg == WM_DISPLAYCHANGE && !IsWindowVisible(hwnd).as_bool() {
            return LRESULT(0);
        }
        if msg == WM_NCDESTROY {
            let _ = RemovePropW(hwnd, MAIN_MARK);
        }
        if matches!(msg, WM_QUERYENDSESSION | WM_ENDSESSION) && hears_the_end(hwnd) {
            if msg == WM_QUERYENDSESSION {
                session_ends(hwnd, false);
                return LRESULT(1);
            }
            if wparam.0 != 0 {
                session_ends(hwnd, true);
            }
            return LRESULT(0);
        }
        if let Some(tx) = &*(kept as *const Option<async_channel::Sender<AppEvent>>) {
            if msg == ask_show() {
                let _ = tx.try_send(AppEvent::TrayOpen);
                return LRESULT(1);
            }
            if msg == ask_quit() {
                let _ = tx.try_send(AppEvent::TrayQuit);
                return LRESULT(1);
            }
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }
}

/// The main window of the Inline that's running, in whichever process it is.
fn running_main_window() -> Option<HWND> {
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` points to the local below, which outlives the enumeration.
        unsafe {
            if GetPropW(hwnd, MAIN_MARK).is_invalid() {
                return BOOL(1);
            }
            *(found.0 as *mut HWND) = hwnd;
        }
        BOOL(0)
    }
    let mut found = HWND::default();
    // SAFETY: The callback only writes `found`, which outlives the call.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut HWND as isize));
    }
    (!found.0.is_null()).then_some(found)
}

/// Asks the Inline that's running to show itself. One that's still starting gets some
/// seconds. False if none answers.
fn show_running_inline() -> bool {
    for _ in 0..80 {
        if let Some(hwnd) = running_main_window() {
            // SAFETY: A plain message to another window of Inline's, and letting that
            // process, which the user just asked for, come to the front.
            return unsafe {
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                PostMessageW(Some(hwnd), ask_show(), WPARAM(0), LPARAM(0)).is_ok()
            };
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

/// Has Windows draw the thin frame round the window in `rgb` (0xRRGGBB), the app's own edge
/// colour, instead of its light grey. "No colour" doesn't work: Windows keeps the frame's 1 or
/// 2 pixels outside the drawn area either way and leaves them black. Windows before 11 have
/// no such frame and ignore it.
pub fn set_frame_colour(raw_hwnd: isize, rgb: u32) {
    let hwnd = HWND(raw_hwnd as *mut _);
    // COLORREF is 0x00BBGGRR.
    let colour = ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF);
    // SAFETY: Setting an attribute of our own window; the pointer and size describe `colour`.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &colour as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

/// Has Windows round a frameless window's corners and draw its edge and shadow, as it does
/// for its own small windows. False before Windows 11, which can't.
pub fn round_corners(raw_hwnd: isize) -> bool {
    use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
    // SAFETY: Setting an attribute of our own window; the pointer and size describe the value.
    unsafe {
        DwmSetWindowAttribute(
            HWND(raw_hwnd as *mut _),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &DWMWCP_ROUND as *const _ as *const _,
            std::mem::size_of_val(&DWMWCP_ROUND) as u32,
        )
    }
    .is_ok()
}

/// Shows a hidden window for an `--offscreen` screenshot run without it ever appearing on
/// the user's screen: far outside every monitor, cloaked by DWM, left out of the taskbar, at
/// the bottom of the window stack and never activated. PrintWindow still reads it. Such a
/// window gets no paint messages from the frame loop, so pair this with `force_paint`.
pub fn show_cloaked(raw_hwnd: isize, width_px: i32, height_px: i32) {
    let hwnd = HWND(raw_hwnd as *mut _);
    let cloak = BOOL(1);
    // SAFETY: Changing styles of, cloaking and showing our own hidden GPUI window. The
    // attribute pointer and size describe the local `cloak` value.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let ex = (ex | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &cloak as *const BOOL as *const _,
            std::mem::size_of::<BOOL>() as u32,
        );
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_BOTTOM),
            -20000,
            -20000,
            width_px,
            height_px,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

/// Resizes our own window without activating it or changing its place in the z-order.
/// GPUI's resize activates the window, which an off-screen test window must never do.
pub fn resize_without_activating(raw_hwnd: isize, width_px: i32, height_px: i32) {
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Resizing our own GPUI window; no pointers are passed.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            width_px,
            height_px,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Asks Windows for a paint message even when no part of the window is on a monitor
/// (`--offscreen` runs), so GPUI keeps drawing frames.
pub fn force_paint(raw_hwnd: isize) {
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Requesting a repaint of our own window; no memory is passed.
    unsafe {
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_INTERNALPAINT);
    }
}

/// Returns the foreground window's lowercase executable stem (e.g. `"robloxstudiobeta"`, `"code"`),
/// used to suggest a profile when Quick Capture opens.
pub fn foreground_app_stem() -> Option<String> {
    // SAFETY: Read-only Win32 query of foreground window's process image path.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        let ok =
            QueryFullProcessImageNameW(proc, Default::default(), PWSTR(buf.as_mut_ptr()), &mut len)
                .is_ok();
        let _ = CloseHandle(proc);
        if !ok || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&full)
            .file_stem()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
    }
}

/// Single-instance Win32 mutex guard.
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    /// Acquires the named mutex. Returns `None` if another instance is already running
    /// (and asks that one to show its window).
    pub fn acquire() -> Option<Self> {
        let name = wide("Local\\InlineDesktopAppSingleInstance");
        // SAFETY: Standard Win32 named mutex for single-instance enforcement.
        unsafe {
            let Ok(handle) = CreateMutexW(None, false, PCWSTR(name.as_ptr())) else {
                return Some(Self {
                    handle: HANDLE::default(),
                });
            };
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(handle);
                if !show_running_inline() {
                    say_problem(
                        "Inline is already running, but its window doesn't answer. Quit it from the tray (or end Inline in Task Manager), then start it again.",
                        false,
                    );
                }
                return None;
            }
            Some(Self { handle })
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.0.is_null() {
            // SAFETY: Closing our owned Win32 mutex handle.
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

/// Reads whether Inline is registered in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn start_at_login_enabled() -> bool {
    let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let value_name = wide("Inline");
    let mut hkey = HKEY::default();
    // SAFETY: Standard read-only registry query on HKCU\...\Run.
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let exists =
            RegQueryValueExW(hkey, PCWSTR(value_name.as_ptr()), None, None, None, None).is_ok();
        let _ = RegCloseKey(hkey);
        exists
    }
}

/// Sets or clears Inline in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn set_start_at_login(enabled: bool) -> Result<(), String> {
    let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let value_name = wide("Inline");
    let mut hkey = HKEY::default();
    // SAFETY: Standard HKCU\...\Run registry write scoped to our own "Inline" value.
    unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_WRITE,
            &mut hkey,
        )
        .ok()
        .map_err(|e| format!("Could not open Windows Run key: {e}"))?;

        let result = if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Could not find Inline executable path: {e}"))?;
            let cmd = format!("\"{}\" --minimized", exe.display());
            let wcmd = wide(&cmd);
            let bytes = std::slice::from_raw_parts(wcmd.as_ptr().cast::<u8>(), wcmd.len() * 2);
            RegSetValueExW(
                hkey,
                PCWSTR(value_name.as_ptr()),
                Some(0),
                REG_SZ,
                Some(bytes),
            )
            .ok()
            .map_err(|e| format!("Could not enable start at login: {e}"))
        } else {
            // Ignoring ERROR_FILE_NOT_FOUND when already absent.
            let _ = RegDeleteValueW(hkey, PCWSTR(value_name.as_ptr()));
            Ok(())
        };
        let _ = RegCloseKey(hkey);
        result
    }
}

/// Tells Windows the name and picture our notifications carry, under
/// `HKCU\Software\Classes\AppUserModelId\<app>`. Without it they still come, unnamed.
pub fn say_who_notices_are_from(app: &str, icon: &std::path::Path) {
    let subkey = wide(&format!(r"Software\Classes\AppUserModelId\{app}"));
    let mut hkey = HKEY::default();
    // SAFETY: a key of our own under HKCU, made if it's missing, with two text values whose
    // buffers are NUL-ended and outlive the calls.
    unsafe {
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }
        for (name, value) in [
            ("DisplayName", "Inline".to_string()),
            ("IconUri", icon.to_string_lossy().into_owned()),
        ] {
            let (name, value) = (wide(name), wide(&value));
            let bytes = std::slice::from_raw_parts(value.as_ptr().cast::<u8>(), value.len() * 2);
            let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), Some(0), REG_SZ, Some(bytes));
        }
        let _ = RegCloseKey(hkey);
    }
}

/// Runs Windows' "open" on a file, web address or `ms-` link, on a short thread of its own.
/// ShellExecute handles window messages while it works. On GPUI's thread that re-enters the
/// app in the middle of an update and Inline stops ("RefCell already borrowed"), so it never
/// runs there. Waits up to two seconds for the answer; a slower start counts as under way.
fn shell_open(target: &str) -> bool {
    use std::sync::mpsc::{RecvTimeoutError, channel};
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    let target = wide(target);
    let (tx, rx) = channel();
    let spawned = std::thread::Builder::new()
        .name("shell-open".into())
        .spawn(move || {
            let op = wide("open");
            let mut info = SHELLEXECUTEINFOW {
                cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                // As ShellExecuteW itself: no Windows error box, the caller says what went wrong.
                fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
                lpVerb: PCWSTR(op.as_ptr()),
                lpFile: PCWSTR(target.as_ptr()),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            // SAFETY: COM is set up for this thread only, as ShellExecute asks, and undone
            // after. `info` and the strings it points to live until the call returns.
            let opened = unsafe {
                let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
                let opened = ShellExecuteExW(&mut info).is_ok();
                if com.is_ok() {
                    CoUninitialize();
                }
                opened
            };
            let _ = tx.send(opened);
        });
    if spawned.is_err() {
        return false;
    }
    match rx.recv_timeout(std::time::Duration::from_secs(2)) {
        Ok(opened) => opened,
        Err(RecvTimeoutError::Timeout) => true,
        Err(RecvTimeoutError::Disconnected) => false,
    }
}

/// Opens a file with the user's default external editor.
pub fn open_in_external_editor(path: &Path) -> Result<(), String> {
    if !shell_open(&path.to_string_lossy()) {
        Err(format!(
            "Could not open {} in external editor.",
            path.display()
        ))
    } else {
        Ok(())
    }
}

/// Opens an `http://` or `https://` URL in the user's default browser.
pub fn open_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err("Only http:// and https:// addresses can be opened in a browser.".into());
    }
    if !shell_open(trimmed) {
        Err(format!("Could not open {trimmed} in your browser."))
    } else {
        Ok(())
    }
}

/// Opens a file in the program Windows uses for it, such as a video in the user's player.
pub fn open_file(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err("That file isn't there any more.".into());
    }
    if !shell_open(&path.to_string_lossy()) {
        Err("Windows has no program to open that file.".into())
    } else {
        Ok(())
    }
}

/// A video's first frame as Windows shows it in Explorer, at most `size` px across, from the
/// thumbnail maker Windows has for it. None when Windows has none (it never falls back to an
/// icon).
pub fn video_still(path: &Path, size: u32) -> Option<image::DynamicImage> {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits, GetObjectW, HGDIOBJ,
    };
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK,
        SIIGBF_THUMBNAILONLY,
    };
    let target = wide(&path.to_string_lossy());
    // SAFETY: COM is started and stopped on this thread around the call; the bitmap Windows
    // hands back is read into a buffer of exactly its size and then deleted.
    unsafe {
        let started = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let out = (|| {
            let factory: IShellItemImageFactory =
                SHCreateItemFromParsingName(PCWSTR(target.as_ptr()), None).ok()?;
            let side = size as i32;
            let bitmap = factory
                .GetImage(
                    SIZE { cx: side, cy: side },
                    SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK,
                )
                .ok()?;
            let mut bm = BITMAP::default();
            let got = GetObjectW(
                HGDIOBJ(bitmap.0),
                std::mem::size_of::<BITMAP>() as i32,
                Some(&mut bm as *mut BITMAP as *mut core::ffi::c_void),
            );
            let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
            let mut pixels = vec![0u8; (w.max(0) * h * 4) as usize];
            let mut info = BITMAPINFO {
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
            let dc = CreateCompatibleDC(None);
            let rows = GetDIBits(
                dc,
                bitmap,
                0,
                h as u32,
                Some(pixels.as_mut_ptr() as *mut core::ffi::c_void),
                &mut info,
                DIB_RGB_COLORS,
            );
            let _ = DeleteDC(dc);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            if got == 0 || rows == 0 || w <= 0 || h <= 0 {
                return None;
            }
            for p in pixels.as_chunks_mut::<4>().0 {
                p.swap(0, 2);
                p[3] = 255;
            }
            image::RgbaImage::from_raw(w as u32, h as u32, pixels)
                .map(image::DynamicImage::ImageRgba8)
        })();
        if started {
            CoUninitialize();
        }
        out
    }
}

/// Shows a file in Windows Explorer, selected, without opening it.
pub fn select_in_explorer(file: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    // Explorer reads its own command line: only the path may be quoted. Quoted as one piece
    // with `/select,`, a path with a space opens Documents instead.
    let mut arg = std::ffi::OsString::from("/select,\"");
    arg.push(file.as_os_str());
    arg.push("\"");
    Command::new("explorer.exe")
        .raw_arg(arg)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not open Explorer: {e}"))
}

/// A file an agent names that's safe to open with its app: words, pages and pictures, never
/// something that runs.
pub fn is_document(file: &Path) -> bool {
    file.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "md" | "markdown"
                | "txt"
                | "log"
                | "pdf"
                | "json"
                | "csv"
                | "png"
                | "jpg"
                | "jpeg"
                | "webp"
                | "gif"
        )
    })
}

/// Opens a folder in Windows Explorer.
pub fn reveal_in_explorer(folder: &Path) -> Result<(), String> {
    Command::new("explorer.exe")
        .arg(folder)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not open Explorer: {e}"))
}

// ---- Hotkey recorder -----------------------------------------------------------------------

thread_local! {
    /// Where the next recorded key goes. Taken by the first key, so only one is sent.
    static KEY_CAPTURE: RefCell<Option<async_channel::Sender<AppEvent>>> =
        const { RefCell::new(None) };
}

const KEY_CAPTURE_ID: usize = 0x1E_2E;

/// Catches the next key pressed in our window, before GPUI sees it, and sends its Windows
/// virtual-key code (`AppEvent::KeyRecorded`). GPUI's own key events drop keys such as Pause
/// and ScrollLock and turn Shift+1 into "!", so the recorder reads the raw key instead.
/// Modifier keys pass through; a bare modifier is never recorded. Call on the window's thread.
pub fn start_key_capture(raw_hwnd: isize, tx: async_channel::Sender<AppEvent>) -> bool {
    KEY_CAPTURE.with(|k| *k.borrow_mut() = Some(tx));
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Subclassing our own GPUI window on its own thread; `key_capture_proc` forwards
    // everything it doesn't handle to `DefSubclassProc`.
    unsafe { SetWindowSubclass(hwnd, Some(key_capture_proc), KEY_CAPTURE_ID, 0).as_bool() }
}

pub fn stop_key_capture(raw_hwnd: isize) {
    KEY_CAPTURE.with(|k| *k.borrow_mut() = None);
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Removing the subclass `start_key_capture` added to our own window.
    unsafe {
        let _ = RemoveWindowSubclass(hwnd, Some(key_capture_proc), KEY_CAPTURE_ID);
    }
}

const MODIFIER_KEYS: [VIRTUAL_KEY; 11] = [
    VK_SHIFT,
    VK_CONTROL,
    VK_MENU,
    VK_LSHIFT,
    VK_RSHIFT,
    VK_LCONTROL,
    VK_RCONTROL,
    VK_LMENU,
    VK_RMENU,
    VK_LWIN,
    VK_RWIN,
];

fn key_is_down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: Reads this thread's keyboard state for one key.
    unsafe { GetKeyState(i32::from(vk.0)) < 0 }
}

fn current_mods() -> Mods {
    Mods {
        ctrl: key_is_down(VK_CONTROL),
        alt: key_is_down(VK_MENU),
        shift: key_is_down(VK_SHIFT),
        win: key_is_down(VK_LWIN) || key_is_down(VK_RWIN),
    }
}

// Unsafe because Windows calls it as a window procedure (SetWindowSubclass) with raw
// arguments; it only reads them and hands the rest to DefSubclassProc.
unsafe extern "system" fn key_capture_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
            let vk = VIRTUAL_KEY(wparam.0 as u16);
            if MODIFIER_KEYS.contains(&vk) {
                // SAFETY: Passing modifier keys on to GPUI unchanged.
                return unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            }
            let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            // Windows sends PrintScreen only as a key going up.
            if (down || vk == VK_SNAPSHOT)
                && let Some(tx) = KEY_CAPTURE.with(|k| k.borrow_mut().take())
            {
                let _ = tx.try_send(AppEvent::KeyRecorded {
                    vk: vk.0,
                    mods: current_mods(),
                });
            }
            LRESULT(0)
        }
        // No characters reach a text field while recording.
        WM_CHAR | WM_SYSCHAR | WM_DEADCHAR | WM_SYSDEADCHAR => LRESULT(0),
        // SAFETY: Everything else goes on to GPUI's window procedure.
        _ => unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) },
    }
}

// ---- Snip ----------------------------------------------------------------------------------

/// The clipboard's sequence number; it changes whenever anything is copied.
pub fn clipboard_sequence() -> u32 {
    // SAFETY: Standard Win32 GetClipboardSequenceNumber, thread-safe and lock-free.
    unsafe { GetClipboardSequenceNumber() }
}

/// Whether the clipboard holds an image: a DIB, a bitmap, or the "PNG" format Snipping Tool
/// and browsers add.
pub fn clipboard_has_image() -> bool {
    // Standard clipboard format ids (winuser.h): CF_BITMAP 2, CF_DIB 8, CF_DIBV5 17.
    const STANDARD: [u32; 3] = [8, 17, 2];
    // SAFETY: Format queries only; the clipboard isn't opened.
    unsafe {
        STANDARD
            .iter()
            .any(|&f| IsClipboardFormatAvailable(f).is_ok())
            || IsClipboardFormatAvailable(RegisterClipboardFormatW(w!("PNG"))).is_ok()
    }
}

/// Whether the program that copied this asked clipboard tools not to keep it, as password
/// managers and private browser windows do.
pub fn clipboard_is_private() -> bool {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    // SAFETY: format queries only; the clipboard isn't opened.
    let there = |f: u32| unsafe { IsClipboardFormatAvailable(f).is_ok() };
    if [
        "ExcludeClipboardContentFromMonitorProcessing",
        "Clipboard Viewer Ignore",
    ]
    .iter()
    .any(|name| there(clipboard_format(name)))
    {
        return true;
    }
    let history = clipboard_format("CanIncludeInClipboardHistory");
    if !there(history) {
        return false;
    }
    // SAFETY: opened and closed here; the block stays the clipboard's, is locked while its
    // first four bytes are read, and only when it has four.
    unsafe {
        // Another program may have it open for a moment.
        let open = (0..10).any(|_| {
            OpenClipboard(None).is_ok() || {
                std::thread::sleep(std::time::Duration::from_millis(5));
                false
            }
        });
        if !open {
            // It has the mark, and most programs only set it to say no.
            return true;
        }
        let says = GetClipboardData(history).ok().and_then(|h| {
            let h = HGLOBAL(h.0);
            if GlobalSize(h) < 4 {
                return None;
            }
            let at = GlobalLock(h).cast::<u32>();
            let v = (!at.is_null()).then(|| at.read_unaligned());
            let _ = GlobalUnlock(h);
            v
        });
        let _ = CloseClipboard();
        says == Some(0)
    }
}

/// The number Windows gives a kind of clipboard data by its name.
pub fn clipboard_format(name: &str) -> u32 {
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    let name = wide(name);
    // SAFETY: `name` ends in a zero and outlives the call.
    unsafe { RegisterClipboardFormatW(PCWSTR(name.as_ptr())) }
}

/// Puts one thing on the clipboard in several kinds, in place of what's there.
pub fn set_clipboard(kinds: &[(u32, Vec<u8>)]) -> Result<(), String> {
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    let failed = |e: windows::core::Error| format!("Couldn't copy it: {}", e.message());
    // SAFETY: the clipboard is opened and closed on this thread; each block is as long as what
    // is copied into it, and belongs to Windows once SetClipboardData has taken it.
    unsafe {
        // Another program can have it open for a moment.
        let mut tries = 0;
        while let Err(e) = OpenClipboard(None) {
            tries += 1;
            if tries > 20 {
                return Err(failed(e));
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        let done = (|| {
            EmptyClipboard()?;
            for (kind, bytes) in kinds.iter().filter(|(k, b)| *k != 0 && !b.is_empty()) {
                let block = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
                let to = GlobalLock(block);
                if to.is_null() {
                    let _ = GlobalFree(Some(block));
                    return Err(windows::core::Error::from_win32());
                }
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), to.cast::<u8>(), bytes.len());
                let _ = GlobalUnlock(block);
                if let Err(e) = SetClipboardData(*kind, Some(HANDLE(block.0))) {
                    let _ = GlobalFree(Some(block));
                    return Err(e);
                }
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        done.map_err(failed)
    }
}

/// The folder recordings go in: `Inline` in your Videos, wherever Windows keeps those.
pub fn recordings_folder() -> std::path::PathBuf {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    if let Some(p) = std::env::var_os("INLINE_RECORDINGS").filter(|v| !v.is_empty()) {
        return p.into();
    }
    // SAFETY: the text Windows hands back is read once and then freed, as it asks.
    let videos = unsafe {
        SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None)
            .ok()
            .and_then(|p| {
                let text = p.to_string().ok();
                CoTaskMemFree(Some(p.0 as *const _));
                text
            })
    };
    videos
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| inline_core::home().join("Videos"))
        .join("Inline")
}

/// Puts a file in the Recycle Bin.
pub fn recycle(file: &Path) -> Result<(), String> {
    use windows::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW,
        SHFileOperationW,
    };
    // A list of one: it ends in two zeros.
    let mut from = wide(&file.to_string_lossy());
    from.push(0);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT).0 as u16,
        ..Default::default()
    };
    // SAFETY: `op` and the list it points to outlive the call.
    let failed = unsafe { SHFileOperationW(&mut op) };
    if failed != 0 || op.fAnyOperationsAborted.as_bool() || file.exists() {
        return Err("Windows couldn't put it in the Recycle Bin. Is it open somewhere?".into());
    }
    Ok(())
}

/// Shows a small window of ours in the top right corner of the display at `at`, over
/// everything and without taking the keyboard, at `size` px at 100%. Call it outside a GPUI
/// update, like [`show_capture_on_cursor_monitor`].
pub fn show_in_corner(raw_hwnd: isize, at: (i32, i32), size: (f32, f32)) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, SWP_FRAMECHANGED, WS_EX_NOACTIVATE, WS_POPUP,
    };
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Styling, placing and showing our own window on a monitor Windows names.
    unsafe {
        let monitor = MonitorFromPoint(POINT { x: at.0, y: at.1 }, MONITOR_DEFAULTTONEAREST);
        let Some(work) = work_area(monitor) else {
            return;
        };
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let quiet = ex | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) as isize;
        if quiet != ex {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, quiet);
            // No frame of any kind: the window is what's drawn in it.
            SetWindowLongPtrW(hwnd, GWL_STYLE, WS_POPUP.0 as isize);
        }
        if MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) != monitor {
            // There first, so the window has that monitor's scale when it's measured.
            let _ = SetWindowPos(
                hwnd,
                None,
                work.left,
                work.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let (w, h) = (
            (size.0 * scale).round() as i32,
            (size.1 * scale).round() as i32,
        );
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            work.right - w - (14.0 * scale) as i32,
            // Under the buttons of a window that fills the screen.
            work.top + (44.0 * scale) as i32,
            w,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
        );
    }
}

/// Puts the Quick note's window at its size (px at 100%), over everything: at `at` if that's
/// given, where it is if it's showing, or top right on the mouse's display: Windows puts its
/// notices bottom right. All of it stays
/// on the screen. `focus` also shows it and hands it the keyboard. Call it outside a GPUI
/// update, like [`show_capture_on_cursor_monitor`].
pub fn place_note(raw_hwnd: isize, at: Option<(i32, i32)>, size: (f32, f32), focus: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{GWL_STYLE, SWP_FRAMECHANGED, WS_POPUP};
    let hwnd = HWND(raw_hwnd as *mut _);
    let here = corner_of(raw_hwnd);
    // SAFETY: Styling, placing and showing our own window on a monitor Windows names.
    unsafe {
        if here.is_none() {
            // No frame of any kind: the window is what's drawn in it.
            SetWindowLongPtrW(hwnd, GWL_STYLE, WS_POPUP.0 as isize);
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_TOOLWINDOW.0 as isize);
        }
        let at = here.or(at);
        let mut p = POINT::default();
        match at {
            Some((x, y)) => p = POINT { x, y },
            None => {
                let _ = GetCursorPos(&mut p);
            }
        }
        let monitor = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let Some(work) = work_area(monitor) else {
            return;
        };
        if MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) != monitor {
            // There first, so the window has that monitor's scale when it's measured.
            let _ = SetWindowPos(
                hwnd,
                None,
                work.left,
                work.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let (w, h) = (
            (size.0 * scale).round() as i32,
            (size.1 * scale).round() as i32,
        );
        let gap = (24.0 * scale) as i32;
        let (left, top) = at.unwrap_or((work.right - w - gap, work.top + gap));
        let r = fit_rect(
            RECT {
                left,
                top,
                right: left + w,
                bottom: top + h,
            },
            work,
            0,
            true,
        );
        let show = if focus {
            SWP_SHOWWINDOW
        } else {
            Default::default()
        };
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE | SWP_FRAMECHANGED | show,
        );
    }
    if focus {
        bring_to_front(hwnd);
    }
}

/// Shows the Ghost over everything at its size (px at 100%), without taking the keyboard: at
/// `at`, or in the middle of the mouse's display. `through` lets clicks reach what's under it.
/// Call it outside a GPUI update, like [`show_capture_on_cursor_monitor`].
pub fn place_ghost(raw_hwnd: isize, at: Option<(i32, i32)>, size: (f32, f32), through: bool) {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, LWA_ALPHA, SWP_FRAMECHANGED, SetLayeredWindowAttributes, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TRANSPARENT, WS_POPUP,
    };
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Styling, placing and showing our own window on a monitor Windows names.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let passes = (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize;
        let quiet = ex | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) as isize;
        let new = match through {
            true => quiet | passes,
            false => quiet & !passes,
        };
        if new != ex {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new);
            // No frame of any kind: the window is what's drawn in it.
            SetWindowLongPtrW(hwnd, GWL_STYLE, WS_POPUP.0 as isize);
            if through {
                // A layered window isn't drawn before it's told how solid it is.
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            }
        }
        let at = corner_of(raw_hwnd).or(at);
        let mut p = POINT::default();
        match at {
            Some((x, y)) => p = POINT { x, y },
            None => {
                let _ = GetCursorPos(&mut p);
            }
        }
        let monitor = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let Some(work) = work_area(monitor) else {
            return;
        };
        if MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) != monitor {
            // There first, so the window has that monitor's scale when it's measured.
            let _ = SetWindowPos(
                hwnd,
                None,
                work.left,
                work.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let (w, h) = (
            (size.0 * scale).round() as i32,
            (size.1 * scale).round() as i32,
        );
        let (left, top) = at.unwrap_or((
            (work.left + work.right - w) / 2,
            (work.top + work.bottom - h) / 2,
        ));
        let place = RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        };
        let r = fit_rect(place, work, 0, true);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
        );
    }
}

/// The size of the display's free part a window of ours is on, or the mouse, in px at 100%.
pub fn room_on_display(raw_hwnd: Option<isize>) -> (f32, f32) {
    // SAFETY: Read-only queries into values of our own.
    unsafe {
        let monitor = match raw_hwnd.filter(|h| corner_of(*h).is_some()) {
            Some(h) => MonitorFromWindow(HWND(h as *mut _), MONITOR_DEFAULTTONEAREST),
            None => {
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST)
            }
        };
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        let k = x.max(96) as f32 / 96.0;
        work_area(monitor).map_or((1920.0, 1040.0), |w| {
            ((w.right - w.left) as f32 / k, (w.bottom - w.top) as f32 / k)
        })
    }
}

/// Runs one of Windows' own tools as administrator and waits for it. Windows asks you first;
/// `false` when you said no. It can wait as long as you do, so call it in the background.
pub fn run_as_admin(program: &str, told: &str) -> Result<bool, String> {
    // SAFETY: only reads what our own process may do.
    if unsafe { windows::Win32::UI::Shell::IsUserAnAdmin() }.as_bool() {
        return run_as_we_are(program, told);
    }
    // Two questions from Windows at once is one too many.
    static ASKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ASKING.lock();
    ask_and_run(program, told)
}

/// Inline may do everything already, as on a PC with Windows' questions off, so the tool is
/// started plainly. Going through the shell all the same could hang for a quarter of a minute.
fn run_as_we_are(program: &str, told: &str) -> Result<bool, String> {
    use std::os::windows::process::CommandExt;
    const LONGEST: std::time::Duration = std::time::Duration::from_secs(10);
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let failed = |e: std::io::Error| format!("Windows couldn't do that: {e}");
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let mut child = std::process::Command::new(format!("{root}\\System32\\{program}"))
        .raw_arg(told)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(failed)?;
    let since = std::time::Instant::now();
    loop {
        match child.try_wait().map_err(failed)? {
            Some(code) if code.success() => return Ok(true),
            Some(_) => return Err("Windows didn't change it.".into()),
            None if since.elapsed() > LONGEST => {
                let _ = child.kill();
                return Err("Windows took too long, so it's as it was.".into());
            }
            None => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
    }
}

#[cfg(test)]
#[test]
fn a_tool_says_whether_it_worked() {
    let at = std::time::Instant::now();
    assert_eq!(run_as_we_are("reg.exe", "query HKCU\\Software"), Ok(true));
    assert!(run_as_we_are("reg.exe", "query \"HKCU\\Software\\Not there\"").is_err());
    assert!(run_as_we_are("no-such-tool.exe", "").is_err());
    assert!(at.elapsed().as_secs() < 10);
}

fn ask_and_run(program: &str, told: &str) -> Result<bool, String> {
    use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED};
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows::Win32::UI::Shell::SEE_MASK_NOCLOSEPROCESS;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    const LONGEST_MS: u32 = 20_000;
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let file = windows::core::HSTRING::from(format!("{root}\\System32\\{program}"));
    let told = windows::core::HSTRING::from(told);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        // This thread has no message loop, so the shell has to finish before it returns.
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpVerb: windows::core::w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(told.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: COM is set up for this thread, as the shell asks, and taken down after. The strings
    // outlive the call. The handle Windows gives is ours and closed here.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let ran = ShellExecuteExW(&mut info);
        if com.is_ok() {
            CoUninitialize();
        }
        if let Err(e) = ran {
            if e.code() == ERROR_CANCELLED.to_hresult() {
                return Ok(false);
            }
            return Err(format!("Windows couldn't do that: {}", e.message()));
        }
        if info.hProcess.is_invalid() {
            return Ok(true);
        }
        WaitForSingleObject(info.hProcess, LONGEST_MS);
        let mut code = 0;
        let read = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        match (read, code) {
            (Ok(()), 0) => Ok(true),
            _ => Err("Windows didn't change it.".into()),
        }
    }
}

/// Opens Windows' own list of startup apps, in its Settings.
pub fn open_startup_settings() -> Result<(), String> {
    match shell_open("ms-settings:startupapps") {
        true => Ok(()),
        false => Err("Windows couldn't open its Settings.".into()),
    }
}

/// Where a window of ours stands, while it's showing.
pub fn corner_of(raw_hwnd: isize) -> Option<(i32, i32)> {
    let hwnd = HWND(raw_hwnd as *mut _);
    let mut r = RECT::default();
    // SAFETY: Read-only queries of our own window into a value of our own.
    unsafe {
        (IsWindowVisible(hwnd).as_bool() && GetWindowRect(hwnd, &mut r).is_ok())
            .then_some((r.left, r.top))
    }
}

/// Lets the mouse, just pressed on it, move a window of ours, as a title bar does. Windows
/// runs the move after this returns.
pub fn drag_window(raw_hwnd: isize) {
    use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows::Win32::UI::WindowsAndMessaging::WM_SYSCOMMAND;
    /// SC_MOVE, started from the caption.
    const MOVE: usize = 0xF012;
    // SAFETY: Ending our own mouse capture and posting to our own window.
    unsafe {
        let _ = ReleaseCapture();
        let _ = PostMessageW(
            Some(HWND(raw_hwnd as *mut _)),
            WM_SYSCOMMAND,
            WPARAM(MOVE),
            LPARAM(0),
        );
    }
}

/// Whether the mouse is over a window of ours, however it got there or left.
pub fn mouse_over(raw_hwnd: isize) -> bool {
    let (mut p, mut r) = (POINT::default(), RECT::default());
    // SAFETY: Read-only queries into values of our own.
    unsafe {
        GetCursorPos(&mut p).is_ok()
            && GetWindowRect(HWND(raw_hwnd as *mut _), &mut r).is_ok()
            && (r.left..r.right).contains(&p.x)
            && (r.top..r.bottom).contains(&p.y)
    }
}

/// Opens Windows' own snip overlay (`ms-screenclip:`), which copies the snip to the clipboard.
pub fn launch_screenclip() -> Result<(), String> {
    if !shell_open("ms-screenclip:") {
        Err("Windows couldn't open the snip tool.".into())
    } else {
        Ok(())
    }
}

/// Whether the window in front belongs to Inline (the main window or Quick capture).
pub fn foreground_is_ours() -> bool {
    // SAFETY: Read-only query of the foreground window's process id.
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        pid == std::process::id()
    }
}

/// A moment in local time: year, month, day, hour, minute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
}

/// A Unix time (seconds, UTC) in this PC's time zone, daylight saving included. Files keep
/// UTC; only the app shows local time.
pub fn local_time(unix_secs: u64) -> Option<LocalTime> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    // FILETIME counts 100 ns steps from 1601-01-01.
    let ticks = unix_secs
        .checked_add(11_644_473_600)?
        .checked_mul(10_000_000)?;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: both calls only read and write the local structs passed by pointer; None asks
    // for the PC's current time zone.
    unsafe {
        FileTimeToSystemTime(&ft, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
    }
    Some(LocalTime {
        year: local.wYear,
        month: local.wMonth,
        day: local.wDay,
        hour: local.wHour,
        minute: local.wMinute,
    })
}

/// Voice memos: Windows' own sound APIs, so no audio crate.
pub mod sound {
    use std::path::Path;

    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
    use windows::Win32::Media::Multimedia::mciSendStringW;
    use windows::core::HSTRING;

    /// Plays a WAV file in the background; a new call or [`stop`] ends the one before.
    pub fn play(path: &Path) -> Result<(), String> {
        let wide = HSTRING::from(path.as_os_str());
        // SAFETY: a NUL-terminated wide path that lives through the call; SND_ASYNC copies
        // what it needs before returning.
        let ok = unsafe { PlaySoundW(&wide, None, SND_FILENAME | SND_ASYNC | SND_NODEFAULT) };
        if ok.as_bool() {
            Ok(())
        } else {
            Err("Windows couldn't play that memo. Only WAV memos play in Inline.".into())
        }
    }

    pub fn stop() {
        // SAFETY: a null sound stops whatever PlaySound is playing.
        unsafe {
            let _ = PlaySoundW(windows::core::PCWSTR::null(), None, SND_ASYNC);
        }
    }

    fn mci(command: &str) -> Result<(), String> {
        let wide = HSTRING::from(command);
        // SAFETY: a NUL-terminated wide command string; no return buffer or window.
        let err = unsafe { mciSendStringW(&wide, None, None) };
        if err == 0 {
            Ok(())
        } else {
            Err(format!("Windows couldn't record (MCI error {err})."))
        }
    }

    /// Starts recording from the default microphone.
    pub fn record_start() -> Result<(), String> {
        let _ = mci("close inline_memo");
        mci("open new type waveaudio alias inline_memo")?;
        let _ = mci(
            "set inline_memo bitspersample 16 channels 1 samplespersec 22050 bytespersec 44100 alignment 2",
        );
        if let Err(e) = mci("record inline_memo") {
            let _ = mci("close inline_memo");
            return Err(e);
        }
        Ok(())
    }

    /// Stops recording and saves it as a WAV file at `to`.
    pub fn record_stop(to: &Path) -> Result<(), String> {
        let _ = mci("stop inline_memo");
        let saved = mci(&format!("save inline_memo \"{}\"", to.display()));
        let _ = mci("close inline_memo");
        saved
    }
}

/// Where in Inline's own program this is called from, nearest first, as places in the file.
/// They mean the same on every PC, so with the .pdb of that version they name the
/// functions, which the program itself doesn't carry.
pub fn places_in_code() -> String {
    use windows::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    let mut frames = [std::ptr::null_mut(); 62];
    // SAFETY: a buffer of the size given, and this program's own handle.
    let (n, base) = unsafe {
        (
            RtlCaptureStackBackTrace(0, &mut frames, None),
            GetModuleHandleW(None).map_or(0, |m| m.0 as usize),
        )
    };
    // Other modules (Windows' own) are far away. Inline's program is well under 1 GB.
    frames[..usize::from(n)]
        .iter()
        .filter_map(|f| (*f as usize).checked_sub(base).filter(|o| *o < 1 << 30))
        .map(|o| format!("{o:x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Says a problem that stops Inline before it has a window. The app has no console, so
/// it's written to stderr (a test or a pipe reads it) and, unless off-screen, shown in a box.
pub fn say_problem(text: &str, offscreen: bool) {
    eprintln!("{text}");
    if offscreen {
        return;
    }
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK, MessageBoxW};
    use windows::core::PCWSTR;
    let wide = |s: &str| -> Vec<u16> { OsStr::new(s).encode_wide().chain(Some(0)).collect() };
    let (text, title) = (wide(text), wide("Inline"));
    // SAFETY: both strings are NUL-terminated and live across the call.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONWARNING,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{RECT, fit_rect};

    fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
        RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }

    #[test]
    fn setup_looks_for_the_same_mark() {
        // SAFETY: A constant, NUL-terminated string.
        let mark = unsafe { super::MAIN_MARK.to_string() }.unwrap();
        assert_eq!(mark, inline_core::install::MAIN_MARK);
    }

    #[test]
    fn a_window_bigger_than_the_screen_is_made_to_fit() {
        // 1280x800 at 150% on a 1920x1080 laptop with a taskbar: its top was at -64.
        let work = rect(0, 0, 1920, 1032);
        let got = fit_rect(rect(-12, -64, 1944, 1213), work, 12, true);
        assert_eq!(got, rect(-12, 0, 1944, 1044));
        // One that fits stays as it is.
        let fine = rect(300, 100, 1296, 809);
        assert_eq!(fit_rect(fine, work, 8, true), fine);
    }

    #[test]
    fn a_window_left_where_a_monitor_was_comes_back() {
        let work = rect(0, 0, 1920, 1032);
        let got = fit_rect(rect(2500, 200, 1296, 809), work, 8, false);
        assert!(got.left < 1920 && got.top == 200, "{got:?}");
        assert!(fit_rect(rect(100, -500, 800, 600), work, 8, false).top == 0);
        // Half over the edge, as somebody may leave it, is fine.
        let half = rect(1400, 300, 1296, 809);
        assert_eq!(fit_rect(half, work, 8, false), half);
    }

    /// `cargo test -p inline-app -- --ignored a_file_goes_to_the_recycle_bin`.
    #[test]
    #[ignore = "leaves a file in the real Recycle Bin"]
    fn a_file_goes_to_the_recycle_bin() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("inline recycle test.mp4");
        std::fs::write(&file, "a test").unwrap();
        super::recycle(&file).unwrap();
        assert!(!file.exists() && super::recycle(&file).is_err());
    }

    #[test]
    fn opening_a_missing_file_says_no_without_a_windows_box() {
        let missing = std::env::temp_dir().join("inline-shell-open-test-missing.xyz");
        assert!(!super::shell_open(&missing.to_string_lossy()));
    }
}
