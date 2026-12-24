//! Tier 2 plugins: Rust crates built into Inline. The starter, and the list
//! of plugins compiled into the app, which `inl plugin build` keeps between markers in the
//! Inline source: `crates/inline-app/Cargo.toml` and `crates/inline-app/src/tier2.rs`.
//! The trait itself is in the `inline-ui` crate.

use std::fs;
use std::path::{Path, PathBuf};

use crate::plugins::{PLUGIN_FILE, PluginState};
use crate::{Error, Result, Vault};

const STARTER_MD: &str = include_str!("../starters/tier2/plugin.md");
const STARTER_CARGO: &str = include_str!("../starters/tier2/Cargo.toml");
const STARTER_LIB: &str = include_str!("../starters/tier2/src/lib.rs");

const BEGIN: &str = ">>> plugins built by `inl plugin build` (don't edit by hand)";
const END: &str = "<<< plugins built by `inl plugin build`";
const APP_CARGO: &str = "crates/inline-app/Cargo.toml";
const APP_LIST: &str = "crates/inline-app/src/tier2.rs";

/// The package name of a Tier 2 plugin's crate.
pub fn crate_name(id: &str) -> String {
    format!("inline-plugin-{id}")
}

fn forward(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// The Inline source folder: `INLINE_SOURCE`, else the folder it's run in, else the one this
/// `inl` was built from.
pub fn source_dir() -> Result<PathBuf> {
    let candidates = [
        std::env::var_os("INLINE_SOURCE")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from),
        std::env::current_dir().ok(),
        // A release was built on another PC.
        cfg!(debug_assertions).then(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")),
    ];
    for c in candidates.into_iter().flatten() {
        let c = crate::util::absolute(&c);
        if c.join(APP_CARGO).is_file() && c.join("crates/inline-ui/Cargo.toml").is_file() {
            return Ok(normalize(&c));
        }
    }
    Err(Error::NotFound(
        "Tier 2 plugins are built into Inline from its source, and I can't find it. Run this in Inline's source folder, or set INLINE_SOURCE to it.".into(),
    ))
}

/// `C:\a\b\..\..\c` → `C:\c`, without touching the disk.
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

pub(crate) fn starter_files(vault: &Vault, id: &str, name: &str) -> Result<Vec<(String, Vec<u8>)>> {
    let source = source_dir()?;
    let ui = source.join("crates").join("inline-ui");
    let rust_name = name.replace('\\', "\\\\").replace('"', "\\\"");
    let md = STARTER_MD
        .replace("__NAME__", &crate::plugins::yaml_line(name))
        .replace("__ID__", id);
    let fill = |s: &str| {
        s.replace("__NAME__", &rust_name)
            .replace("__ID__", id)
            .replace("__CRATE__", &crate_name(id))
            .replace("__UI__", &forward(&ui))
    };
    // A standalone `cargo check` builds into the plugin's cache, never into the vault.
    let target = vault.plugin_cache_dir(id).join("target");
    let config = format!(
        "# Builds of this crate on its own go to Inline's cache, not the vault.\n[build]\ntarget-dir = \"{}\"\n",
        forward(&target)
    );
    Ok(vec![
        (PLUGIN_FILE.into(), md.into_bytes()),
        ("Cargo.toml".into(), fill(STARTER_CARGO).into_bytes()),
        ("src/lib.rs".into(), fill(STARTER_LIB).into_bytes()),
        (".cargo/config.toml".into(), config.into_bytes()),
    ])
}

/// One Tier 2 plugin compiled into the app.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BuiltPlugin {
    pub id: String,
    pub folder: PathBuf,
}

/// The Tier 2 plugins the Inline source at `source` builds in now.
pub fn built_plugins(source: &Path) -> Result<Vec<BuiltPlugin>> {
    let text = fs::read_to_string(source.join(APP_CARGO)).map_err(|e| Error::io(APP_CARGO, e))?;
    let (_, inside, _) = split_markers(&text, APP_CARGO)?;
    let mut out = Vec::new();
    for line in inside.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some((name, rest)) = line.split_once('=') else {
            continue;
        };
        let Some(id) = name.trim().strip_prefix("inline-plugin-") else {
            continue;
        };
        let path = rest
            .split("path")
            .nth(1)
            .and_then(|r| r.split('"').nth(1))
            .unwrap_or_default();
        out.push(BuiltPlugin {
            id: id.to_string(),
            folder: PathBuf::from(path),
        });
    }
    Ok(out)
}

