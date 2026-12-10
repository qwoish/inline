//! Project links in `inline.toml`: a folder loads some profiles automatically.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::store::Change;
use crate::util::{absolute, folder_contains, norm_folder};
use crate::vault::check_profile_name;
use crate::{Error, Result, Vault};

pub const LINKS_FILE: &str = "inline.toml";

#[derive(Debug, Default, Serialize, Deserialize)]
struct LinksFile {
    #[serde(default, rename = "link")]
    links: Vec<Link>,
    /// Anything else in the file survives a rewrite.
    #[serde(flatten)]
    extra: toml::Table,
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

    fn write_links(&self, file: &LinksFile, action: &str, items: Vec<String>) -> Result<()> {
        let mut text = String::from(
            "# Project links: agents working in a folder also get these profiles from start.\n",
        );
        text.push_str(
            &toml::to_string(file).map_err(|e| Error::Invalid(format!("inline.toml: {e}")))?,
        );
        self.commit(
            action,
            Vec::new(),
            items,
            vec![Change::write(LINKS_FILE, text)],
            None,
        )?;
        Ok(())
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

    /// Links a folder to profiles, replacing any earlier link for the same folder.
    pub fn link(&self, folder: &Path, profiles: &[String]) -> Result<crate::LinkResult> {
        if profiles.is_empty() {
            return Err(Error::Invalid("Name at least one profile to link.".into()));
        }
        let mut names = Vec::new();
        for p in profiles {
            let n = check_profile_name(p)?;
            if !self.profile_exists(&n) {
                return Err(Error::NotFound(format!("No profile named \"{n}\".")));
            }
            if !names.contains(&n) {
                names.push(n);
            }
        }
        let folder = absolute(folder).to_string_lossy().into_owned();
        let mut file = self.read_links()?;
        file.links
            .retain(|l| norm_folder(&l.folder) != norm_folder(&folder));
        file.links.push(Link {
            folder: folder.clone(),
            profiles: names.clone(),
        });
        self.write_links(&file, "link", vec![folder.clone()])?;
        Ok(crate::LinkResult {
            folder,
            profiles: names,
        })
    }

    pub fn unlink(&self, folder: &Path) -> Result<crate::LinkResult> {
        let folder = absolute(folder).to_string_lossy().into_owned();
        let mut file = self.read_links()?;
        let before = file.links.len();
        let removed: Vec<String> = file
            .links
            .iter()
            .filter(|l| norm_folder(&l.folder) == norm_folder(&folder))
            .flat_map(|l| l.profiles.clone())
            .collect();
        file.links
            .retain(|l| norm_folder(&l.folder) != norm_folder(&folder));
        if file.links.len() == before {
            return Err(Error::NotFound(format!("{folder} isn't linked.")));
        }
        self.write_links(&file, "unlink", vec![folder.clone()])?;
        Ok(crate::LinkResult {
            folder,
            profiles: removed,
        })
    }
}
