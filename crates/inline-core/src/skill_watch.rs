//! What changed among the skills on this PC since you last looked. It says only what's so: one
//! is new, one's files are different, one has a program in it. Whether that's good or bad is
//! yours to say, since a guess would cry wolf.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Error, Result, Skill};

/// A folder with more files than this isn't read to the end.
const MOST_FILES: usize = 4000;
const SCRIPTS: [&str; 14] = [
    "js", "mjs", "cjs", "ts", "py", "sh", "bash", "ps1", "bat", "cmd", "rb", "pl", "vbs", "lua",
];
const PROGRAMS: [&str; 7] = ["exe", "dll", "msi", "scr", "com", "node", "jar"];

/// What's in a skill's folder, in facts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SkillInside {
    pub files: usize,
    pub scripts: usize,
    /// Programs that run by themselves, by their path in it.
    pub programs: Vec<String>,
    /// It carries other people's packages (`node_modules`), which skills hardly ever do.
    pub packages: bool,
}

impl SkillInside {
    /// `12 files, 3 of them scripts`
    pub fn words(&self) -> String {
        let files = match self.files {
            1 => "1 file".to_string(),
            n => format!("{n} files"),
        };
        match self.scripts {
            0 => files,
            n => format!("{files}, {n} of them scripts"),
        }
    }

    /// What's unusual about it, or nothing.
    pub fn unusual(&self) -> Option<String> {
        match (self.programs.as_slice(), self.packages) {
            ([], false) => None,
            ([], true) => {
                Some("It has a node_modules folder in it, which skills hardly ever do.".into())
            }
            ([one], _) => Some(format!("It has a program in it: {one}")),
            (all, _) => Some(format!(
                "It has {} programs in it, such as {}",
                all.len(),
                all[0]
            )),
        }
    }
}

/// Why a skill stands out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillNews {
    New,
    Changed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    /// Names, sizes and times: when these are the same, nothing is read again.
    quick: String,
    /// What's in the files.
    whole: String,
    news: Option<SkillNews>,
}

/// What the skills were like when you last looked, on this PC.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillMemory {
    looked: bool,
    skills: BTreeMap<String, Known>,
}

struct File {
    path: PathBuf,
    /// Its path in the skill, with `/`.
    rel: String,
    size: u64,
    at: u128,
}

/// Every file in a folder, in order. Links aren't followed: they lead out of it.
fn files(folder: &Path) -> Vec<File> {
    let mut out = Vec::new();
    // The skill's own folder may be a link to where it's kept.
    let mut todo = vec![(folder.to_path_buf(), String::new())];
    while let Some((dir, rel)) = todo.pop() {
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Ok(meta) = e.metadata() else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            if name == ".git" || name == "__pycache__" {
                continue;
            }
            let rel = match rel.is_empty() {
                true => name,
                false => format!("{rel}/{name}"),
            };
            if meta.is_dir() {
                todo.push((e.path(), rel));
            } else if meta.is_file() {
                out.push(File {
                    path: e.path(),
                    rel,
                    size: meta.len(),
                    at: meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_millis()),
                });
            }
        }
        if out.len() >= MOST_FILES {
            break;
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    out
}

