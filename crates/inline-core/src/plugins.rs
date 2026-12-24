//! Tier 1 plugins: a folder `plugins/<id>/` with a `plugin.md`.
//!
//! The frontmatter declares actions: fields, the program to run and how to show the result.
//! The user gets each action as a tool screen and agents get it through `run_plugin`. A new
//! or changed plugin waits until the user keeps it; keeping records a hash of the folder, so
//! a kept plugin can't be edited into something else without waiting again.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use yaml_serde::{Mapping, Value};

use crate::frontmatter::Doc;
use crate::store::Change;
use crate::{Error, Result, Vault};

pub const PLUGINS_DIR: &str = "plugins";
pub const PLUGIN_FILE: &str = "plugin.md";
/// Durable data a plugin's program writes for itself. Not part of the kept hash.
pub const PLUGIN_DATA_DIR: &str = "data";
const STATE_REL: &str = ".inline/plugins.json";
const DEFAULT_TIMEOUT: u64 = 60;
const MAX_TIMEOUT: u64 = 3600;
/// A plugin folder is hashed on every listing, so it stays small: big tools live elsewhere.
const MAX_FOLDER_BYTES: u64 = 32 << 20;
const MAX_FOLDER_FILES: usize = 2000;
/// Placeholders Inline fills in itself; fields can't use these names.
pub(crate) const BUILT_IN_PLACEHOLDERS: [&str; 4] = ["output", "data", "cache", "plugin"];

/// Who an action is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    You,
    Agents,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FieldKind {
    Text,
    LongText,
    Number,
    Choice,
    File,
    Folder,
    Toggle,
    /// A colour such as `#3b4fd8`. Inline shows the colour itself.
    Colour,
    /// A part of the video or sound in another field, in seconds: `4-10`.
    Range,
}

impl FieldKind {
    fn parse(s: &str) -> Option<FieldKind> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "text" => FieldKind::Text,
            "long-text" | "longtext" => FieldKind::LongText,
            "number" => FieldKind::Number,
            "choice" => FieldKind::Choice,
            "file" => FieldKind::File,
            "folder" => FieldKind::Folder,
            "toggle" => FieldKind::Toggle,
            "colour" | "color" => FieldKind::Colour,
            "range" => FieldKind::Range,
            _ => return None,
        })
    }
    pub fn word(self) -> &'static str {
        match self {
            FieldKind::Text => "text",
            FieldKind::LongText => "long-text",
            FieldKind::Number => "number",
            FieldKind::Choice => "choice",
            FieldKind::File => "file",
            FieldKind::Folder => "folder",
            FieldKind::Toggle => "toggle",
            FieldKind::Colour => "colour",
            FieldKind::Range => "range",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ResultKind {
    /// What the program prints.
    Text,
    /// A picture the program writes to `INLINE_OUTPUT_DIR` or prints the path of.
    Image,
    /// Any file, found the same way.
    File,
    /// The program saved something itself and says where in its last line.
    Saved,
}

impl ResultKind {
    fn parse(s: &str) -> Option<ResultKind> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "text" => ResultKind::Text,
            "image" => ResultKind::Image,
            "file" => ResultKind::File,
            "saved" => ResultKind::Saved,
            _ => return None,
        })
    }
    pub fn word(self) -> &'static str {
        match self {
            ResultKind::Text => "text",
            ResultKind::Image => "image",
            ResultKind::File => "file",
            ResultKind::Saved => "saved",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Field {
    pub id: String,
    pub label: String,
    pub kind: FieldKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    pub optional: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// The lowest and highest a number may be.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// For a range: the file field whose video or sound it's part of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
}

/// The values a range field adds for the program: `{trim.from}`, `{trim.to}`,
/// `{trim.length}`, in seconds.
pub const RANGE_PARTS: [&str; 3] = ["from", "to", "length"];

#[derive(Debug, Clone, Serialize)]
pub struct Action {
    pub id: String,
    pub label: String,
    /// One sentence on what it does; the plugin's `about` when not given.
    pub about: String,
    pub audience: Vec<Audience>,
    pub fields: Vec<Field>,
    /// The program and its arguments, `{field}` placeholders not yet filled.
    pub run: Vec<String>,
    pub result: ResultKind,
    #[serde(serialize_with = "secs")]
    pub timeout: Duration,
    /// How the screen reads, such as `Make a {kind} of {trim}`: fields named here appear
    /// inside the sentence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sentence: Option<String>,
    /// Runs by itself as values change, with no button.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub live: bool,
    /// A quick program whose first line Inline shows large as values change, before the
    /// action runs, such as `1280 × 800 → 2560 × 1600`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub preview: Vec<String>,
}

fn secs<S: serde::Serializer>(d: &Duration, s: S) -> std::result::Result<S::Ok, S::Error> {
    s.serialize_u64(d.as_secs())
}

impl Action {
    pub fn for_you(&self) -> bool {
        self.audience.contains(&Audience::You)
    }
    pub fn for_agents(&self) -> bool {
        self.audience.contains(&Audience::Agents)
    }
}

/// Where a plugin stands with the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginState {
    /// New: waits in the inbox until the user keeps it.
    Waiting,
    /// Kept before, but its files changed since: off until kept again.
    Changed,
    /// Kept and on.
    Live,
    /// Kept and turned off in Settings.
    Off,
    /// The user discarded it. It comes back if its files change.
    Discarded,
    /// Tier 2: a crate built into Inline with `inl plugin build`, never kept here.
    Built,
}

