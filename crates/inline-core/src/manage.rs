//! Taking away and renaming projects and profiles. Each is one change in the log, so one Undo
//! brings all of it back. Notes, saved pictures and boards about them stay where they are, and
//! are about them again when they come back.

use std::fs;

use crate::ops::Names;
use crate::project::yaml_list;
use crate::store::{Change, sha256_hex};
use crate::util::{now_rfc3339, one_line, slug};
use crate::vault::{PROFILE_FILE, check_profile_name};
use crate::{Error, Item, Result, Saved, Vault};

impl Vault {
    /// Rules, references and memory that share an id, as when OneDrive keeps two versions of a
    /// file: the one made first keeps it, a copy that says the same goes, and one that says
    /// something else gets an id of its own, so it can be told apart and removed. One change,
    /// so Undo brings it back. Returns how many files that was.
    pub fn sort_out_copied_items(&self) -> Result<usize> {
        let mut by_id: std::collections::BTreeMap<String, Vec<crate::Item>> = Default::default();
        for item in self.matching_items("", true)? {
            if item.doc.get_str("id").is_some() {
                let id = item.id.to_ascii_uppercase();
                by_id.entry(id).or_default().push(item);
            }
        }
        by_id.retain(|_, same| same.len() > 1);
        if by_id.is_empty() {
            return Ok(0);
        }
        let lock = self.write_lock()?;
        let (mut changes, mut ids, mut profiles) = (Vec::new(), Vec::new(), Vec::new());
        for (id, mut same) in by_id {
            same.sort_by_cached_key(|i| (self.file_made(&i.rel), i.rel.clone()));
            let mut same = same.into_iter();
            let Some(first) = same.next() else { continue };
            for copy in same {
                let there = sha256_hex(self.current_doc_bytes(&copy.rel, &copy.doc)?.as_bytes());
                let change = if copy.doc.to_text()? == first.doc.to_text()? {
                    ids.push(id.clone());
                    Change::delete(copy.rel.clone())
                } else {
                    let mut doc = copy.doc.clone();
                    let own = crate::util::new_id();
                    doc.set("id", own.clone());
                    ids.push(own);
                    Change::write(copy.rel.clone(), doc.to_text()?)
                };
                changes.push(change.if_unchanged(Some(there)));
                profiles.push(copy.profile);
            }
        }
        let n = changes.len();
        profiles.dedup();
        self.commit_locked(&lock, "new_id_for_copy", profiles, ids, changes, None)?;
        Ok(n)
    }

    /// Takes the project out of Inline. Its folders on the disk aren't touched.
    pub fn delete_project(&self, name: &str) -> Result<Saved> {
        let lock = self.write_lock()?;
        let project = self.project(name)?;
        let raw = self.current_doc_bytes(&project.rel, &project.doc)?;
        let op = self.commit_locked(
            &lock,
            "delete_project",
            project.profiles(),
            vec![project.name.clone()],
            vec![Change::delete(&project.rel).if_unchanged(Some(sha256_hex(raw.as_bytes())))],
            None,
        )?;
        Ok(Saved {
            kind: "project".into(),
            id: project.name.clone(),
            profile: String::new(),
            message: format!("Deleted {}.", project.title()),
            path: self.path(&project.rel).to_string_lossy().into_owned(),
            status: None,
            screenshot: None,
            op: Some(op),
        })
    }

    /// Gives a project another name. Its file keeps its own, so every link goes on working.
    pub fn rename_project(&self, name: &str, title: &str) -> Result<Saved> {
        let lock = self.write_lock()?;
        let mut project = self.project(name)?;
        let title = one_line(title);
        if title.is_empty() {
            return Err(Error::Invalid("Give the project a name.".into()));
        }
        let raw = self.current_doc_bytes(&project.rel, &project.doc)?;
        project.doc.set("title", title.clone());
        let op = self.commit_locked(
            &lock,
            "edit_project",
            project.profiles(),
            vec![project.name.clone()],
            vec![
                Change::write(&project.rel, project.doc.to_text()?)
                    .if_unchanged(Some(sha256_hex(raw.as_bytes()))),
            ],
            None,
        )?;
        Ok(Saved {
            kind: "project".into(),
            id: project.name.clone(),
            profile: String::new(),
            message: format!("Renamed to {title}."),
            path: self.path(&project.rel).to_string_lossy().into_owned(),
            status: None,
            screenshot: None,
            op: Some(op),
        })
    }

