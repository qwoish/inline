//! Inline's own icon, light or dark (Settings › Appearance), wherever Windows shows it: the
//! taskbar, the tray, notifications, and Inline's entry in Start and on the taskbar.
//!
//! Both are in the program (assets/icon_build.rs). Its file always shows the light one, since
//! that can't change without rewriting the program.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, IPersistFile, STGM_READWRITE,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    IShellLinkW, SHCNE_UPDATEITEM, SHCNF_PATHW, SHChangeNotify, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GCLP_HICON, GCLP_HICONSM, GetSystemMetrics, ICON_BIG, ICON_SMALL,
    IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, SM_CXICON, SM_CXSMICON, SendMessageW,
    SetClassLongPtrW, WM_SETICON,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR};

use crate::hotkey_tray::HotkeyTrayHandle;

static DARK: AtomicBool = AtomicBool::new(false);

const LIGHT_PNG: &[u8] = include_bytes!("../../../assets/inline-128.png");
const DARK_PNG: &[u8] = include_bytes!("../../../assets/inline-dark-128.png");

pub fn choose(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

pub fn dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

/// The chosen one's number in the program.
pub fn resource() -> u16 {
    if dark() { 2 } else { 1 }
}

pub fn png(dark: bool) -> &'static [u8] {
    if dark { DARK_PNG } else { LIGHT_PNG }
}

/// One of them to show in Inline.
pub fn picture(dark: bool) -> Arc<gpui::Image> {
    static BOTH: LazyLock<[Arc<gpui::Image>; 2]> = LazyLock::new(|| {
        [LIGHT_PNG, DARK_PNG].map(|png| {
            Arc::new(gpui::Image::from_bytes(
                gpui::ImageFormat::Png,
                png.to_vec(),
            ))
        })
    });
    BOTH[usize::from(dark)].clone()
}

/// The first window is there. Its own icon is the light one, so only the dark one needs work.
/// Setup writes a new entry in Start with each version, which is put right here too.
pub fn start(raw_hwnd: isize) {
    if dark() {
        wear(raw_hwnd);
        std::thread::spawn(|| point_shortcuts(true));
    }
}

/// Picked in Settings: everything that shows it follows at once.
pub fn change(dark: bool, tray: Option<&HotkeyTrayHandle>) {
    choose(dark);
    wear_everywhere();
    if let Some(t) = tray.filter(|t| t.in_tray) {
        t.show_icon();
        crate::notices::wear_icon();
    }
    std::thread::spawn(move || point_shortcuts(dark));
}

/// The chosen icon at the two sizes a window has. They stay for as long as Inline runs, as
/// windows go on using them.
fn handles() -> Option<[isize; 2]> {
    static LIGHT: LazyLock<Option<[isize; 2]>> = LazyLock::new(|| load(1));
    static DARK: LazyLock<Option<[isize; 2]>> = LazyLock::new(|| load(2));
    if dark() { *DARK } else { *LIGHT }
}

fn load(resource: u16) -> Option<[isize; 2]> {
    // SAFETY: reads two sizes, and an icon from our own program by its number, which is how a
    // resource without a name is asked for. The handles are never destroyed.
    unsafe {
        let program = HINSTANCE(GetModuleHandleW(None).ok()?.0);
        let mut out = [0; 2];
        for (to, size) in out.iter_mut().zip([SM_CXICON, SM_CXSMICON]) {
            let px = GetSystemMetrics(size);
            let name = PCWSTR(resource as usize as *const u16);
            let icon = LoadImageW(Some(program), name, IMAGE_ICON, px, px, LR_DEFAULTCOLOR).ok()?;
            *to = icon.0 as isize;
        }
        Some(out)
    }
}

/// This window shows the chosen icon, and so does every window Inline opens after it.
fn wear(raw_hwnd: isize) {
    let Some([big, small]) = handles() else {
        return;
    };
    let hwnd = HWND(raw_hwnd as *mut _);
    // SAFETY: our own window, on its own thread, given icons that live as long as Inline.
    unsafe {
        SetClassLongPtrW(hwnd, GCLP_HICON, big);
        SetClassLongPtrW(hwnd, GCLP_HICONSM, small);
        for (which, icon) in [(ICON_BIG, big), (ICON_SMALL, small)] {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(which as usize)),
                Some(LPARAM(icon)),
            );
        }
    }
}