impl PluginState {
    pub fn words(self) -> &'static str {
        match self {
            PluginState::Waiting => "waiting in the inbox until the person keeps it",
            PluginState::Changed => "changed since it was kept, so it waits in the inbox again",
            PluginState::Live => "live",
            PluginState::Off => "kept but turned off",
            PluginState::Discarded => "discarded",
            PluginState::Built => "a Tier 2 crate, live once built into Inline",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Plugin {
    pub id: String,
    #[serde(skip)]
    pub dir: PathBuf,
    pub name: String,
    pub about: String,
    /// When agents should use it; shown in Main for live plugins with agent actions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// What goes in and what comes out, such as `5 ft | 152.4 cm`, for its tile in Tools.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub example: Option<(String, String)>,
    pub tier: u8,
    /// Programs its scripts run that Inline can't see in `run`, such as ffmpeg.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    pub actions: Vec<Action>,
    #[serde(skip)]
    pub body: String,
    /// What stops it being kept or run, in plain words.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
    /// What's worth fixing but doesn't stop it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    pub state: PluginState,
    #[serde(skip)]
    pub hash: String,
}

impl Plugin {
    pub fn action(&self, id: &str) -> Result<&Action> {
        self.actions.iter().find(|a| a.id == id).ok_or_else(|| {
            let ids: Vec<&str> = self.actions.iter().map(|a| a.id.as_str()).collect();
            Error::NotFound(format!(
                "{} has no action \"{id}\". It has: {}.",
                self.id,
                ids.join(", ")
            ))
        })
    }

    /// The programs its actions run, as the inbox names them: `powershell.exe (convert.ps1)`.
    pub fn programs(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for a in &self.actions {
            for line in [&a.run, &a.preview] {
                if let Some(p) = crate::plugin_run::describe_program(&self.dir, line)
                    && !out.contains(&p)
                {
                    out.push(p);
                }
            }
        }
        for n in &self.needs {
            if !out.contains(n) {
                out.push(n.clone());
            }
        }
        out
    }

    /// The usage text agents get from `load_plugin` and `inl plugin show`.
    pub fn usage(&self) -> String {
        let mut out = format!("# {}\n{}\n", self.name, self.about);
        let body = self.body.trim();
        if !body.is_empty() {
            out.push('\n');
            out.push_str(body);
            out.push('\n');
        }
        for a in self.actions.iter().filter(|a| a.for_agents()) {
            out.push_str(&format!(
                "\n## Action {}\n{}\nResult: {}.\n",
                a.id,
                a.about,
                result_words(a.result)
            ));
            for f in &a.fields {
                let mut line = format!("- {} ({}", f.id, f.kind.word());
                if !f.options.is_empty() {
                    line.push_str(&format!(": {}", f.options.join(", ")));
                }
                if f.kind == FieldKind::Range {
                    line.push_str(&format!(
                        ": seconds as from-to, such as 4-10, of {}",
                        f.of.as_deref().unwrap_or("the file")
                    ));
                }
                match (f.min, f.max) {
                    (Some(lo), Some(hi)) => line.push_str(&format!(", {lo} to {hi}")),
                    (Some(lo), None) => line.push_str(&format!(", at least {lo}")),
                    (None, Some(hi)) => line.push_str(&format!(", at most {hi}")),
                    (None, None) => {}
                }
                if f.optional || f.default.is_some() {
                    line.push_str(", optional");
                }
                if let Some(d) = &f.default {
                    line.push_str(&format!(", default {d}"));
                }
                line.push_str(&format!("): {}", f.label));
                if let Some(h) = &f.help {
                    line.push_str(&format!(". {h}"));
                }
                out.push_str(&line);
                out.push('\n');
            }
        }
        out.push_str(&format!(
            "\nRun with run_plugin (plugin \"{}\", action, fields) or `inl plugin run {} <action> field=value`.\n",
            self.id, self.id
        ));
        out
    }
}

fn result_words(kind: ResultKind) -> &'static str {
    match kind {
        ResultKind::Text => "text",
        ResultKind::Image => "a picture file",
        ResultKind::File => "a file",
        ResultKind::Saved => "where it saved",
    }
}

/// `.inline/plugins.json`: the user's decisions.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct StateFile {
    #[serde(default)]
    plugins: BTreeMap<String, Decision>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Decision {
    /// kept or discarded.
    choice: String,
    /// The folder hash the choice was made on.
    hash: String,
    #[serde(default = "yes")]
    on: bool,
    time: String,
    /// The PCs it was kept on. A vault can come from someone else, and what they kept isn't
    /// kept here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pcs: Vec<String>,
}

impl Decision {
    fn made_here(&self, id: &str) -> bool {
        self.pcs.contains(&crate::this_pc::mark(&[id, &self.hash]))
    }
}

fn yes() -> bool {
    true
}

fn changed_meanwhile(id: &str) -> Error {
    Error::Conflict(format!(
        "{id}'s files changed while you were deciding. Look at it again."
    ))
}

/// The plugins that come with the app. Another with the same name would share its data
/// folder and its switch.
pub const BUILT_IN: [&str; 11] = [
    "accounts",
    "clipboard",
    "colours",
    "ghost",
    "knock",
    "pc",
    "recorder",
    "skills",
    "snip",
    "unmade",
    "voice",
];

pub fn check_plugin_id(id: &str) -> Result<()> {
    let ok = !id.is_empty()
        && id.len() <= 40
        && id.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !id.ends_with('-');
    if BUILT_IN.contains(&id) {
        Err(Error::Invalid(format!(
            "\"{id}\" is one of Inline's own plugins. Choose another name."
        )))
    } else if ok {
        Ok(())
    } else {
        Err(Error::Invalid(format!(
            "\"{id}\" can't be a plugin name: use lowercase letters, digits and dashes, such as colour-codes."
        )))
    }
}

fn check_key_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 40
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

impl Vault {
    pub fn plugins_dir(&self) -> PathBuf {
        self.root().join(PLUGINS_DIR)
    }