    /// Has agents load a profile in this project (true), or not any more. Only this changes:
    /// the rest of the project's file stays as it is.
    pub fn link_profile(&self, project: &str, profile: &str, on: bool) -> Result<Saved> {
        let lock = self.write_lock()?;
        let mut p = self.project(project)?;
        let profile = check_profile_name(profile)?;
        // One that's gone can still be taken off.
        let named = match self.load(&profile) {
            Ok(found) => found.title(),
            Err(e) if on => return Err(e),
            Err(_) => profile.clone(),
        };
        let raw = self.current_doc_bytes(&p.rel, &p.doc)?;
        let mut profiles = p.profiles();
        profiles.retain(|n| *n != profile);
        if on {
            profiles.push(profile);
        }
        let message = if on {
            format!("Agents in {} read {named} now.", p.title())
        } else {
            format!("Agents in {} don't read {named} any more.", p.title())
        };
        if profiles == p.profiles() {
            return Ok(self.project_saved(&p, None, message));
        }
        p.doc.set("profiles", yaml_list(&profiles));
        let op = self.commit_locked(
            &lock,
            "link_profile",
            profiles,
            vec![p.name.clone()],
            vec![
                Change::write(&p.rel, p.doc.to_text()?)
                    .if_unchanged(Some(sha256_hex(raw.as_bytes()))),
            ],
            None,
        )?;
        Ok(self.project_saved(&p, Some(op), message))
    }

    /// Gives a profile another name for people. Its folder keeps its own, so every link to it,
    /// and what agents ask for, goes on working.
    pub fn rename_profile(&self, name: &str, title: &str) -> Result<Saved> {
        let lock = self.write_lock()?;
        let name = check_profile_name(name)?;
        let title = one_line(title);
        if title.is_empty() {
            return Err(Error::Invalid("Give the profile a name.".into()));
        }
        let mut doc = self.load_profile_header(&name)?;
        let rel = format!("{}/{PROFILE_FILE}", Vault::profile_rel(&name));
        let raw = self.current_doc_bytes(&rel, &doc)?;
        doc.set("title", title.clone());
        let op = self.commit_locked(
            &lock,
            "rename_profile",
            vec![name.clone()],
            vec![name.clone()],
            vec![
                Change::write(&rel, doc.to_text()?).if_unchanged(Some(sha256_hex(raw.as_bytes()))),
            ],
            None,
        )?;
        Ok(self.profile_saved(name, op, format!("Renamed to {title}.")))
    }

    /// Deletes a profile and those under it: their rules, memory and guides. Its reference
    /// pictures move to Saved, private, under the same ids, so links to them go on working.
    pub fn delete_profile(&self, name: &str) -> Result<Saved> {
        let lock = self.write_lock()?;
        let name = check_profile_name(name)?;
        if name == "main" {
            return Err(Error::Invalid(
                "Main can't be deleted: every agent reads it first.".into(),
            ));
        }
        let title = self.profile_title(&name);
        if !self.profile_exists(&name) {
            return Err(Error::NotFound(format!("No profile named \"{name}\".")));
        }
        let under = format!("{name}/");
        let gone: Vec<String> = self
            .profile_names()?
            .into_iter()
            .filter(|n| *n == name || n.starts_with(&under))
            .collect();
        let mut changes = Vec::new();
        let mut names = Names::new(self);
        let mut pictures = 0;
        for profile in &gone {
            for item in self.load(profile)?.references {
                pictures += usize::from(self.reference_to_saved(&item, &mut names, &mut changes));
            }
        }
        let rel = Vault::profile_rel(&name);
        let mut files = Vec::new();
        files_under(&self.path(&rel), &rel, &mut files)?;
        for file in files {
            let bytes = fs::read(self.path(&file)).map_err(|e| Error::io(&file, e))?;
            changes.push(Change::delete(&file).if_unchanged(Some(sha256_hex(&bytes))));
        }
        let op = self.commit_locked(
            &lock,
            "delete_profile",
            vec![name.clone()],
            gone,
            changes,
            None,
        )?;
        let kept = match pictures {
            0 => String::new(),
            1 => " Its picture is in Saved.".into(),
            n => format!(" Its {n} pictures are in Saved."),
        };
        Ok(self.profile_saved(name, op, format!("Deleted the {title} profile.{kept}")))
    }

    /// Writes a reference's picture as a saved one. False when it has none.
    fn reference_to_saved(
        &self,
        item: &Item,
        names: &mut Names,
        changes: &mut Vec<Change>,
    ) -> bool {
        let Some((file, bytes)) = item
            .doc
            .get_str("image")
            .filter(|f| !f.contains(['/', '\\']) && !f.contains(".."))
            .and_then(|f| {
                let (dir, _) = item.rel.rsplit_once('/')?;
                let bytes = fs::read(self.path(&format!("{dir}/{f}"))).ok()?;
                Some((f, bytes))
            })
        else {
            return false;
        };
        let title = item
            .doc
            .get_str("title")
            .unwrap_or_else(|| "Picture".into());
        // A folder left by an older note of the same name would mix their pictures.
        let mut base = slug(&title);
        let stem = loop {
            let stem = names.free("notes", &base, &["md"]);
            if !self.path(&stem).exists() {
                break stem;
            }
            base.push_str("-2");
        };
        let folder = stem.rsplit('/').next().unwrap_or(&stem);
        let mut doc = item.doc.clone();
        // A clip goes along with the picture of its frames.
        if let Some(rel) = crate::gallery::item_file_rel(item, "clip")
            && let Ok(clip) = fs::read(self.path(&rel))
        {
            let name = rel.rsplit('/').next().unwrap_or(&rel);
            changes.push(Change::write(format!("{stem}/{name}"), clip).if_unchanged(None));
        }
        for key in ["image", "summary", "status"] {
            doc.remove(key);
        }
        doc.set("title", title);
        doc.set("saved", "picture");
        if doc.get_str("created").is_none() {
            doc.set("created", now_rfc3339());
        }
        let words = item.text();
        doc.body = [words.trim(), &format!("![]({folder}/{file})")]
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
            + "\n";
        let Ok(text) = doc.to_text() else {
            return false;
        };
        changes.push(Change::write(format!("{stem}/{file}"), bytes).if_unchanged(None));
        changes.push(Change::write(format!("{stem}.md"), text).if_unchanged(None));
        true
    }

