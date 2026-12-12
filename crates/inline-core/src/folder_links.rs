//! Folder links in `inline.toml`: a folder loads some profiles automatically.
//! Read-only now: projects (`projects/<name>.md`) replace them, and
//! `inl project draft` carries a folder's links into its project.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::util::folder_contains;
use crate::{Error, Result, Vault};

pub const LINKS_FILE: &str = "inline.toml";

#[derive(Debug, Default, Deserialize)]
struct LinksFile {
    #[serde(default, rename = "link")]
    links: Vec<Link>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Link {
    pub folder: String,
    pub profiles: Vec<String>,
}

impl Vault {
    fn read_links(&self) -> Result<LinksFile> {
        let path = self.path(LINKS_FILE);
        match fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text)
                .map_err(|e| Error::Invalid(format!("{}: {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(LinksFile::default()),
            Err(e) => Err(Error::io(path.display(), e)),
        }
    }

    pub fn links(&self) -> Result<Vec<Link>> {
        Ok(self.read_links()?.links)
    }

    /// Profiles linked to the vault's cwd, in link order, without duplicates.
    pub fn linked_profiles(&self) -> Result<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        for link in self.links()? {
            if folder_contains(&link.folder, self.cwd()) {
                for p in link.profiles {
                    if !out.contains(&p) {
                        out.push(p);
                    }
                }
            }
        }
        Ok(out)
    }

    /// Profiles linked to exactly this folder or a folder containing it, for drafting a project.
    pub(crate) fn links_for(&self, folder: &Path) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for link in self.links().unwrap_or_default() {
            if folder_contains(&link.folder, folder) {
                for p in link.profiles {
                    if !out.contains(&p) {
                        out.push(p);
                    }
                }
            }
        }
        out
    }
}