    /// Every plugin folder, sorted by id. A folder without `plugin.md` is skipped.
    pub fn plugins(&self) -> Vec<Plugin> {
        let state = self.plugin_state();
        let Ok(entries) = fs::read_dir(self.plugins_dir()) else {
            return Vec::new();
        };
        let mut out: Vec<Plugin> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| {
                let id = e.file_name().to_str()?.to_string();
                if id.starts_with('.') || !e.path().join(PLUGIN_FILE).is_file() {
                    return None;
                }
                Some(read_plugin(&id, &e.path(), &state))
            })
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    pub fn plugin(&self, id: &str) -> Result<Plugin> {
        check_plugin_id(id)?;
        let dir = self.plugins_dir().join(id);
        if !dir.join(PLUGIN_FILE).is_file() {
            return Err(Error::NotFound(format!(
                "No plugin \"{id}\": there's no plugins/{id}/plugin.md in the vault."
            )));
        }
        Ok(read_plugin(id, &dir, &self.plugin_state()))
    }

    /// Plugins waiting in the inbox: new or changed, and without problems.
    pub fn plugins_waiting(&self) -> Vec<Plugin> {
        self.plugins()
            .into_iter()
            .filter(|p| {
                matches!(p.state, PluginState::Waiting | PluginState::Changed)
                    && p.problems.is_empty()
            })
            .collect()
    }

    /// Live plugins with something for agents, for Main.
    pub(crate) fn plugin_lines_for_agents(&self) -> Vec<String> {
        if !self.plugins_dir().is_dir() {
            return Vec::new();
        }
        self.plugins()
            .into_iter()
            .filter(|p| p.state == PluginState::Live && p.actions.iter().any(Action::for_agents))
            .map(|p| {
                let when = crate::util::one_line(p.when.as_deref().unwrap_or(&p.about));
                format!("- {}: {when}", p.id)
            })
            .collect()
    }

    /// Keep a plugin: it goes live, recorded against its current files.
    pub fn keep_plugin(&self, id: &str) -> Result<Plugin> {
        let p = self.plugin(id)?;
        self.keep_checked(p)
    }

    /// Keep a plugin only if its files are still the ones the person was shown (`seen` is the
    /// hash it was listed with), so nothing can be swapped in while they read.
    pub fn keep_plugin_seen(&self, id: &str, seen: &str) -> Result<Plugin> {
        let p = self.plugin(id)?;
        if p.hash != seen {
            return Err(changed_meanwhile(id));
        }
        self.keep_checked(p)
    }

    fn keep_checked(&self, p: Plugin) -> Result<Plugin> {
        let id = p.id.as_str();
        if p.tier != 1 {
            return Err(Error::Invalid(format!(
                "{id} is a Tier 2 crate: it goes live when it's built into Inline with `inl plugin build {id}`."
            )));
        }
        if !p.problems.is_empty() {
            return Err(Error::Invalid(format!(
                "{id} can't be kept yet: {}",
                p.problems.join(" ")
            )));
        }
        self.decide_plugin(&p, "kept", true, "keep_plugin")?;
        self.plugin(id)
    }

    /// Discard a waiting plugin. Its folder stays; it waits again if its files change.
    pub fn discard_plugin(&self, id: &str) -> Result<Plugin> {
        let p = self.plugin(id)?;
        self.decide_plugin(&p, "discarded", false, "discard_plugin")?;
        self.plugin(id)
    }

    /// Turn a kept plugin on or off.
    pub fn set_plugin_on(&self, id: &str, on: bool) -> Result<Plugin> {
        let p = self.plugin(id)?;
        match p.state {
            PluginState::Live | PluginState::Off => {}
            PluginState::Built => {
                return Err(Error::Invalid(format!(
                    "{id} is a Tier 2 crate: turn it on or off in Settings › Plugins."
                )));
            }
            other => {
                return Err(Error::Invalid(format!(
                    "{id} is {}. Keep it first.",
                    other.words()
                )));
            }
        }
        let lock = self.write_lock()?;
        let (mut state, raw) = self.plugin_state_locked()?;
        if let Some(d) = state.plugins.get_mut(id) {
            d.on = on;
        }
        self.write_plugin_state(
            &lock,
            &state,
            raw,
            if on { "plugin_on" } else { "plugin_off" },
            id,
        )?;
        drop(lock);
        self.plugin(id)
    }

