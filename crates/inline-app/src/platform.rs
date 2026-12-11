//! Windows platform integration: system theme detection, Reduce motion, single instance,
//! start-at-login registry key, monitor-under-cursor positioning, and external editor launch.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::process::Command;

use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, POINT,
};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, RDW_INTERNALPAINT,
    RedrawWindow,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_SZ, RegCloseKey, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, CreateMutexW, GetCurrentThreadId, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, FindWindowW, GWL_EXSTYLE, GetCursorPos, GetForegroundWindow,
    GetWindowLongPtrW, GetWindowThreadProcessId, HWND_BOTTOM, HWND_TOPMOST, IsIconic,
    IsWindowVisible, SPI_GETCLIENTAREAANIMATION, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, SystemParametersInfoW, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PCWSTR, PWSTR};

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
        let _ = SetForegroundWindow(hwnd);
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

/// Opens a file with the user's default external editor.
pub fn open_in_external_editor(path: &Path) -> Result<(), String> {
    let op = wide("open");
    let file = wide(&path.to_string_lossy());
    // SAFETY: Standard ShellExecuteW "open" on a local vault file path.
    let res = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(file.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if (res.0 as isize) <= 32 {
        Err(format!(
            "Could not open {} in external editor.",
            path.display()
        ))
    } else {
        Ok(())
    }
}

/// Opens a folder in Windows Explorer.
pub fn reveal_in_explorer(folder: &Path) -> Result<(), String> {
    Command::new("explorer.exe")
        .arg(folder)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not open Explorer: {e}"))
}
