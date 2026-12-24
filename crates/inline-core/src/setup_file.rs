//! A setup file: one markdown file with everything that's in a vault's profiles, to read
//! through or to set up another Inline with. It opens with what's in it, and then holds each
//! file as it is.
//!
//! What's about you stays out unless it's asked for: the `me` profile, your quoted words and
//! the folders a profile is locked to. Pictures aren't carried, and neither is anything still
//! waiting for your yes.

use std::fs;
use std::io::Write;
use std::path::Path;

use crate::store::Change;
use crate::vault::{ITEM_DIRS, PROFILE_FILE, check_profile_name};
use crate::{Doc, Error, Result, Saved, Vault};

const HEAD: &str = "# Inline setup";

#[derive(Debug, Clone, Copy, Default)]
pub struct SetupFileOptions {
    /// Takes the `me` profile too.
    pub with_me: bool,
    /// Keeps your quoted words beside the rules.
    pub with_quotes: bool,
}

/// A setup file's text, and what to know about it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct SetupFile {
    #[serde(skip)]
    pub text: String,
    pub profiles: Vec<String>,
    /// Pictures that stayed behind.
    pub pictures_left: usize,
    /// Files that name a place on this PC, which another won't have.
    pub names_places: Vec<String>,
}

impl SetupFile {
    /// Writes it. Never over a file that's there: it may hold changes made by hand.
    pub fn save(&self, path: &Path) -> Result<()> {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .and_then(|mut f| f.write_all(self.text.as_bytes()))
            .map_err(|e| Error::io(path.display(), e))
    }

    pub fn read(path: &Path) -> Result<String> {
        fs::read_to_string(path).map_err(|e| Error::io(path.display(), e))
    }
}

/// What a setup file would do to a vault.
#[derive(serde::Serialize)]
pub struct SetupFilePlan {
    pub new: Vec<String>,
    /// Profiles that are there already and would be replaced whole.
    pub replaced: Vec<String>,
    /// Profiles that are there and stay as they are.
    pub kept: Vec<String>,
    /// Rules that would go, and rules that would come, each with its profile: `main: Never …`.
    pub rules_out: Vec<String>,
    pub rules_in: Vec<String>,
    pub files: usize,
    #[serde(skip)]
    changes: Vec<Change>,
}

/// `main: Never: Inflate plans.`, to say what goes and what comes.
fn rule_line(profile: &str, doc: &crate::frontmatter::Doc) -> Option<String> {
    let level = doc.get_str("level").unwrap_or_default();
    let mut level = level.chars();
    let level = level.next()?.to_uppercase().collect::<String>() + level.as_str();
    let text = crate::util::one_line(&doc.body);
    (!text.is_empty()).then(|| format!("{profile}: {level}: {text}"))
}

/// "rules" for people reading the list.
fn count_line(dir: &str, n: usize) -> String {
    let one = match dir {
        "rules" => "rule",
        "references" => "reference",
        "memory" => "guide",
        "workflows" => "workflow",
        _ => "prompt",
    };
    counted(n, one)
}

/// "1 rule", "4 rules".
fn counted(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// A fence no line of `text` could close.
fn fence_for(text: &str) -> String {
    let longest = text
        .lines()
        .map(|l| l.trim_start().chars().take_while(|c| *c == '`').count())
        .max()
        .unwrap_or(0);
    "`".repeat(longest.max(3) + 1)
}

/// The files in a setup file, by their place in a vault.
fn parse(text: &str) -> Result<Vec<(String, String)>> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    if !text.starts_with(HEAD) {
        return Err(Error::Invalid(format!(
            "That isn't a setup file: it doesn't start with \"{HEAD}\"."
        )));
    }
    let mut files = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let Some(rel) = line.strip_prefix("### profiles/") else {
            continue;
        };
        let rel = format!("profiles/{}", rel.trim());
        let fence = lines.next().unwrap_or_default();
        let ticks = fence.trim_end_matches(|c: char| c != '`');
        if ticks.len() < 3 {
            return Err(Error::Invalid(format!("{rel} has nothing under it.")));
        }
        let mut body = String::new();
        loop {
            match lines.next() {
                Some(l) if l.trim_end() == ticks => break,
                Some(l) => {
                    body.push_str(l);
                    body.push('\n');
                }
                None => return Err(Error::Invalid(format!("{rel} has no end."))),
            }
        }
        profile_of(&rel)?;
        Doc::parse(&body).map_err(|e| Error::Invalid(format!("{rel}: {e}")))?;
        files.push((rel, body));
    }
    if files.is_empty() {
        return Err(Error::Invalid("That setup file is empty.".into()));
    }
    Ok(files)
}