    /// Before 0.27 a kept plugin didn't say on which PC. For the vault this PC already used:
    /// what's kept in it was kept here, or on another PC of the user's.
    pub fn plugins_kept_before(&self) -> Result<()> {
        let lock = self.write_lock()?;
        let (mut state, raw) = self.plugin_state_locked()?;
        let mut any = false;
        for (id, d) in &mut state.plugins {
            if d.choice == "kept" && d.pcs.is_empty() {
                d.pcs.push(crate::this_pc::mark(&[id, &d.hash]));
                any = true;
            }
        }
        if !any {
            return Ok(());
        }
        self.write_plugin_state(&lock, &state, raw, "keep_plugin", "all")
    }

    fn decide_plugin(&self, p: &Plugin, choice: &str, on: bool, action: &str) -> Result<()> {
        let lock = self.write_lock()?;
        let (mut state, raw) = self.plugin_state_locked()?;
        // Hash again under the lock so the decision is about the files as they are now.
        let hash = folder_hash(&p.dir).map_err(Error::Invalid)?;
        if hash != p.hash {
            return Err(changed_meanwhile(&p.id));
        }
        // The same decision on another PC stands.
        let mut pcs = state
            .plugins
            .get(&p.id)
            .filter(|d| d.choice == choice && d.hash == hash)
            .map(|d| d.pcs.clone())
            .unwrap_or_default();
        let here = crate::this_pc::mark(&[&p.id, &hash]);
        if !pcs.contains(&here) {
            pcs.push(here);
        }
        state.plugins.insert(
            p.id.clone(),
            Decision {
                pcs,
                choice: choice.to_string(),
                hash,
                on,
                time: crate::util::now_rfc3339(),
            },
        );
        self.write_plugin_state(&lock, &state, raw, action, &p.id)
    }

    fn write_plugin_state(
        &self,
        lock: &crate::store::WriteLock,
        state: &StateFile,
        raw: Option<Vec<u8>>,
        action: &str,
        id: &str,
    ) -> Result<()> {
        let mut text = serde_json::to_string_pretty(state)
            .map_err(|e| Error::Invalid(format!("can't write plugin choices: {e}")))?;
        text.push('\n');
        let expected = raw.map(|b| crate::store::sha256_hex(&b));
        self.commit_locked(
            lock,
            action,
            vec![],
            vec![format!("plugin:{id}")],
            vec![Change::write(STATE_REL, text).if_unchanged(expected)],
            None,
        )?;
        Ok(())
    }

    fn plugin_state(&self) -> StateFile {
        self.plugin_state_locked()
            .map(|(s, _)| s)
            .unwrap_or_default()
    }

