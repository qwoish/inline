//! The pictures that can stand for a profile or a project: its references, what the user
//! likes there, and what's on its board. Never what they dislike.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::Serialize;

use crate::{Note, PhotoKind, Profile, Target, Vault};

/// What can stand for one place.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Cover {
    /// Newest first, each once.
    pub pictures: Vec<PathBuf>,
    /// Another profile's: one inside this one, which has none of its own.
    pub borrowed: bool,
}

impl Vault {
    /// Covers for every place that has any, by `profile:<name>` or `project:<name>`.
    /// `profiles` and `saved` are what's already read. Reads the projects' boards.
    pub fn covers(&self, profiles: &[Profile], saved: &[Note]) -> HashMap<String, Cover> {
        let mut out: HashMap<String, Cover> = HashMap::new();
        for p in profiles {
            let photos = self
                .profile_photos_with_saved(p, saved)
                .into_iter()
                .filter(|ph| ph.kind != PhotoKind::Disliked)
                .map(|ph| (ph.id, ph.image_path));
            add(&mut out, &Target::Profile(p.name.clone()), photos.collect());
        }
        // One without pictures shows those of the profiles inside it.
        for p in profiles {
            let own = Target::Profile(p.name.clone()).to_string();
            if out.contains_key(&own) {
                continue;
            }
            let inside = format!("{own}/");
            let mut from: Vec<_> = out
                .iter()
                .filter(|(k, c)| k.starts_with(&inside) && !c.borrowed)
                .collect();
            from.sort_by(|a, b| a.0.cmp(b.0));
            let pictures: Vec<PathBuf> = from
                .into_iter()
                .flat_map(|(_, c)| c.pictures.iter().cloned())
                .collect();
            if !pictures.is_empty() {
                let borrowed = true;
                out.insert(own, Cover { pictures, borrowed });
            }
        }
        let mut projects: HashMap<String, Vec<(String, PathBuf)>> = HashMap::new();
        for b in self.boards() {
            let Some(about) = b.about.filter(|a| a.starts_with("project:")) else {
                continue;
            };
            let Ok(board) = self.find_board(&b.slug) else {
                continue;
            };
            let things = self.board_things(&board).into_values();
            projects
                .entry(about)
                .or_default()
                .extend(things.filter(|t| !t.note).filter_map(|t| {
                    let path = t.path?;
                    Some((t.id, path))
                }));
        }
        for n in saved {
            if let Some(t @ Target::Project(_)) = n.about()
                && n.saved_kind() == Some(crate::SavedKind::Picture)
                && let Some(path) = self
                    .note_parts(n)
                    .into_iter()
                    .flat_map(|part| part.images)
                    .next()
            {
                let of = projects.entry(t.to_string()).or_default();
                of.push((n.id.clone(), path));
            }
        }
        for (about, pictures) in projects {
            if let Ok(t) = Target::parse(&about) {
                add(&mut out, &t, pictures);
            }
        }
        out
    }
}

/// Ids carry the time they were made, so sorting by them is sorting by age.
fn add(out: &mut HashMap<String, Cover>, of: &Target, mut found: Vec<(String, PathBuf)>) {
    found.sort_by(|a, b| b.0.cmp(&a.0));
    let mut pictures: Vec<PathBuf> = Vec::new();
    for (_, path) in found {
        if !pictures.contains(&path) && path.is_file() {
            pictures.push(path);
        }
    }
    if !pictures.is_empty() {
        let borrowed = false;
        out.insert(of.to_string(), Cover { pictures, borrowed });
    }
}
