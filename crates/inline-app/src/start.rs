//! What can keep Inline from starting, said in Windows' own boxes because there's no window
//! yet: a program started from inside its zip, and a vault that can't be opened.

use std::path::{Path, PathBuf};

use inline_core::Vault;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONWARNING, MB_YESNO, MessageBoxW};
use windows::core::HSTRING;

use crate::platform;
use crate::settings::AppSettings;

/// Whether this program runs from inside a zip that was never unpacked. Windows would then
/// open the usual vault, not the portable one beside it.
pub fn in_a_zip() -> bool {
    std::env::current_exe()
        .is_ok_and(|exe| inline_core::unpacked_from_zip(&exe, &std::env::temp_dir()))
}

/// Opens the vault. If it can't be and it wasn't named on the command line, offers to use
/// another folder from now on. None: Inline can't start.
pub fn open_vault(
    root: &Path,
    settings_path: &Path,
    named: bool,
    offscreen: bool,
) -> Option<Vault> {
    let mut root = root.to_path_buf();
    loop {
        let e = match Vault::open(&root) {
            Ok(v) => return Some(v),
            Err(e) => e,
        };
        if named || offscreen {
            platform::say_problem(&format!("Inline couldn't open the vault: {e}"), offscreen);
            return None;
        }
        if !ask(&format!(
            "Inline couldn't open your vault in {}.\n\n{e}\n\nIf it's on a drive that isn't connected, choose No, connect the drive and start Inline again.\n\nUse another folder for the vault from now on?",
            root.display()
        )) {
            return None;
        }
        root = inline_core::vault_in(&pick_folder()?);
        let (mut settings, _) = AppSettings::load_reporting(settings_path);
        settings.vault = Some(root.to_string_lossy().into_owned());
        if let Err(e) = settings.save(settings_path) {
            platform::say_problem(&e, false);
            return None;
        }
    }
}

fn ask(text: &str) -> bool {
    // SAFETY: both strings outlive the call.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            &HSTRING::from("Inline"),
            MB_YESNO | MB_ICONWARNING,
        ) == IDYES
    }
}

/// Windows' own folder picker.
fn pick_folder() -> Option<PathBuf> {
    // SAFETY: COM on this thread, a dialog made and read through the windows crate's counted
    // interfaces, and the path it hands over freed once it's copied.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
            .ok()?;
        let _ = dialog.SetTitle(&HSTRING::from("Pick a folder for the vault"));
        dialog.Show(None).ok()?;
        let name = dialog
            .GetResult()
            .ok()?
            .GetDisplayName(SIGDN_FILESYSPATH)
            .ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const _));
        path.map(PathBuf::from)
    }
}