    fn plugin_state_locked(&self) -> Result<(StateFile, Option<Vec<u8>>)> {
        match fs::read(self.root().join(STATE_REL)) {
            Ok(bytes) => {
                let state = serde_json::from_slice(&bytes)
                    .map_err(|e| Error::Invalid(format!("{STATE_REL} isn't readable: {e}")))?;
                Ok((state, Some(bytes)))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((StateFile::default(), None)),
            Err(e) => Err(Error::io(STATE_REL, e)),
        }
    }

    /// Writes a new plugin from a starter. Fails if the folder exists.
    pub(crate) fn write_plugin_files(&self, id: &str, files: Vec<(String, Vec<u8>)>) -> Result<()> {
        self.put_plugin_files(id, files, false, "new_plugin")
    }

    /// Copies a plugin folder from anywhere into the vault, where it waits to be kept.
    /// `replace` updates a plugin already there: files gone from the source are removed,
    /// and its data/ folder is left alone.
    pub fn add_plugin(&self, from: &Path, id: Option<&str>, replace: bool) -> Result<PathBuf> {
        let from = crate::util::absolute(from);
        if !from.join(PLUGIN_FILE).is_file() {
            return Err(Error::NotFound(format!(
                "{} has no plugin.md, so it isn't a plugin folder.",
                from.display()
            )));
        }
        let id = match id {
            Some(id) => id.to_string(),
            None => from
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_string(),
        };
        check_plugin_id(&id)?;
        if from == crate::util::absolute(&self.plugins_dir().join(&id)) {
            return Err(Error::Invalid(format!("{id} is already in the vault.")));
        }
        folder_hash(&from).map_err(Error::Invalid)?;
        let mut found = Vec::new();
        collect_files(&from, &from, &mut found).map_err(Error::Invalid)?;
        let mut files = Vec::with_capacity(found.len());
        for (rel, path) in found {
            let bytes = fs::read(&path).map_err(|e| Error::io(path.display(), e))?;
            files.push((rel, bytes));
        }
        self.put_plugin_files(&id, files, replace, "add_plugin")?;
        Ok(self.plugins_dir().join(id))
    }

    fn put_plugin_files(
        &self,
        id: &str,
        files: Vec<(String, Vec<u8>)>,
        replace: bool,
        action: &str,
    ) -> Result<()> {
        check_plugin_id(id)?;
        let dir = self.plugins_dir().join(id);
        let lock = self.write_lock()?;
        let mut existing = Vec::new();
        if dir.exists() {
            if !replace {
                return Err(Error::Invalid(format!(
                    "plugins/{id} already exists. Pick another name, or replace it."
                )));
            }
            collect_files(&dir, &dir, &mut existing).map_err(Error::Invalid)?;
        }
        let mut changes: Vec<Change> = Vec::new();
        for (rel, bytes) in &files {
            let target = format!("{PLUGINS_DIR}/{id}/{rel}");
            let old = existing.iter().find(|(r, _)| r == rel);
            match old {
                Some((_, path)) => {
                    let before = fs::read(path).map_err(|e| Error::io(path.display(), e))?;
                    if before != *bytes {
                        changes.push(
                            Change::write(target, bytes.clone())
                                .if_unchanged(Some(crate::store::sha256_hex(&before))),
                        );
                    }
                }
                None => changes.push(Change::write(target, bytes.clone()).if_unchanged(None)),
            }
        }
        for (rel, _) in &existing {
            if !files.iter().any(|(r, _)| r == rel) {
                changes.push(Change::delete(format!("{PLUGINS_DIR}/{id}/{rel}")));
            }
        }
        if changes.is_empty() {
            return Ok(());
        }
        self.commit_locked(
            &lock,
            action,
            vec![],
            vec![format!("plugin:{id}")],
            changes,
            None,
        )?;
        Ok(())
    }
}

fn read_plugin(id: &str, dir: &Path, state: &StateFile) -> Plugin {
    let mut p = Plugin {
        id: id.to_string(),
        dir: dir.to_path_buf(),
        name: id.to_string(),
        about: String::new(),
        when: None,
        example: None,
        tier: 1,
        needs: Vec::new(),
        actions: Vec::new(),
        body: String::new(),
        problems: Vec::new(),
        warnings: Vec::new(),
        state: PluginState::Waiting,
        hash: String::new(),
    };
    if let Err(e) = check_plugin_id(id) {
        p.problems.push(format!("{e}"));
    }
    match fs::read_to_string(dir.join(PLUGIN_FILE)) {
        Ok(text) => match Doc::parse(&text) {
            Ok(doc) => parse_manifest(&mut p, &doc),
            Err(e) => p.problems.push(format!("plugin.md: {e}.")),
        },
        Err(e) => p
            .problems
            .push(format!("plugin.md can't be read as UTF-8 text: {e}.")),
    }
    if p.tier == 1 {
        check_powershell_encoding(&mut p);
    }
    // Tier 2 crates aren't kept here, and their build output can be large.
    if p.tier == 1 {
        match folder_hash(dir) {
            Ok(h) => p.hash = h,
            Err(e) => p.problems.push(e),
        }
    }
    p.state = if p.tier == 2 {
        PluginState::Built
    } else {
        match state.plugins.get(id) {
            None => PluginState::Waiting,
            Some(d) if d.hash != p.hash => {
                if d.choice == "kept" {
                    PluginState::Changed
                } else {
                    PluginState::Waiting
                }
            }
            Some(d) if d.choice == "kept" => {
                if !d.made_here(id) {
                    PluginState::Waiting
                } else if d.on {
                    PluginState::Live
                } else {
                    PluginState::Off
                }
            }
            Some(_) => PluginState::Discarded,
        }
    };
    p
}

fn text_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
    .filter(|s| !s.is_empty())
}

fn list_of(v: &Value) -> Option<Vec<String>> {
    match v {
        Value::Sequence(items) => items.iter().map(text_of).collect(),
        other => text_of(other).map(|s| vec![s]),
    }
}

fn unknown_keys(map: &Mapping, known: &[&str], place: &str, warnings: &mut Vec<String>) {
    for k in map.keys() {
        let key = k.as_str().unwrap_or("?");
        if !known.contains(&key) {
            warnings.push(format!(
                "{place}: Inline doesn't know \"{key}\", so it's ignored."
            ));
        }
    }
}

fn parse_manifest(p: &mut Plugin, doc: &Doc) {
    let m = &doc.meta;
    p.body = doc.body.clone();
    unknown_keys(
        m,
        &[
            "name", "about", "when", "example", "tier", "needs", "actions",
        ],
        "plugin.md",
        &mut p.warnings,
    );
    match m.get("name").and_then(text_of) {
        Some(n) => p.name = n,
        None => p
            .problems
            .push("plugin.md needs a name, such as `name: Colour codes`.".into()),
    }
    match m.get("about").and_then(text_of) {
        Some(a) => p.about = a,
        None => p
            .problems
            .push("plugin.md needs `about`: one sentence on what it does.".into()),
    }
    p.when = m.get("when").and_then(text_of);
    if let Some(text) = m.get("example").and_then(text_of) {
        match text.split_once('|') {
            Some((from, to)) if !from.trim().is_empty() && !to.trim().is_empty() => {
                p.example = Some((from.trim().to_string(), to.trim().to_string()));
            }
            _ => p.warnings.push(
                "`example` is what goes in, a |, then what comes out: `5 ft | 152.4 cm`.".into(),
            ),
        }
    }
    match m.get("needs") {
        None => {}
        Some(v) => match list_of(v) {
            Some(list) => {
                for n in list {
                    if crate::plugin_run::find_on_path(&n).is_none() {
                        p.warnings.push(format!(
                            "It needs {n}, which isn't on this PC's PATH, so it fails until it's installed."
                        ));
                    }
                    p.needs.push(n);
                }
            }
            None => p
                .problems
                .push("`needs` is a list of programs, such as [ffmpeg].".into()),
        },
    }
    match m.get("tier") {
        None => {}
        Some(v) => match v.as_u64() {
            Some(1) => p.tier = 1,
            Some(2) => p.tier = 2,
            _ => p.problems.push("`tier` is 1 or 2.".into()),
        },
    }
    if p.tier == 2 {
        if !p.dir.join("Cargo.toml").is_file() {
            p.problems
                .push("A Tier 2 plugin is a Rust crate: its folder needs a Cargo.toml.".into());
        }
        if m.get("actions").is_some() {
            p.warnings
                .push("Tier 2 plugins draw their own screens, so `actions` is ignored.".into());
        }
        return;
    }
    let actions = match m.get("actions") {
        Some(Value::Sequence(items)) if !items.is_empty() => items,
        Some(_) => {
            p.problems
                .push("`actions` is a list of actions, each starting with `- id:`.".into());
            return;
        }
        None => {
            p.problems
                .push("plugin.md needs `actions`: at least one thing it can do.".into());
            return;
        }
    };
    let mut seen = HashSet::new();
    for (i, v) in actions.iter().enumerate() {
        let Value::Mapping(am) = v else {
            p.problems.push(format!(
                "Action {} isn't a mapping of keys such as id and run.",
                i + 1
            ));
            continue;
        };
        if let Some(a) = parse_action(p, am, i) {
            if !seen.insert(a.id.clone()) {
                p.problems
                    .push(format!("Two actions are called \"{}\".", a.id));
            }
            p.actions.push(a);
        }
    }
    if p.actions.iter().any(Action::for_agents) && p.when.is_none() {
        p.warnings.push(
            "Add `when`: one line telling agents when to use it. Main shows `about` until you do."
                .into(),
        );
    }
}

fn parse_action(p: &mut Plugin, m: &Mapping, index: usize) -> Option<Action> {
    let Some(id) = m.get("id").and_then(text_of) else {
        p.problems.push(format!(
            "Action {} needs an id, such as `id: convert`.",
            index + 1
        ));
        return None;
    };
    let place = format!("Action {id}");
    if !check_key_id(&id) {
        p.problems.push(format!(
            "{place}: an id is lowercase letters, digits, - and _, starting with a letter."
        ));
    }
    unknown_keys(
        m,
        &[
            "id", "label", "about", "for", "fields", "run", "result", "timeout", "sentence",
            "live", "preview",
        ],
        &place,
        &mut p.warnings,
    );
    let label = m.get("label").and_then(text_of).unwrap_or_else(|| {
        let mut c = id.replace(['-', '_'], " ");
        if let Some(f) = c.get(..1) {
            c = f.to_uppercase() + &c[1..];
        }
        c
    });
    let about = m
        .get("about")
        .and_then(text_of)
        .unwrap_or_else(|| p.about.clone());
    let mut audience = vec![Audience::You, Audience::Agents];
    if let Some(v) = m.get("for") {
        match list_of(v) {
            Some(list) => {
                audience.clear();
                for w in list {
                    match w.to_ascii_lowercase().as_str() {
                        "you" | "me" | "user" => audience.push(Audience::You),
                        "agents" | "agent" => audience.push(Audience::Agents),
                        other => p.problems.push(format!(
                            "{place}: `for` is you, agents or both, not \"{other}\"."
                        )),
                    }
                }
                audience.dedup();
            }
            None => p
                .problems
                .push(format!("{place}: `for` is a list such as [you, agents].")),
        }
    }
    let mut fields = Vec::new();
    match m.get("fields") {
        None | Some(Value::Null) => {}
        Some(Value::Sequence(items)) => {
            let mut ids = HashSet::new();
            for (i, f) in items.iter().enumerate() {
                let Value::Mapping(fm) = f else {
                    p.problems.push(format!(
                        "{place}: field {} isn't a mapping of keys such as id and type.",
                        i + 1
                    ));
                    continue;
                };
                if let Some(field) = parse_field(p, fm, &place, i) {
                    if !ids.insert(field.id.clone()) {
                        p.problems
                            .push(format!("{place}: two fields are called \"{}\".", field.id));
                    }
                    fields.push(field);
                }
            }
        }
        Some(_) => p.problems.push(format!(
            "{place}: `fields` is a list, each starting with `- id:`."
        )),
    }
    let run = match m.get("run").and_then(list_of) {
        Some(r) if !r.is_empty() => r,
        _ => {
            p.problems.push(format!(
                "{place} needs `run`: the program and its arguments, such as [convert.ps1]."
            ));
            Vec::new()
        }
    };
    let result = match m.get("result") {
        None => ResultKind::Text,
        Some(v) => match text_of(v).as_deref().and_then(ResultKind::parse) {
            Some(r) => r,
            None => {
                p.problems
                    .push(format!("{place}: `result` is text, image, file or saved."));
                ResultKind::Text
            }
        },
    };
    let timeout = match m.get("timeout") {
        None => DEFAULT_TIMEOUT,
        Some(v) => match v.as_u64() {
            Some(s) if (1..=MAX_TIMEOUT).contains(&s) => s,
            _ => {
                p.problems.push(format!(
                    "{place}: `timeout` is seconds, from 1 to {MAX_TIMEOUT}."
                ));
                DEFAULT_TIMEOUT
            }
        },
    };
    let live = match m.get("live") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => {
            p.problems
                .push(format!("{place}: `live` is true or false."));
            false
        }
    };
    let preview = match m.get("preview") {
        None => Vec::new(),
        Some(v) => match list_of(v) {
            Some(r) if !r.is_empty() => r,
            _ => {
                p.problems.push(format!(
                    "{place}: `preview` is a program and its arguments, like `run`."
                ));
                Vec::new()
            }
        },
    };
    let sentence = m.get("sentence").and_then(text_of);
    if let Some(sn) = &sentence {
        match crate::plugin_run::placeholders(sn) {
            Ok(found) => {
                for name in found {
                    if !fields.iter().any(|f| f.id == name) {
                        p.problems.push(format!(
                            "{place}: the sentence uses {{{name}}}, but there's no field called {name}."
                        ));
                    }
                }
            }
            Err(e) => p.problems.push(format!("{place}: the sentence {e}")),
        }
    }
    for f in fields.iter().filter(|f| f.kind == FieldKind::Range) {
        match &f.of {
            Some(of)
                if fields
                    .iter()
                    .any(|g| &g.id == of && g.kind == FieldKind::File) => {}
            Some(of) => p.problems.push(format!(
                "{place}, field {}: `of` names {of}, which isn't a file field of this action.",
                f.id
            )),
            None => p.problems.push(format!(
                "{place}, field {}: a range needs `of`, the file field it's part of.",
                f.id
            )),
        }
    }
    let known = |name: &str| {
        if fields.iter().any(|f| f.id == name) || BUILT_IN_PLACEHOLDERS.contains(&name) {
            return true;
        }
        name.split_once('.').is_some_and(|(id, part)| {
            RANGE_PARTS.contains(&part)
                && fields
                    .iter()
                    .any(|f| f.id == id && f.kind == FieldKind::Range)
        })
    };
    for (what, line) in [("run", &run), ("preview", &preview)] {
        for arg in line {
            match crate::plugin_run::placeholders(arg) {
                Ok(found) => {
                    for name in found {
                        if !known(&name) {
                            p.problems.push(format!(
                                "{place}: {what} uses {{{name}}}, but there's no field called {name}."
                            ));
                        }
                    }
                }
                Err(e) => p.problems.push(format!("{place}: {e}")),
            }
        }
    }
    for line in [&run, &preview] {
        if line.is_empty() {
            continue;
        }
        match crate::plugin_run::locate_program(&p.dir, line) {
            crate::plugin_run::Located::Found(path) => {
                if let Some(folder) = unchecked_folder(&p.dir, &path) {
                    p.problems.push(format!(
                        "{place}: the program can't live in {folder}/, which isn't checked when you keep a plugin."
                    ));
                }
            }
            crate::plugin_run::Located::MissingScript(name) => p.problems.push(format!(
                "{place}: runs {name}, which isn't in the plugin's folder."
            )),
            crate::plugin_run::Located::NotOnPath(name) => p.warnings.push(format!(
                "{place}: {name} isn't on this PC's PATH, so it fails until it's installed."
            )),
        }
    }
    Some(Action {
        id,
        label,
        about,
        audience,
        fields,
        run,
        result,
        timeout: Duration::from_secs(timeout),
        sentence,
        live,
        preview,
    })
}