fn wear_everywhere() {
    unsafe extern "system" fn each(hwnd: HWND, _: LPARAM) -> BOOL {
        let mut name = [0u16; 32];
        // SAFETY: reads the class name of a window of our own thread into our own buffer.
        let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(hwnd, &mut name) };
        if String::from_utf16_lossy(&name[..n.max(0) as usize]).starts_with("Zed::Window") {
            wear(hwnd.0 as isize);
        }
        true.into()
    }
    // SAFETY: goes over this thread's windows, which are all Inline's, with a callback that
    // keeps nothing.
    unsafe {
        let me = windows::Win32::System::Threading::GetCurrentThreadId();
        let _ = EnumThreadWindows(me, Some(each), LPARAM(0));
    }
}

/// Inline in Start, and on the taskbar when it was pinned there.
fn shortcuts() -> Vec<PathBuf> {
    let Some(roaming) = std::env::var_os("APPDATA").map(PathBuf::from) else {
        return Vec::new();
    };
    [
        r"Microsoft\Windows\Start Menu\Programs",
        r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar",
    ]
    .map(|dir| roaming.join(dir).join(inline_core::install::SHORTCUT))
    .into_iter()
    .filter(|lnk| lnk.is_file())
    .collect()
}

/// The shortcuts that open this very Inline show its chosen icon. One that opens something
/// else, such as an installed Inline while a test runs, is left alone.
fn point_shortcuts(dark: bool) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    for lnk in shortcuts() {
        // One that can't be changed keeps the icon it has.
        let _ = point(&lnk, &exe, i32::from(dark));
    }
}

fn point(lnk: &Path, exe: &Path, index: i32) -> windows::core::Result<bool> {
    // SAFETY: COM on this thread, taken down again after everything made with it. The link is
    // read, changed and saved through the windows crate's reference-counted interfaces, and
    // the buffers are our own.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let done = (|| {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let file: IPersistFile = link.cast()?;
            let path = HSTRING::from(lnk.as_os_str());
            file.Load(&path, STGM_READWRITE)?;
            let mut buf = [0u16; 1024];
            link.GetPath(&mut buf, std::ptr::null_mut(), 0)?;
            let opens = PathBuf::from(PCWSTR(buf.as_ptr()).to_string().unwrap_or_default());
            let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
                (Ok(a), Ok(b)) => a == b,
                _ => false,
            };
            let mut now = 0;
            link.GetIconLocation(&mut buf, &mut now)?;
            if !same(&opens, exe) || now == index {
                return Ok(false);
            }
            link.SetIconLocation(&HSTRING::from(exe.as_os_str()), index)?;
            file.Save(&path, true)?;
            SHChangeNotify(
                SHCNE_UPDATEITEM,
                SHCNF_PATHW,
                Some(path.as_ptr().cast()),
                None,
            );
            Ok(true)
        })();
        if com.is_ok() {
            CoUninitialize();
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_follows_only_the_inline_it_opens() {
        let dir = tempfile::tempdir().unwrap();
        let (exe, other) = (dir.path().join("inline-app.exe"), dir.path().join("x.exe"));
        std::fs::write(&exe, "a").unwrap();
        std::fs::write(&other, "b").unwrap();
        let lnk = dir.path().join("Inline.lnk");
        // SAFETY: as in `point`.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(&HSTRING::from(exe.as_os_str())).unwrap();
            let file: IPersistFile = link.cast().unwrap();
            file.Save(&HSTRING::from(lnk.as_os_str()), true).unwrap();
        }
        assert!(!point(&lnk, &other, 1).unwrap(), "it opens another program");
        assert!(point(&lnk, &exe, 1).unwrap());
        assert!(!point(&lnk, &exe, 1).unwrap(), "it's there already");
        assert!(point(&lnk, &exe, 0).unwrap());
    }

    #[test]
    fn both_pictures_are_pictures() {
        for dark in [false, true] {
            assert!(png(dark).starts_with(&[0x89, b'P', b'N', b'G']));
        }
        assert_ne!(png(false), png(true));
    }
}
