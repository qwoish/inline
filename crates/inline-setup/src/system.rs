//! What Setup changes in Windows itself: the user's PATH, the Installed apps entry and the
//! Start menu shortcut, plus asking and telling.

use std::path::{Path, PathBuf};
use std::time::Duration;

use inline_core::install::{ASK_QUIT, MAIN_MARK, System, UninstallEntry, starts_app};
use inline_core::{Error, Result};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, HWND, LPARAM, WIN32_ERROR, WPARAM,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_EXPAND_SZ,
    REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW,
    RegDeleteValueW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    IShellLinkW, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetPropW, GetWindowThreadProcessId, HWND_BROADCAST, MB_ICONERROR,
    MB_ICONINFORMATION, MB_OK, MessageBoxW, PostMessageW, RegisterWindowMessageW, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR};

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Inline";
/// What Inline told Windows about its notifications (inline-app's notices.rs).
const NOTICES_KEY: &str = r"Software\Classes\AppUserModelId\Inline.App";
const ENV_KEY: &str = "Environment";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub struct WinSystem {
    /// Tests: everything under this key instead, and no broadcast.
    root: Option<String>,
}

impl WinSystem {
    pub fn new() -> Self {
        WinSystem {
            root: std::env::var("INLINE_SETUP_REG_ROOT")
                .ok()
                .filter(|r| !r.trim().is_empty()),
        }
    }

    fn env_key(&self) -> String {
        match &self.root {
            Some(r) => format!(r"{r}\Environment"),
            None => ENV_KEY.into(),
        }
    }

    fn run_key(&self) -> String {
        match &self.root {
            Some(r) => format!(r"{r}\Run"),
            None => RUN_KEY.into(),
        }
    }

    fn notices_key(&self) -> String {
        match &self.root {
            Some(r) => format!(r"{r}\Notices"),
            None => NOTICES_KEY.into(),
        }
    }

    fn uninstall_key(&self) -> String {
        match &self.root {
            Some(r) => format!(r"{r}\Uninstall\Inline"),
            None => UNINSTALL_KEY.into(),
        }
    }
}

