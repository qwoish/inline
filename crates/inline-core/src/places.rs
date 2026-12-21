//! Where Inline keeps things. Installed, as always: the vault in
//! `%USERPROFILE%\Inline`, settings in `%APPDATA%\Inline`, caches in `%LOCALAPPDATA%\Inline`.
//! Portable, when a file called `portable` sits beside the program: everything beside it, in
//! `data\` and `vault\`, so a copy on a stick carries its own. The `INLINE_*` variables still
//! win, for tests.

use std::path::{Path, PathBuf};

/// The file beside `Inline.exe` and `inl.exe` that makes a copy portable.
pub const PORTABLE_MARKER: &str = "portable";

/// The folder of a portable copy, for a program at `exe`: its own folder, if `portable` is
/// there.
pub fn portable_root_for(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    dir.join(PORTABLE_MARKER)
        .is_file()
        .then(|| crate::util::absolute(dir))
}

/// The folder of this portable copy, if this program is one.
pub fn portable_root() -> Option<PathBuf> {
    portable_root_for(&std::env::current_exe().ok()?)
}

/// Where a portable copy keeps settings, themes and caches.
pub fn portable_data(root: &Path) -> PathBuf {
    root.join("data")
}

/// Where a portable copy keeps its vault, unless one was picked.
pub fn portable_vault(root: &Path) -> PathBuf {
    root.join("vault")
}

fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// `%USERPROFILE%`, else `HOME`, else here.
pub fn home() -> PathBuf {
    var("USERPROFILE")
        .or_else(|| var("HOME"))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The folder for settings and themes: `INLINE_SETTINGS`'s folder is the app's to say, so
/// this is the default: a portable copy's `data`, else `%APPDATA%\Inline`.
pub fn settings_dir() -> PathBuf {
    if let Some(root) = portable_root() {
        return portable_data(&root);
    }
    var("APPDATA").unwrap_or_else(home).join("Inline")
}

/// The folder for caches, safe to delete: `INLINE_CACHE`, else a portable copy's
/// `data\cache`, else `%LOCALAPPDATA%\Inline`.
pub fn cache_dir() -> PathBuf {
    if let Some(v) = var("INLINE_CACHE") {
        return v;
    }
    if let Some(root) = portable_root() {
        return portable_data(&root).join("cache");
    }
    match var("LOCALAPPDATA") {
        Some(base) => base.join("Inline"),
        None => std::env::temp_dir().join("Inline"),
    }
}

/// The vault: `INLINE_VAULT`, else the one picked in the app's `settings.toml` (`vault`),
/// else a portable copy's `vault`, else `%USERPROFILE%\Inline`. `inl`, the MCP server and the
/// app all ask here, so they never end up on different vaults.
pub fn default_vault() -> PathBuf {
    if let Some(v) = var("INLINE_VAULT") {
        return v;
    }
    if let Some(v) = picked_vault() {
        return v;
    }
    if let Some(root) = portable_root() {
        return portable_vault(&root);
    }
    home().join("Inline")
}

/// The settings file: `INLINE_SETTINGS`, else `settings.toml` in [`settings_dir`].
pub fn settings_file() -> PathBuf {
    var("INLINE_SETTINGS").unwrap_or_else(|| settings_dir().join("settings.toml"))
}

/// The `vault` line in the settings file, if there is one.
fn picked_vault() -> Option<PathBuf> {
    picked_vault_in(&std::fs::read_to_string(settings_file()).ok()?)
}

fn picked_vault_in(text: &str) -> Option<PathBuf> {
    let table: toml::Table = text.parse().ok()?;
    table
        .get("vault")?
        .as_str()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vault_picked_in_settings_is_the_vault_for_everyone() {
        assert_eq!(
            picked_vault_in("hotkey = \"F9\"\nvault = 'C:\\Notes vault'\n"),
            Some(PathBuf::from(r"C:\Notes vault"))
        );
        assert_eq!(picked_vault_in("vault = \"  \""), None);
        assert_eq!(picked_vault_in("not toml ["), None);
    }

    #[test]
    fn a_copy_is_portable_only_with_the_file_beside_it() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("Inline.exe");
        std::fs::write(&exe, b"").unwrap();
        assert_eq!(portable_root_for(&exe), None);
        std::fs::write(tmp.path().join(PORTABLE_MARKER), b"").unwrap();
        let root = portable_root_for(&exe).unwrap();
        assert_eq!(portable_data(&root), root.join("data"));
        assert_eq!(portable_vault(&root), root.join("vault"));
        // A folder called portable doesn't count.
        let other = tempfile::tempdir().unwrap();
        std::fs::create_dir(other.path().join(PORTABLE_MARKER)).unwrap();
        assert_eq!(portable_root_for(&other.path().join("inl.exe")), None);
    }
}