/// Text before, between and after the build markers.
fn split_markers<'a>(text: &'a str, file: &str) -> Result<(&'a str, &'a str, &'a str)> {
    let begin = text.find(BEGIN);
    let end = text.find(END);
    match (begin, end) {
        (Some(b), Some(e)) if b < e => {
            let after_begin = text[b..].find('\n').map_or(text.len(), |n| b + n + 1);
            let line_start = text[..e].rfind('\n').map_or(0, |n| n + 1);
            Ok((
                &text[..after_begin],
                &text[after_begin..line_start],
                &text[line_start..],
            ))
        }
        _ => Err(Error::Invalid(format!(
            "{file} has lost its plugin markers, so I won't edit it. Restore the two `inl plugin build` comment lines."
        ))),
    }
}

impl Vault {
    /// Works out the list of Tier 2 plugins to build: those built now, plus `add`, minus
    /// `remove`. Every plugin to add must be a Tier 2 plugin in this vault that passes the
    /// check.
    pub fn tier2_build_list(
        &self,
        source: &Path,
        add: &[String],
        remove: &[String],
    ) -> Result<Vec<BuiltPlugin>> {
        let mut list = built_plugins(source)?;
        for id in remove {
            if !list.iter().any(|b| &b.id == id) {
                return Err(Error::NotFound(format!("{id} isn't built into Inline.")));
            }
            list.retain(|b| &b.id != id);
        }
        for id in add {
            let p = self.plugin(id)?;
            if p.state != PluginState::Built {
                return Err(Error::Invalid(format!(
                    "{id} is a Tier 1 plugin: it needs no build. Keep it in the inbox instead."
                )));
            }
            if !p.problems.is_empty() {
                return Err(Error::Invalid(format!(
                    "{id} can't be built yet: {}",
                    p.problems.join(" ")
                )));
            }
            check_crate(&p.dir, id)?;
            let entry = BuiltPlugin {
                id: id.clone(),
                folder: crate::util::absolute(&p.dir),
            };
            match list.iter_mut().find(|b| &b.id == id) {
                Some(b) => *b = entry,
                None => list.push(entry),
            }
        }
        list.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(list)
    }
}

/// The crate is named as Inline expects and exports `registration`.
fn check_crate(dir: &Path, id: &str) -> Result<()> {
    let cargo = fs::read_to_string(dir.join("Cargo.toml"))
        .map_err(|e| Error::io(dir.join("Cargo.toml").display(), e))?;
    let value: toml::Table = toml::from_str(&cargo)
        .map_err(|e| Error::Invalid(format!("{id}'s Cargo.toml isn't valid TOML: {e}")))?;
    let name = value
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or_default();
    let want = crate_name(id);
    if name != want {
        return Err(Error::Invalid(format!(
            "{id}'s crate must be called {want} (its Cargo.toml says \"{name}\")."
        )));
    }
    let lib = fs::read_to_string(dir.join("src").join("lib.rs")).unwrap_or_default();
    if !lib.contains("pub fn registration()") {
        return Err(Error::Invalid(format!(
            "{id}'s src/lib.rs needs `pub fn registration() -> Registration`, which Inline calls to build it in."
        )));
    }
    Ok(())
}

/// Writes the list into the Inline source. Returns whether anything changed.
pub fn write_build_list(source: &Path, list: &[BuiltPlugin]) -> Result<bool> {
    let mut changed = false;
    let cargo_lines: String = list
        .iter()
        .map(|b| {
            format!(
                "{} = {{ path = \"{}\" }}\n",
                crate_name(&b.id),
                forward(&b.folder)
            )
        })
        .collect();
    let list_lines: String = list
        .iter()
        .map(|b| {
            format!(
                "    list.push({}::registration());\n",
                crate_name(&b.id).replace('-', "_")
            )
        })
        .collect();
    for (rel, lines) in [(APP_CARGO, cargo_lines), (APP_LIST, list_lines)] {
        let path = source.join(rel);
        let text = fs::read_to_string(&path).map_err(|e| Error::io(rel, e))?;
        let (before, inside, after) = split_markers(&text, rel)?;
        if inside != lines {
            let new = format!("{before}{lines}{after}");
            crate::util::atomic_write(&path, new.as_bytes())?;
            changed = true;
        }
    }
    Ok(changed)
}