/// A text value of a key this program opened. `None` if it isn't there.
fn read_string(key: HKEY, name: &str) -> std::result::Result<Option<String>, WIN32_ERROR> {
    let name = wide(name);
    let mut len = 0u32;
    // SAFETY: asks only for the size first.
    let rc =
        unsafe { RegQueryValueExW(key, PCWSTR(name.as_ptr()), None, None, None, Some(&mut len)) };
    if rc == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if rc.is_err() {
        return Err(rc);
    }
    let mut buf = vec![0u16; (len as usize).div_ceil(2) + 1];
    let mut bytes = (buf.len() * 2) as u32;
    // SAFETY: the buffer holds `bytes` bytes, as said.
    let rc = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if rc.is_err() {
        return Err(rc);
    }
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Ok(Some(String::from_utf16_lossy(&buf[..end])))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn reg_err(what: &str, code: WIN32_ERROR) -> Error {
    Error::Io(format!("Windows wouldn't {what} (error {}).", code.0))
}

/// Opens (making it if needed) a key under HKCU.
fn open_key(path: &str) -> Result<HKEY> {
    let mut key = HKEY::default();
    let name = wide(path);
    // SAFETY: a valid, NUL-ended key name and an out pointer to a key the caller closes.
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(name.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE,
            None,
            &mut key,
            None,
        )
    };
    if rc.is_err() {
        return Err(reg_err(&format!("open {path}"), rc));
    }
    Ok(key)
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a key this program opened, closed once.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn set_string(key: HKEY, name: &str, value: &str, kind: REG_VALUE_TYPE) -> Result<()> {
    let n = wide(name);
    let v = wide(value);
    // SAFETY: the value is the UTF-16 string's bytes, NUL included, as the registry wants.
    let bytes = unsafe { std::slice::from_raw_parts(v.as_ptr().cast::<u8>(), v.len() * 2) };
    // SAFETY: an open key and a NUL-ended value name.
    let rc = unsafe { RegSetValueExW(key, PCWSTR(n.as_ptr()), None, kind, Some(bytes)) };
    if rc.is_err() {
        return Err(reg_err(&format!("save {name}"), rc));
    }
    Ok(())
}

fn set_dword(key: HKEY, name: &str, value: u32) -> Result<()> {
    let n = wide(name);
    // SAFETY: an open key, a NUL-ended name and four bytes of value.
    let rc = unsafe {
        RegSetValueExW(
            key,
            PCWSTR(n.as_ptr()),
            None,
            REG_DWORD,
            Some(&value.to_le_bytes()),
        )
    };
    if rc.is_err() {
        return Err(reg_err(&format!("save {name}"), rc));
    }
    Ok(())
}

impl System for WinSystem {
    fn user_path(&self) -> Result<String> {
        let key = Key(open_key(&self.env_key())?);
        read_string(key.0, "Path")
            .map(Option::unwrap_or_default)
            .map_err(|rc| reg_err("read your PATH", rc))
    }

    fn set_user_path(&mut self, path: &str) -> Result<()> {
        let key = Key(open_key(&self.env_key())?);
        set_string(key.0, "Path", path, REG_EXPAND_SZ)?;
        if self.root.is_none() {
            // Tells Explorer, so terminals opened from now on find inl.
            let env = wide("Environment");
            // SAFETY: a broadcast with a NUL-ended string that outlives the call.
            unsafe {
                SendMessageTimeoutW(
                    HWND_BROADCAST,
                    WM_SETTINGCHANGE,
                    WPARAM(0),
                    LPARAM(env.as_ptr() as isize),
                    SMTO_ABORTIFHUNG,
                    5000,
                    None,
                );
            }
        }
        Ok(())
    }

    fn set_uninstall_entry(&mut self, e: &UninstallEntry) -> Result<()> {
        let key = Key(open_key(&self.uninstall_key())?);
        set_string(key.0, "DisplayName", &e.name, REG_SZ)?;
        set_string(key.0, "DisplayVersion", &e.version, REG_SZ)?;
        set_string(key.0, "Publisher", &e.publisher, REG_SZ)?;
        set_string(
            key.0,
            "InstallLocation",
            &e.location.to_string_lossy(),
            REG_SZ,
        )?;
        set_string(key.0, "UninstallString", &e.uninstall, REG_SZ)?;
        set_string(key.0, "DisplayIcon", &e.icon.to_string_lossy(), REG_SZ)?;
        set_dword(key.0, "EstimatedSize", e.size_kb)?;
        set_dword(key.0, "NoModify", 1)?;
        set_dword(key.0, "NoRepair", 1)?;
        Ok(())
    }

    fn remove_uninstall_entry(&mut self) -> Result<()> {
        let notices = wide(&self.notices_key());
        // SAFETY: a NUL-ended key name under HKCU. Left behind it does nothing, so a refusal
        // doesn't stop the uninstall.
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(notices.as_ptr())) };
        let name = wide(&self.uninstall_key());
        // SAFETY: a NUL-ended key name under HKCU.
        let rc = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(name.as_ptr())) };
        if rc.is_err() && rc != ERROR_FILE_NOT_FOUND {
            return Err(reg_err("remove Inline from Installed apps", rc));
        }
        Ok(())
    }

    fn forget_start_at_login(&mut self, app: &Path) -> Result<()> {
        let key = Key(open_key(&self.run_key())?);
        let command =
            read_string(key.0, "Inline").map_err(|rc| reg_err("read what starts at login", rc))?;
        if command.is_some_and(|c| starts_app(&c, app)) {
            let name = wide("Inline");
            // SAFETY: an open key and a NUL-ended value name.
            let rc = unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) };
            if rc.is_err() && rc != ERROR_FILE_NOT_FOUND {
                return Err(reg_err("stop Inline starting at login", rc));
            }
        }
        Ok(())
    }

    fn make_shortcut(&mut self, lnk: &Path, target: &Path) -> Result<()> {
        let fail = |e: windows::core::Error| {
            Error::Io(format!("Windows wouldn't make the Start menu entry: {e}"))
        };
        // SAFETY: COM on this thread, a shell link made and saved, all through the windows
        // crate's reference-counted interfaces.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(fail)?;
            link.SetPath(&HSTRING::from(target.as_os_str()))
                .map_err(fail)?;
            if let Some(dir) = target.parent() {
                link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))
                    .map_err(fail)?;
            }
            link.SetIconLocation(&HSTRING::from(target.as_os_str()), 0)
                .map_err(fail)?;
            link.SetDescription(&HSTRING::from("Inline"))
                .map_err(fail)?;
            let file: IPersistFile = link.cast().map_err(fail)?;
            file.Save(&HSTRING::from(lnk.as_os_str()), true)
                .map_err(fail)?;
            if self.root.is_none() {
                // Explorer keeps the icon of the Inline that was here before until it's told.
                SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
            }
        }
        Ok(())
    }
}

/// Tells the person something before Setup's window can (a wrong argument).
pub fn tell(text: &str, problem: bool) {
    let icon = if problem {
        MB_ICONERROR
    } else {
        MB_ICONINFORMATION
    };
    // SAFETY: as in `ask`.
    unsafe {
        MessageBoxW(
            None::<HWND>,
            &HSTRING::from(text),
            &HSTRING::from("Inline Setup"),
            MB_OK | icon,
        );
    }
}

/// Shows Setup's window cloaked, far off-screen and behind everything, for the test kit's
/// pictures, and keeps it painting. Nothing appears on the desktop. It's placed once the
/// window is made: GPUI misses a resize that comes while it's still making it.
pub fn show_offscreen(window: &gpui::Window, size: gpui::Size<gpui::Pixels>, cx: &mut gpui::App) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
    use windows::Win32::Graphics::Gdi::{RDW_INTERNALPAINT, RedrawWindow};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, HWND_BOTTOM, SWP_NOACTIVATE, SWP_SHOWWINDOW,
        SetWindowLongPtrW, SetWindowPos, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return;
    };
    let raw = h.hwnd.get();
    let scale = window.scale_factor();
    let (w, ht) = (
        (f32::from(size.width) * scale).round() as i32,
        (f32::from(size.height) * scale).round() as i32,
    );
    cx.spawn(async move |cx| {
        let cloak = BOOL(1);
        // SAFETY: styles, cloak and place of our own window; the attribute points at `cloak`.
        unsafe {
            let hwnd = HWND(raw as *mut _);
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
                w,
                ht,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            // SAFETY: asks our own window to paint again; nothing is passed.
            unsafe {
                let _ = RedrawWindow(Some(HWND(raw as *mut _)), None, None, RDW_INTERNALPAINT);
            }
        }
    })
    .detach();
}