    fn profile_saved(&self, name: String, op: String, message: String) -> Saved {
        Saved {
            kind: "profile".into(),
            id: name.clone(),
            path: self
                .path(&Vault::profile_rel(&name))
                .to_string_lossy()
                .into_owned(),
            profile: name,
            message,
            status: None,
            screenshot: None,
            op: Some(op),
        }
    }
}

fn files_under(dir: &std::path::Path, rel: &str, out: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|e| Error::io(dir.display(), e))? {
        let entry = entry.map_err(|e| Error::io(dir.display(), e))?;
        let kind = entry.file_type().map_err(|e| Error::io(dir.display(), e))?;
        let rel = format!("{rel}/{}", entry.file_name().to_string_lossy());
        if kind.is_dir() {
            files_under(&entry.path(), &rel, out)?;
        } else if kind.is_file() {
            out.push(rel);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AddRule, ImageInput, Level, Target};

    fn vault() -> (tempfile::TempDir, Vault) {
        let tmp = tempfile::tempdir().expect("folder");
        let v = Vault::open(tmp.path()).expect("vault").with_agent("app");
        (tmp, v)
    }

    #[test]
    fn a_deleted_profile_leaves_its_pictures_and_comes_back_whole() {
        let (_t, v) = vault();
        v.new_profile("shop", "always", None, &[]).expect("made");
        v.new_profile("shop/till", "always", None, &[])
            .expect("under it");
        v.add_rule(AddRule {
            profile: "shop/till".into(),
            level: Level::Never,
            text: "Never hide the total".into(),
            why: None,
            user_said: None,
            screenshot: None,
        })
        .expect("rule");
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend([7; 40]);
        let id = v
            .save_reference(
                "shop",
                "Counter",
                None,
                Some("Warm wood."),
                Some(ImageInput::Bytes(png)),
                None,
            )
            .expect("reference")
            .id;
        let before = v.profile_names().expect("names");
        assert!(v.delete_profile("main").is_err());

        let gone = v.delete_profile("shop").expect("deleted");
        assert!(
            gone.message.contains("Its picture is in Saved"),
            "{}",
            gone.message
        );
        assert!(!v.root().join("profiles/shop/profile.md").exists());
        assert!(!v.profile_exists("shop") && !v.profile_exists("shop/till"));
        let kept = v.find_note(&id).expect("the picture, under its own id");
        assert_eq!(kept.saved_kind(), Some(crate::SavedKind::Picture));
        assert_eq!(kept.saved_note(), "Warm wood.");
        assert!(v.note_first_image(&kept).is_some());
        assert!(!kept.is_shared());

        v.undo(gone.op.as_deref()).expect("back");
        assert_eq!(v.profile_names().expect("names"), before);
        assert!(v.find_note(&id).is_err() && v.find_item(&id).is_ok());
    }

    #[test]
    fn a_renamed_profile_keeps_its_links() {
        let (_t, v) = vault();
        v.new_profile("shop", "always", None, &[]).expect("made");
        let op = v
            .rename_profile("shop", "  The  shop ")
            .expect("renamed")
            .op;
        assert_eq!(v.profile_title("shop"), "The shop");
        assert_eq!(
            v.about_label(&Target::Profile("shop".into())),
            "the The shop profile"
        );
        assert!(v.rename_profile("shop", " ").is_err());
        v.undo(op.as_deref()).expect("back");
        assert_eq!(v.profile_title("shop"), "Shop");
    }

    #[test]
    fn a_deleted_project_leaves_its_folder_and_comes_back() {
        let (t, v) = vault();
        let folder = t.path().join("work");
        fs::create_dir_all(&folder).expect("folder");
        let draft = v.inspect_project_folder(&folder).expect("draft");
        let name = v
            .create_project(&draft, draft.defaults.clone())
            .expect("made")
            .id;
        fs::rename(&folder, t.path().join("moved")).expect("moved");
        v.rename_project(&name, "Night market").expect("renamed");
        assert_eq!(v.project(&name).expect("there").title(), "Night market");
        fs::rename(t.path().join("moved"), &folder).expect("back");
        let gone = v.delete_project(&name).expect("deleted");
        assert!(v.project(&name).is_err() && folder.is_dir());
        v.undo(gone.op.as_deref()).expect("back");
        assert!(v.project(&name).is_ok());
    }
}