/// The profile a file belongs to. Anything that isn't part of one is refused.
fn profile_of(rel: &str) -> Result<String> {
    let refused = || Error::Invalid(format!("\"{rel}\" isn't part of a profile."));
    let parts: Vec<&str> = rel.split('/').collect();
    let (name, file) = match parts.as_slice() {
        ["profiles", name @ .., last] if *last == PROFILE_FILE => (name, None),
        ["profiles", name @ .., dir, file] if ITEM_DIRS.contains(dir) => (name, Some(*file)),
        _ => return Err(refused()),
    };
    let plain = |f: &str| {
        f.strip_suffix(".md").is_some_and(|stem| {
            !stem.is_empty()
                && !stem.starts_with('.')
                && stem
                    .chars()
                    .all(|c| c.is_alphanumeric() || "-_ ".contains(c))
        })
    };
    let name = name.join("/");
    if file.is_some_and(|f| !plain(f)) || check_profile_name(&name)? != name {
        return Err(refused());
    }
    Ok(name)
}

impl Vault {
    /// The `.md` files of one kind in a profile, by file name.
    fn profile_folder(&self, name: &str, dir: &str) -> Result<Vec<String>> {
        let rel = format!("{}/{dir}", Self::profile_rel(name));
        let entries = match fs::read_dir(self.path(&rel)) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(Error::io(rel, e)),
        };
        let mut out: Vec<String> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".md"))
            .map(|n| format!("{rel}/{n}"))
            .collect();
        out.sort();
        Ok(out)
    }

    /// Everything in the profiles as one setup file.
    pub fn setup_file(&self, opts: SetupFileOptions) -> Result<SetupFile> {
        let read = |rel: &str| -> Result<Doc> {
            let text = fs::read_to_string(self.path(rel)).map_err(|e| Error::io(rel, e))?;
            Doc::parse(&text.replace("\r\n", "\n"))
                .map_err(|e| Error::Invalid(format!("{rel}: {e}")))
        };
        let (mut list, mut files) = (String::new(), String::new());
        let mut out = SetupFile {
            text: String::new(),
            profiles: Vec::new(),
            pictures_left: 0,
            names_places: Vec::new(),
        };
        for name in self.profile_names()? {
            if name == "me" && !opts.with_me {
                continue;
            }
            let mut docs = vec![(
                format!("{}/{PROFILE_FILE}", Self::profile_rel(&name)),
                read(&format!("{}/{PROFILE_FILE}", Self::profile_rel(&name)))?,
            )];
            let when = docs[0].1.get_str("when").unwrap_or_default();
            let mut counts = Vec::new();
            for dir in ITEM_DIRS {
                let before = docs.len();
                for rel in self.profile_folder(&name, dir)? {
                    let doc = read(&rel)?;
                    if doc.get_str("status").as_deref() == Some("proposed") {
                        continue;
                    }
                    if doc.get_str("image").is_some() {
                        out.pictures_left += 1;
                        continue;
                    }
                    docs.push((rel, doc));
                }
                if docs.len() > before {
                    counts.push(count_line(dir, docs.len() - before));
                }
            }
            let what = if counts.is_empty() {
                String::new()
            } else {
                format!(" ({})", counts.join(", "))
            };
            list.push_str(&format!("- **{name}**{what}: {when}\n"));
            for (rel, mut doc) in docs {
                for key in ["lock", "screenshot"] {
                    doc.meta.remove(key);
                }
                if !opts.with_quotes {
                    doc.meta.remove("user_said");
                }
                let mut text = doc.to_text()?;
                if !text.ends_with('\n') {
                    text.push('\n');
                }
                if text.contains(":\\") {
                    out.names_places.push(rel.clone());
                }
                let fence = fence_for(&text);
                files.push_str(&format!("### {rel}\n{fence}md\n{text}{fence}\n\n"));
            }
            out.profiles.push(name);
        }
        out.text = format!(
            "{HEAD}\n\nEverything an Inline knows, to read or to set up another one with: \
             `inl profile unpack <this file>`.\n\n## What's in it\n{list}\n## The files\n\n{files}"
        );
        if let Some(kind) = crate::secrets::find(&out.text) {
            return Err(Error::Invalid(format!(
                "Something in the profiles looks like {kind}, so no setup file was made."
            )));
        }
        Ok(out)
    }

    /// What a setup file would change here. Writes nothing.
    pub fn setup_file_plan(&self, text: &str) -> Result<SetupFilePlan> {
        let files = parse(text)?;
        let mut names: Vec<String> = Vec::new();
        for (rel, _) in &files {
            let name = profile_of(rel)?;
            if !names.contains(&name) {
                names.push(name);
            }
        }
        for name in &names {
            let head = format!("{}/{PROFILE_FILE}", Self::profile_rel(name));
            if !files.iter().any(|(rel, _)| *rel == head) {
                return Err(Error::Invalid(format!("{head} is missing from it.")));
            }
        }
        let there = self.profile_names()?;
        let (replaced, new): (Vec<_>, Vec<_>) =
            names.iter().cloned().partition(|n| there.contains(n));
        let mut changes = Vec::new();
        for name in &replaced {
            for dir in ITEM_DIRS {
                for rel in self.profile_folder(name, dir)? {
                    let same = |f: &(String, String)| f.0.eq_ignore_ascii_case(&rel);
                    if !files.iter().any(same) {
                        changes.push(Change::delete(rel));
                    }
                }
            }
        }
        let count = files.len();
        let mut coming: Vec<String> = files
            .iter()
            .filter(|(rel, _)| rel.contains("/rules/"))
            .filter_map(|(rel, t)| {
                let doc = crate::frontmatter::Doc::parse(t).ok()?;
                rule_line(&profile_of(rel).ok()?, &doc)
            })
            .collect();
        let mut going: Vec<String> = Vec::new();
        for name in &replaced {
            let there = self.load(name)?;
            going.extend(there.rules.iter().filter_map(|r| rule_line(name, &r.doc)));
        }
        let both: Vec<String> = going
            .iter()
            .filter(|r| coming.contains(r))
            .cloned()
            .collect();
        going.retain(|r| !both.contains(r));
        coming.retain(|r| !both.contains(r));
        changes.extend(files.into_iter().map(|(rel, t)| Change::write(rel, t)));
        Ok(SetupFilePlan {
            kept: there.into_iter().filter(|n| !names.contains(n)).collect(),
            new,
            replaced,
            rules_out: going,
            rules_in: coming,
            files: count,
            changes,
        })
    }

    /// Sets this vault up from a setup file, as one step to undo.
    pub fn use_setup_file(&self, text: &str) -> Result<Saved> {
        self.only_the_user("Setting up profiles from a file")?;
        let lock = self.write_lock()?;
        let plan = self.setup_file_plan(text)?;
        let mut names = plan.new;
        names.extend(plan.replaced);
        let message = format!("Set up {} from the file.", counted(names.len(), "profile"));
        let op = self.commit_locked(
            &lock,
            "setup_file",
            names.clone(),
            names.clone(),
            plan.changes,
            None,
        )?;
        Ok(Saved {
            kind: "profile".into(),
            id: names.join(", "),
            profile: names.join(", "),
            path: self.path("profiles").to_string_lossy().into_owned(),
            status: None,
            screenshot: None,
            op: Some(op),
            message,
        })
    }
}
