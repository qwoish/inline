//! Profile photo galleries: rule screenshots and reference images already in a profile.
//!
//! No new item type: a Disliked photo is an `avoid` or `never` rule with a screenshot,
//! a Liked photo is a `prefer` or `always` rule with a screenshot, and a standalone
//! reference with an image sits under References.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::Serialize;

use crate::notes::{Note, SavedKind};
use crate::ops::{AddRule, ImageInput, Saved};
use crate::vault::{Item, Level, Profile};
use crate::{Error, Result, Target, Vault};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PhotoKind {
    Disliked,
    Liked,
    Reference,
}

impl PhotoKind {
    /// Display and agent-text order: Disliked, Liked, References.
    pub const ORDER: [PhotoKind; 3] = [PhotoKind::Disliked, PhotoKind::Liked, PhotoKind::Reference];

    pub fn heading(self) -> &'static str {
        match self {
            PhotoKind::Disliked => "Disliked",
            PhotoKind::Liked => "Liked",
            PhotoKind::Reference => "References",
        }
    }

    pub fn count_label(self, n: usize) -> String {
        match self {
            PhotoKind::Disliked => format!("{n} disliked"),
            PhotoKind::Liked => format!("{n} liked"),
            PhotoKind::Reference if n == 1 => "1 reference".to_string(),
            PhotoKind::Reference => format!("{n} references"),
        }
    }
}

/// One photo in a profile's gallery.
#[derive(Debug, Clone, Serialize)]
pub struct Photo {
    /// The id agents pass to `get` to fetch the image (the screenshot reference's id for a
    /// rule, or the reference's own id).
    pub id: String,
    /// The owning item's id (the rule's id for a rule screenshot, or the reference's id).
    /// Used for Open the rule, Move to… and Remove.
    pub item_id: String,
    pub kind: PhotoKind,
    pub profile: String,
    /// The user's own words (`user_said` on a rule or a reference), if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_said: Option<String>,
    /// The rule's text, or the reference's title.
    pub text: String,
    /// The rule's `why` or the reference's `summary`, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The parts of a reference the user picked it for: `Shape`, `Light`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub look_at: Vec<String>,
    /// The video a reference's picture shows the frames of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<PathBuf>,
    /// Full path to the image file on disk.
    pub image_path: PathBuf,
    /// Vault-relative path to the image file (`/`-separated).
    pub image_rel: String,
    /// True for a rule screenshot, false for a standalone reference or saved picture.
    pub is_rule: bool,
    /// True when backed by a Saved picture note about this profile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_saved: bool,
    /// True when private to the user (excluded from agent briefings).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    /// True when waiting for review; excluded from agent text.
    pub proposed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
}

/// Safe vault-relative image path for a reference item, if it has an `image:` frontmatter key.
pub(crate) fn item_image_rel(item: &Item) -> Option<String> {
    item_file_rel(item, "image")
}

/// The files that belong to an item alone, by the key that names them: its picture, its clip.
pub(crate) fn item_files(item: &Item) -> Vec<(&'static str, String)> {
    ["image", "clip"]
        .into_iter()
        .filter_map(|key| Some((key, item_file_rel(item, key)?)))
        .collect()
}

/// Same for any key that names a file beside the item.
pub(crate) fn item_file_rel(item: &Item, key: &str) -> Option<String> {
    let file = item.doc.get_str(key)?;
    let file = file.trim();
    if file.is_empty() || file.contains(['/', '\\']) || file.contains("..") {
        return None;
    }
    let dir = item.rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    if dir.is_empty() {
        Some(file.to_string())
    } else {
        Some(format!("{dir}/{file}"))
    }
}

impl Vault {
    /// Every photo in `profile`, in deterministic creation order grouped as
    /// Disliked, Liked (including Saved pictures about `profile`), References.
    pub fn profile_photos(&self, profile: &Profile) -> Vec<Photo> {
        let saved = self.saved_pictures_about_profile(&profile.name);
        self.profile_photos_with_saved(profile, &saved)
    }