fn parse_field(p: &mut Plugin, m: &Mapping, place: &str, index: usize) -> Option<Field> {
    let Some(id) = m.get("id").and_then(text_of) else {
        p.problems.push(format!(
            "{place}: field {} needs an id, such as `id: colour`.",
            index + 1
        ));
        return None;
    };
    let fplace = format!("{place}, field {id}");
    if !check_key_id(&id) {
        p.problems.push(format!(
            "{fplace}: an id is lowercase letters, digits, - and _, starting with a letter."
        ));
    }
    if BUILT_IN_PLACEHOLDERS.contains(&id.as_str()) {
        p.problems.push(format!(
            "{fplace}: \"{id}\" is taken by Inline. Call it something else."
        ));
    }
    unknown_keys(
        m,
        &[
            "id", "label", "type", "help", "default", "optional", "options", "min", "max", "of",
        ],
        &fplace,
        &mut p.warnings,
    );
    let kind = match m.get("type") {
        None => FieldKind::Text,
        Some(v) => match text_of(v).as_deref().and_then(FieldKind::parse) {
            Some(k) => k,
            None => {
                p.problems.push(format!(
                    "{fplace}: `type` is text, long-text, number, choice, file, folder, toggle, colour or range."
                ));
                FieldKind::Text
            }
        },
    };
    let options = m.get("options").and_then(list_of).unwrap_or_default();
    if kind == FieldKind::Choice && options.is_empty() {
        p.problems.push(format!(
            "{fplace}: a choice needs `options`, such as [PNG, JPEG]."
        ));
    }
    if kind != FieldKind::Choice && !options.is_empty() {
        p.warnings
            .push(format!("{fplace}: `options` only applies to a choice."));
    }
    let mut bound = |key: &str| match m.get(key) {
        None => None,
        Some(v) => match v.as_f64() {
            Some(n) if kind == FieldKind::Number => Some(n),
            Some(_) => {
                p.warnings
                    .push(format!("{fplace}: `{key}` only applies to a number."));
                None
            }
            None => {
                p.problems.push(format!("{fplace}: `{key}` is a number."));
                None
            }
        },
    };
    let (min, max) = (bound("min"), bound("max"));
    if let (Some(lo), Some(hi)) = (min, max)
        && lo > hi
    {
        p.problems.push(format!("{fplace}: `min` is above `max`."));
    }
    let mut default = m.get("default").and_then(text_of);
    if let Some(d) = &default {
        match crate::plugin_run::normalize_value(kind, &options, (min, max), d) {
            Ok(v) => default = Some(v),
            Err(e) => p.problems.push(format!("{fplace}: the default {e}")),
        }
    }
    let optional = match m.get("optional") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => {
            p.problems
                .push(format!("{fplace}: `optional` is true or false."));
            false
        }
    };
    let label = m
        .get("label")
        .and_then(text_of)
        .unwrap_or_else(|| id.clone());
    Some(Field {
        id,
        label,
        kind,
        help: m.get("help").and_then(text_of),
        default,
        optional,
        options,
        min,
        max,
        of: m.get("of").and_then(text_of),
    })
}

