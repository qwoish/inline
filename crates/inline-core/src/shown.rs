//! An agent opens something for the user: `inl show board:shop` puts it in a tab of Inline's
//! window. The request is a small file, `activity/show/<id>.json`, that the app takes and
//! deletes; with Inline closed it waits until it opens.

use std::fs;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::util::{atomic_write, new_id};
use crate::{Error, Holder, Kind, Result, Target, Vault};

pub const SHOW_DIR: &str = "activity/show";
/// One asked for longer ago than this is let go: the work has moved on.
const OLD: Duration = Duration::from_secs(12 * 3600);
/// The most tabs taken in one go.
const MOST: usize = 5;

/// Something an agent asked to have open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    /// The place, as the app's tabs name it: `board:shop`, `note:<id>`.
    pub at: String,
    pub by: String,
}

impl Vault {
    /// Opens a board, project, profile, plugin, note or anything with an id in a tab of the
    /// user's window, behind the one they're on.
    pub fn show_user(&self, what: &str) -> Result<String> {
        let at = self.place_of(what.trim())?;
        let request = Shown {
            at: at.clone(),
            by: self.agent().to_string(),
        };
        let bytes = serde_json::to_vec(&request)
            .map_err(|e| Error::Invalid(format!("can't write the request: {e}")))?;
        atomic_write(&self.path(&format!("{SHOW_DIR}/{}.json", new_id())), &bytes)?;
        self.log_read("show", Vec::new(), vec![at.clone()], None);
        Ok(format!(
            "{at} opens in a tab for the user, behind the one they're on. If Inline is closed, it opens with it."
        ))
    }

    /// The tab that shows this.
    fn place_of(&self, what: &str) -> Result<String> {
        if let Some((kind, name)) = what.split_once(':') {
            let (kind, name) = (kind.trim().to_ascii_lowercase(), name.trim());
            match kind.as_str() {
                "board" => return Ok(format!("board:{}", self.board_for_caller(name)?.0.slug)),
                "project" => return Ok(format!("project:{}", self.project(name)?.name)),
                "profile" => {
                    let name = name.split(':').next().unwrap_or(name);
                    if !self.profile_exists(name) || !self.visible(name) {
                        return Err(Error::NotFound(format!("There's no profile {name}.")));
                    }
                    return Ok(format!("profile:{}", name.to_lowercase()));
                }
                "plugin" => {
                    let found = self.plugins().into_iter().find(|p| p.id == name);
                    let p = found
                        .ok_or_else(|| Error::NotFound(format!("There's no plugin {name}.")))?;
                    return Ok(format!("plugin:{}", p.id));
                }
                _ => {}
            }
        }
        // Anything else is an id.
        Ok(match self.find_any(what, false)? {
            Holder::Item(i) if i.kind == Kind::Reference => {
                format!("profile:{}:references", i.profile)
            }
            Holder::Item(i) => format!("profile:{}", i.profile),
            Holder::Note(n) if n.saved_kind().is_some() => match n.about() {
                Some(Target::Project(p)) => format!("project:{p}"),
                Some(Target::Profile(p)) => format!("profile:{p}:references"),
                _ => "saved".into(),
            },
            Holder::Note(n) => format!("note:{}", n.id),
            Holder::Project(p) => format!("project:{}", p.name),
            Holder::Profile(p, _) => format!("profile:{}", p.name),
        })
    }

    /// What agents asked to have open since last time, oldest first. For the app: each is
    /// given once.
    pub fn take_shown(&self) -> Vec<Shown> {
        let Ok(entries) = fs::read_dir(self.path(SHOW_DIR)) else {
            return Vec::new();
        };
        let mut files: Vec<_> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        files.sort();
        let mut out: Vec<Shown> = Vec::new();
        for f in files {
            let fresh = fs::metadata(&f)
                .and_then(|m| m.modified())
                .is_ok_and(|t| SystemTime::now().duration_since(t).unwrap_or_default() < OLD);
            let asked: Option<Shown> = fs::read(&f)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok());
            // One that can't be removed would open again and again.
            if fs::remove_file(&f).is_err() {
                continue;
            }
            if let Some(s) = asked
                && fresh
                && !out.iter().any(|o| o.at == s.at)
            {
                out.push(s);
            }
        }
        out.truncate(MOST);
        out
    }
}