    /// Same as [`Vault::profile_photos`], reusing preloaded `saved` notes to avoid repeated scans.
    pub fn profile_photos_with_saved(&self, profile: &Profile, saved: &[Note]) -> Vec<Photo> {
        let mut ref_images: HashMap<&str, (&Item, String, PathBuf)> = HashMap::new();
        for r in &profile.references {
            if let Some(rel) = item_image_rel(r) {
                let path = self.path(&rel);
                ref_images.insert(r.id.as_str(), (r, rel, path));
            }
        }

        let mut disliked = Vec::new();
        let mut liked = Vec::new();
        if !ref_images.is_empty() {
            for rule in &profile.rules {
                let Some(level) = rule.level() else {
                    continue;
                };
                let Some(shot_id) = rule.doc.get_str("screenshot") else {
                    continue;
                };
                let Some((shot, image_rel, image_path)) = ref_images.get(shot_id.as_str()) else {
                    continue;
                };
                let kind = match level {
                    Level::Avoid | Level::Never => PhotoKind::Disliked,
                    Level::Prefer | Level::Always => PhotoKind::Liked,
                };
                let photo = Photo {
                    id: shot.id.clone(),
                    item_id: rule.id.clone(),
                    kind,
                    profile: profile.name.clone(),
                    user_said: rule
                        .doc
                        .get_str("user_said")
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty()),
                    text: rule.text(),
                    detail: rule
                        .doc
                        .get_str("why")
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty()),
                    look_at: Vec::new(),
                    clip: None,
                    image_path: image_path.clone(),
                    image_rel: image_rel.clone(),
                    is_rule: true,
                    is_saved: false,
                    private: false,
                    proposed: rule.is_proposed(),
                    created: rule.doc.get_str("created"),
                };
                match kind {
                    PhotoKind::Disliked => disliked.push(photo),
                    PhotoKind::Liked => liked.push(photo),
                    PhotoKind::Reference => {}
                }
            }
        }

        for note in saved {
            if note.is_archived()
                || note.saved_kind() != Some(SavedKind::Picture)
                || note.about().as_ref() != Some(&Target::Profile(profile.name.clone()))
            {
                continue;
            }
            let Some((image_rel, image_path)) = self.note_first_image(note) else {
                continue;
            };
            let detail = {
                let text = note.saved_note();
                (!text.is_empty()).then_some(text)
            };
            liked.push(Photo {
                id: note.id.clone(),
                item_id: note.id.clone(),
                kind: PhotoKind::Liked,
                profile: profile.name.clone(),
                user_said: None,
                text: note.title(),
                detail,
                look_at: Vec::new(),
                clip: None,
                image_path,
                image_rel,
                is_rule: false,
                is_saved: true,
                private: !self.agent_can_see_note(note),
                proposed: note.is_proposed(),
                created: note.created(),
            });
        }

        let mut references = Vec::new();
        if !ref_images.is_empty() {
            for r in &profile.references {
                if r.doc.get_str("rule").is_some() {
                    continue;
                }
                let Some((_, image_rel, image_path)) = ref_images.get(r.id.as_str()) else {
                    continue;
                };
                references.push(Photo {
                    id: r.id.clone(),
                    item_id: r.id.clone(),
                    kind: PhotoKind::Reference,
                    profile: profile.name.clone(),
                    user_said: r.doc.get_str("user_said").map(|s| s.trim().to_string()),
                    text: r.title(),
                    detail: r
                        .doc
                        .get_str("summary")
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty()),
                    look_at: r.doc.get_list("look_at"),
                    clip: item_file_rel(r, "clip")
                        .map(|rel| self.path(&rel))
                        .filter(|p| p.is_file()),
                    image_path: image_path.clone(),
                    image_rel: image_rel.clone(),
                    is_rule: false,
                    is_saved: false,
                    private: false,
                    proposed: r.is_proposed(),
                    created: r.doc.get_str("created"),
                });
            }
        }

        let mut out = Vec::with_capacity(disliked.len() + liked.len() + references.len());
        out.extend(disliked);
        out.extend(liked);
        out.extend(references);
        out
    }

    /// Lists every photo in a profile by name.
    pub fn gallery(&self, profile: &str) -> Result<Vec<Photo>> {
        let p = self.load(profile)?;
        Ok(self.profile_photos(&p))
    }

    /// Adds a liked or disliked photo to a profile: writes a like (`prefer`) or dislike (`avoid`)
    /// rule with that screenshot and the user's words as `user_said`, through the usual write path.
    pub fn add_photo(
        &self,
        profile: &str,
        liked: bool,
        image: ImageInput,
        said: &str,
    ) -> Result<Saved> {
        let words = said.trim();
        if words.is_empty() {
            return Err(Error::Invalid(
                "Say what you liked or disliked about it.".into(),
            ));
        }
        self.add_rule(AddRule {
            profile: profile.to_string(),
            level: if liked { Level::Prefer } else { Level::Avoid },
            text: words.to_string(),
            why: None,
            user_said: Some(words.to_string()),
            screenshot: Some(image),
        })
    }

    /// One line at the end of a profile's agent text giving the counts and ids of its live
    /// agent-visible photos, so one `get` fetches them all. Returns `None` when none exist.
    pub fn photos_agent_line(&self, profile: &Profile) -> Option<String> {
        self.photos_agent_line_with_saved(profile, None)
    }

    pub(crate) fn photos_agent_line_with_saved(
        &self,
        profile: &Profile,
        saved: Option<&[Note]>,
    ) -> Option<String> {
        let owned;
        let saved = match saved {
            Some(saved) => saved,
            None => {
                owned = self.shared_saved_pictures_about_profile(&profile.name);
                &owned
            }
        };
        let live: Vec<Photo> = self
            .profile_photos_with_saved(profile, saved)
            .into_iter()
            .filter(|p| !p.proposed && !p.private)
            .collect();
        if live.is_empty() {
            return None;
        }
        let mut counts = Vec::new();
        for kind in PhotoKind::ORDER {
            let n = live.iter().filter(|p| p.kind == kind).count();
            if n > 0 {
                counts.push(kind.count_label(n));
            }
        }
        // A rule's and a reference's picture has its id on its own line further up. Only
        // saved pictures have no line of their own.
        let saved: Vec<&str> = live
            .iter()
            .filter(|p| p.is_saved)
            .take(12)
            .map(|p| p.id.as_str())
            .collect();
        let saved = if saved.is_empty() {
            String::new()
        } else {
            format!(" Saved pictures: get {}.", saved.join(" "))
        };
        Some(format!(
            "Photos: {}. Open the few that fit the work, not all.{saved}",
            counts.join(", "),
        ))
    }
}