fn hex(h: Sha256) -> String {
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn quick(all: &[File]) -> String {
    let mut h = Sha256::new();
    for f in all {
        h.update(format!("{}\0{}\0{}\n", f.rel, f.size, f.at));
    }
    hex(h)
}

fn whole(all: &[File]) -> String {
    let mut h = Sha256::new();
    let mut part = vec![0u8; 64 * 1024];
    for f in all {
        h.update(format!("{}\0{}\n", f.rel, f.size));
        let Ok(mut file) = fs::File::open(&f.path) else {
            continue;
        };
        while let Ok(n @ 1..) = file.read(&mut part) {
            h.update(&part[..n]);
        }
    }
    hex(h)
}

impl Skill {
    /// What's in its folder.
    pub fn inside(&self) -> SkillInside {
        let Some(place) = self.places.first() else {
            return SkillInside::default();
        };
        let mut out = SkillInside::default();
        for f in files(&place.folder) {
            out.files += 1;
            let ext = f.rel.rsplit_once('.').map(|(_, e)| e.to_lowercase());
            let is = |all: &[&str]| ext.as_deref().is_some_and(|e| all.contains(&e));
            if is(&SCRIPTS) {
                out.scripts += 1;
            } else if is(&PROGRAMS) {
                out.programs.push(f.rel.clone());
            }
            out.packages |= f.rel.split('/').any(|p| p == "node_modules");
        }
        out
    }
}

impl SkillMemory {
    pub fn read(file: &Path) -> Self {
        fs::read(file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, file: &Path) -> Result<()> {
        let text = serde_json::to_vec(self)
            .map_err(|e| Error::Invalid(format!("Couldn't write what the skills were: {e}")))?;
        crate::util::cache_write(file, &text)
    }

    /// Takes in the skills as they are now. Gives the names of those that are new since the
    /// last look. The first look only learns them.
    pub fn look(&mut self, all: &[Skill]) -> Vec<String> {
        let first = !std::mem::replace(&mut self.looked, true);
        let mut new = Vec::new();
        for s in all {
            let Some(place) = s.places.first() else {
                continue;
            };
            let key = s.name.to_lowercase();
            let there = files(&place.folder);
            let now = quick(&there);
            let known = self.skills.get(&key);
            if known.is_some_and(|k| k.quick == now) {
                continue;
            }
            let read = whole(&there);
            let news = match known {
                None if first => None,
                None => {
                    new.push(s.name.clone());
                    Some(SkillNews::New)
                }
                // Copied again or only touched: what's in it is the same.
                Some(k) if k.whole == read => k.news,
                Some(k) => Some(k.news.unwrap_or(SkillNews::Changed)),
            };
            self.skills.insert(
                key,
                Known {
                    quick: now,
                    whole: read,
                    news,
                },
            );
        }
        let here = |n: &String| all.iter().any(|s| s.name.to_lowercase() == *n);
        self.skills.retain(|n, _| here(n));
        new
    }

    pub fn news(&self, skill: &str) -> Option<SkillNews> {
        self.skills.get(&skill.to_lowercase())?.news
    }

    pub fn any_news(&self) -> bool {
        self.skills.values().any(|k| k.news.is_some())
    }

    /// You've seen it, or all of them.
    pub fn seen(&mut self, skill: Option<&str>) {
        let one = skill.map(str::to_lowercase);
        for (n, k) in &mut self.skills {
            if one.as_ref().is_none_or(|o| o == n) {
                k.news = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SkillPlace;

    fn skill(at: &Path, name: &str) -> Skill {
        let folder = at.join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("SKILL.md"), "---\nname: x\n---\nHello").unwrap();
        Skill {
            name: name.into(),
            places: vec![SkillPlace {
                folder,
                read_by: Vec::new(),
            }],
            ..Skill::default()
        }
    }

    #[test]
    fn only_what_really_changed_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let a = skill(dir.path(), "a");
        let mut m = SkillMemory::default();
        assert!(m.look(std::slice::from_ref(&a)).is_empty());
        assert!(!m.any_news(), "what was there the first time isn't news");
        // Written again with the same words, as an app that keeps its own up to date does.
        let file = a.places[0].folder.join("SKILL.md");
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert!(m.look(std::slice::from_ref(&a)).is_empty());
        assert!(!m.any_news());
        // Something else in it, beside the file tools read.
        fs::write(a.places[0].folder.join("run.py"), "print(1)").unwrap();
        let b = skill(dir.path(), "B");
        assert_eq!(m.look(&[a.clone(), b.clone()]), ["B"]);
        assert_eq!(m.news("a"), Some(SkillNews::Changed));
        assert_eq!(m.news("b"), Some(SkillNews::New));
        assert!(m.look(&[a.clone(), b.clone()]).is_empty(), "said once");
        assert_eq!(m.news("b"), Some(SkillNews::New), "until it's looked at");
        m.seen(Some("b"));
        assert_eq!((m.news("b"), m.news("a")), (None, Some(SkillNews::Changed)));
        m.seen(None);
        assert!(!m.any_news());
        let file = dir.path().join("deep").join("m.json");
        m.save(&file).unwrap();
        assert_eq!(SkillMemory::read(&file), m);
    }

    #[test]
    fn whats_inside_is_counted_and_a_program_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let s = skill(dir.path(), "s");
        assert_eq!(s.inside().words(), "1 file");
        assert_eq!(s.inside().unusual(), None);
        let at = &s.places[0].folder;
        fs::create_dir_all(at.join("node_modules/x")).unwrap();
        fs::write(at.join("node_modules/x/i.js"), "").unwrap();
        assert_eq!(s.inside().words(), "2 files, 1 of them scripts");
        assert!(s.inside().unusual().unwrap().contains("node_modules"));
        fs::write(at.join("tool.EXE"), "").unwrap();
        assert_eq!(
            s.inside().unusual().unwrap(),
            "It has a program in it: tool.EXE"
        );
    }
}