/// The programs running from this file, or from what an install moved it aside to.
fn running(app: &Path) -> Vec<u32> {
    let same = |p: &Path| {
        p.parent() == app.parent()
            && p.file_stem().map(|s| s.to_ascii_lowercase())
                == app.file_stem().map(|s| s.to_ascii_lowercase())
    };
    let mut found = Vec::new();
    // SAFETY: a process list with its size set, walked as Windows documents, and handles
    // opened for reading a name only. Everything opened is closed.
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(list, &mut e).is_ok();
        while more {
            if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, e.th32ProcessID) {
                let mut buf = vec![0u16; 1024];
                let mut len = buf.len() as u32;
                if QueryFullProcessImageNameW(
                    h,
                    PROCESS_NAME_WIN32,
                    PWSTR(buf.as_mut_ptr()),
                    &mut len,
                )
                .is_ok()
                    && same(Path::new(&String::from_utf16_lossy(&buf[..len as usize])))
                {
                    found.push(e.th32ProcessID);
                }
                let _ = CloseHandle(h);
            }
            more = Process32NextW(list, &mut e).is_ok();
        }
        let _ = CloseHandle(list);
    }
    found
}

/// Asks the Inline that runs from this file to save what's open and quit, and waits for it.
/// False if one is still open: a version from before 0.11.1 can't be asked, and one with
/// writing it can't keep asks you first.
pub fn quit_running(app: &Path, limit: Duration) -> bool {
    unsafe extern "system" fn each(hwnd: HWND, pids: LPARAM) -> BOOL {
        // SAFETY: `pids` points to a list that outlives the walk; the rest reads a window
        // and leaves it a message.
        unsafe {
            let mark = wide(MAIN_MARK);
            let ask = wide(ASK_QUIT);
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if (*(pids.0 as *const Vec<u32>)).contains(&pid)
                && !GetPropW(hwnd, PCWSTR(mark.as_ptr())).is_invalid()
            {
                let msg = RegisterWindowMessageW(PCWSTR(ask.as_ptr()));
                let _ = PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(0));
            }
        }
        BOOL(1)
    }
    let pids = running(app);
    if pids.is_empty() {
        return true;
    }
    // SAFETY: the list outlives the walk.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&pids as *const Vec<u32> as isize));
    }
    let end = std::time::Instant::now() + limit;
    while !running(app).is_empty() {
        if std::time::Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

/// Waits up to `limit` for the program with id `pid` to quit.
pub fn wait_for(pid: u32, limit: Duration) {
    // SAFETY: a handle opened for waiting only, closed after.
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, limit.as_millis() as u32);
            let _ = CloseHandle(h);
        }
    }
}

/// Deletes these once this program has exited: Windows can't delete a running program. A
/// folder goes only if it's empty by then.
pub fn delete_after_exit(paths: &[PathBuf]) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // Every 5 seconds for up to 10 minutes: the uninstaller goes as soon as it exits, and a
    // program an AI tool still runs (`inl mcp`) goes once that stops.
    let mut each = String::new();
    let mut dir = None;
    for p in paths {
        let q = p.display();
        if p.is_dir() {
            each.push_str(&format!(" & rmdir \"{q}\" 2>nul"));
            dir = Some(q.to_string());
        } else {
            each.push_str(&format!(" & del /f /q \"{q}\" 2>nul"));
        }
    }
    let stop = dir
        .map(|d| format!(" & if not exist \"{d}\" exit"))
        .unwrap_or_default();
    let cmd = format!("for /l %i in (1,1,120) do (ping -n 6 127.0.0.1 >nul{each}{stop})");
    // Not in the folder it removes, and holding none of Setup's output handles. Null
    // handles of its own aren't enough: Windows hands a child every inheritable handle,
    // so whoever started Setup and reads its output (a pipe) would wait for this loop
    // too. Setup ends straight after, so its own handles stop being inheritable.
    {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::{
            HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation,
        };
        for raw in [
            std::io::stdin().as_raw_handle(),
            std::io::stdout().as_raw_handle(),
            std::io::stderr().as_raw_handle(),
        ] {
            if !raw.is_null() {
                // SAFETY: a handle of this process's own; only its inherit flag changes.
                let _ = unsafe {
                    SetHandleInformation(HANDLE(raw), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0))
                };
            }
        }
    }
    let _ = std::process::Command::new("cmd")
        .arg("/c")
        .raw_arg(&cmd)
        .current_dir(std::env::temp_dir())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}