/// Windows PowerShell 5.1 reads a script without a byte order mark in the old Windows
/// code page, which turns UTF-8 punctuation into stray quotes. Catch it before it runs.
fn check_powershell_encoding(p: &mut Plugin) {
    let mut files = Vec::new();
    if collect_files(&p.dir, &p.dir, &mut files).is_err() {
        return;
    }
    for (rel, path) in files {
        if !rel.to_ascii_lowercase().ends_with(".ps1") {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else { continue };
        if !bytes.starts_with(&[0xEF, 0xBB, 0xBF]) && !bytes.is_ascii() {
            p.problems.push(format!(
                "{rel} has non-ASCII characters but no UTF-8 byte order mark, so Windows PowerShell reads it wrongly. Save it as UTF-8 with BOM, or keep it to plain ASCII."
            ));
        }
    }
}

/// Folders inside a plugin that its hash leaves out.
const UNHASHED: [&str; 2] = [PLUGIN_DATA_DIR, ".git"];

/// The unhashed folder a program lives in, if it does. Real paths are compared, so another
/// spelling of the same folder doesn't get past.
fn unchecked_folder(dir: &Path, program: &Path) -> Option<&'static str> {
    let program = fs::canonicalize(program).ok()?;
    UNHASHED
        .into_iter()
        .find(|f| fs::canonicalize(dir.join(f)).is_ok_and(|d| program.starts_with(d)))
}