/// How far `build_tier2` goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildMode {
    /// Compiles Inline with the plugins and starts each one headless, drawing its page once.
    /// The Inline source is left as it was.
    Check,
    /// Builds a release of Inline with the plugins. The list stays in the source, so the next
    /// install has them.
    Release,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct BuildReport {
    pub plugins: Vec<BuiltPlugin>,
    pub source: PathBuf,
    /// The release build, when one was made.
    pub exe: Option<PathBuf>,
}

impl Vault {
    /// Builds Inline with its Tier 2 plugins: those built in now, plus `add`, minus `remove`.
    /// A failed build puts the source back as it was.
    pub fn build_tier2(
        &self,
        source: &Path,
        add: &[String],
        remove: &[String],
        mode: BuildMode,
    ) -> Result<BuildReport> {
        let list = self.tier2_build_list(source, add, remove)?;
        // Cargo.lock changes with the list; a check or a failed build puts it back too.
        let files = [
            source.join(APP_CARGO),
            source.join(APP_LIST),
            source.join("Cargo.lock"),
        ];
        let before: Vec<Vec<u8>> = files
            .iter()
            .map(|f| fs::read(f).map_err(|e| Error::io(f.display(), e)))
            .collect::<Result<_>>()?;
        let restore = || {
            for (f, b) in files.iter().zip(&before) {
                let _ = crate::util::atomic_write(f, b);
            }
        };
        if let Err(e) = write_build_list(source, &list) {
            restore();
            return Err(e);
        }
        let args: &[&str] = match mode {
            BuildMode::Check => &[
                "test",
                "-q",
                "-p",
                "inline-app",
                "--bin",
                "inline-app",
                "tier2::",
            ],
            BuildMode::Release => &["build", "-q", "--release", "-p", "inline-app"],
        };
        let result = run_cargo(source, args);
        if mode == BuildMode::Check || result.is_err() {
            restore();
        }
        result?;
        let exe = (mode == BuildMode::Release).then(|| {
            std::env::var_os("CARGO_TARGET_DIR")
                .filter(|v| !v.is_empty())
                .map_or_else(|| source.join("target"), PathBuf::from)
                .join("release")
                .join("inline-app.exe")
        });
        Ok(BuildReport {
            plugins: list,
            source: source.to_path_buf(),
            exe,
        })
    }
}

fn run_cargo(source: &Path, args: &[&str]) -> Result<()> {
    let out = crate::util::no_window(&mut std::process::Command::new("cargo"))
        .args(args)
        .current_dir(source)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Error::NotFound(
                    "Tier 2 plugins are built with Rust's cargo, which isn't on this PC. Install Rust from https://rustup.rs, then try again.".into(),
                )
            } else {
                Error::io("cargo", e)
            }
        })?;
    if out.status.success() {
        return Ok(());
    }
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    Err(Error::Invalid(format!(
        "The build failed, so Inline's source is as it was.\n{}",
        build_errors(&text)
    )))
}

/// The lines that say what's wrong, without cargo's progress noise.
fn build_errors(text: &str) -> String {
    let keep: Vec<&str> = text
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            !t.is_empty()
                && !t.starts_with("Compiling ")
                && !t.starts_with("Checking ")
                && !t.starts_with("Finished ")
                && !t.starts_with("Running ")
                && !t.starts_with("Blocking ")
                && !t.starts_with("warning: the following packages contain code")
                && !t.starts_with("note: to see what the problems were")
        })
        .collect();
    let start = keep.len().saturating_sub(120);
    keep[start..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_split_and_refuse_when_lost() {
        let text = format!("a\n# {BEGIN}\nx = 1\n# {END}\nb\n");
        let (before, inside, after) = split_markers(&text, "f").unwrap();
        assert_eq!(before, format!("a\n# {BEGIN}\n"));
        assert_eq!(inside, "x = 1\n");
        assert_eq!(after, format!("# {END}\nb\n"));
        assert!(split_markers("no markers", "f").is_err());
        assert_eq!(
            normalize(Path::new(r"C:\a\b\..\..\c")),
            PathBuf::from(r"C:\c")
        );
    }
}
