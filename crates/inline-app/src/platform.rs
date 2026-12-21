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
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_CLOAK, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, RDW_INTERNALPAINT,
    RedrawWindow,
};
use windows::Win32::System::DataExchange::{
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, RegisterClipboardFormatW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_SZ, RegCloseKey, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, CreateMutexW, GetCurrentThreadId, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU,
    VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SNAPSHOT,
};
use windows::Win32::UI::Shell::{
    DefSubclassProc, RemoveWindowSubclass, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
    SHELLEXECUTEINFOW, SetWindowSubclass, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, FindWindowW, GWL_EXSTYLE, GetCursorPos, GetForegroundWindow,
    GetWindowLongPtrW, GetWindowThreadProcessId, HWND_BOTTOM, HWND_TOPMOST, IsIconic,
    IsWindowVisible, SPI_GETCLIENTAREAANIMATION, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SWP_SHOWWINDOW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, SystemParametersInfoW, WM_CHAR, WM_DEADCHAR,
    WM_KEYDOWN, WM_KEYUP, WM_SYSCHAR, WM_SYSDEADCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP, WS_EX_APPWINDOW,
    WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PCWSTR, PWSTR, w};

use crate::hotkey_tray::AppEvent;
use crate::keys::Mods;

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

/// Toggles the main Inline window for the global hotkey:
/// - If visible, not minimized, and currently the foreground window: hides it to the tray.
/// - Otherwise (hidden, minimized, or behind other windows): shows and focuses it.
///
/// Returns `true` when shown, `false` when hidden.
pub fn toggle_main_window(raw_hwnd: isize) -> bool {
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Read-only Win32 visibility/focus queries on our own window HWND.
    let in_front = unsafe {
        IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
            && GetForegroundWindow() == hwnd
    };
    if in_front {
        hide_window(raw_hwnd);
        false
    } else {
        show_and_focus_window(raw_hwnd);
        true
    }
}

/// Hides a window without destroying its DirectX swapchain (for instant Capture toggle).
pub fn hide_window(raw_hwnd: isize) {
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Hiding our own pre-warmed GPUI window HWND.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// Positions a topmost Capture window centred horizontally at 28% from the top of the monitor
/// currently under the mouse cursor, clamping inside the monitor work area.
pub fn show_capture_on_cursor_monitor(raw_hwnd: isize, width_px: i32, height_px: i32) {
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: Querying cursor position and monitor work area to position our own topmost popup.
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (x, y) = if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let work = info.rcWork;
            let mw = (work.right - work.left).max(width_px);
            let mh = (work.bottom - work.top).max(height_px);
            let cx = work.left + (mw - width_px) / 2;
            let cy = work.top + ((mh as f32) * 0.28) as i32;
            let max_y = (work.bottom - height_px).max(work.top);
            (cx.max(work.left), cy.clamp(work.top, max_y))
        } else {
            (200, 140)
        };
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            width_px,
            height_px,
            SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    bring_to_front(hwnd);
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
    /// (and brings the existing Inline window to the foreground).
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
                let title = wide("Inline");
                if let Ok(existing) = FindWindowW(None, PCWSTR(title.as_ptr()))
                    && !existing.0.is_null()
                {
                    show_and_focus_window(existing.0 as isize);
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
    let mut arg = std::ffi::OsString::from("/select,");
    arg.push(file.as_os_str());
    Command::new("explorer.exe")
        .arg(arg)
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
    #[test]
    fn opening_a_missing_file_says_no_without_a_windows_box() {
        let missing = std::env::temp_dir().join("inline-shell-open-test-missing.xyz");
        assert!(!super::shell_open(&missing.to_string_lossy()));
    }
}