/// SHA-256 over every file in the folder except `data/` and `.git/`, by relative path.
pub(crate) fn folder_hash(dir: &Path) -> std::result::Result<String, String> {
    let mut files = Vec::new();
    collect_files(dir, dir, &mut files)?;
    files.sort();
    let mut total = 0u64;
    let mut h = Sha256::new();
    for (rel, path) in &files {
        let bytes = fs::read(path).map_err(|e| format!("Can't read {rel}: {e}."))?;
        total += bytes.len() as u64;
        if total > MAX_FOLDER_BYTES {
            return Err(format!(
                "The folder is over {} MB, too big to check. Keep big tools outside it and run them from PATH.",
                MAX_FOLDER_BYTES >> 20
            ));
        }
        h.update(rel.as_bytes());
        h.update([0]);
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(&bytes);
    }
    Ok(format!("{:x}", h.finalize()))
}

fn collect_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> std::result::Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("Can't list {}: {e}.", dir.display()))?;
    for e in entries.flatten() {
        let path = e.path();
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            if UNHASHED.iter().any(|f| rel.eq_ignore_ascii_case(f)) {
                continue;
            }
            collect_files(root, &path, out)?;
        } else if t.is_file() {
            out.push((rel, path));
        } else {
            // What a link points at could change without the hash noticing.
            return Err(format!(
                "{rel} is a link to somewhere else, so it can't be checked. Put the file itself in the folder."
            ));
        }
        if out.len() > MAX_FOLDER_FILES {
            return Err(format!(
                "The folder holds over {MAX_FOLDER_FILES} files, too many to check."
            ));
        }
    }
    Ok(())
}

const TIER1_PLUGIN_MD: &str = include_str!("../starters/tier1/plugin.md");
const TIER1_RUN_PS1: &str = include_str!("../starters/tier1/run.ps1");

/// A plugin name from its id: `colour-codes` → `Colour codes`.
fn name_from_id(id: &str) -> String {
    let words = id.replace('-', " ");
    let mut c = words.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

impl Vault {
    /// Writes a starter plugin that runs as it is, and returns its folder.
    pub fn new_plugin(&self, id: &str, name: Option<&str>, tier: u8) -> Result<PathBuf> {
        check_plugin_id(id)?;
        let name = name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| name_from_id(id));
        if name.contains(['\n', '\r']) {
            return Err(Error::Invalid("A plugin name is one line.".into()));
        }
        let files = match tier {
            1 => vec![
                (
                    PLUGIN_FILE.to_string(),
                    TIER1_PLUGIN_MD
                        .replace("__NAME__", &yaml_line(&name))
                        .replace("__ID__", id)
                        .into_bytes(),
                ),
                ("run.ps1".to_string(), TIER1_RUN_PS1.as_bytes().to_vec()),
            ],
            2 => crate::plugin_tier2::starter_files(self, id, &name)?,
            _ => return Err(Error::Invalid("A plugin is tier 1 or 2.".into())),
        };
        self.write_plugin_files(id, files)?;
        Ok(self.plugins_dir().join(id))
    }
}

/// A name safe as a plain YAML scalar: quoted when YAML would read it as something else.
pub(crate) fn yaml_line(s: &str) -> String {
    let plain = s
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '.' | ',' | '(' | ')' | '\''))
        && s.starts_with(|c: char| c.is_alphabetic());
    if plain {
        s.to_string()
    } else {
        serde_json::to_string(s).unwrap_or_else(|_| format!("\"{s}\""))
    }
}
