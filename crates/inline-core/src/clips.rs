//! The Clipboard view's copied images, kept in
//! `<vault>/plugins/clipboard/data/` as `<date>-<time>-<hash>.<ext>`, newest last by name.
//! The same image copied twice is kept once.

use std::fs;
use std::path::PathBuf;

use serde::Serialize;

use crate::store::Change;
use crate::{Error, Result, Vault};

const CLIPS_REL: &str = "plugins/clipboard/data";
/// The biggest image kept: a screenshot of several 4K screens fits.
const MAX_CLIP_BYTES: usize = 64 << 20;

/// A kept image.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Clip {
    /// Its file name, which is also how to remove it.
    pub name: String,
    pub path: PathBuf,
    /// When it was copied, in UTC, such as `2026-12-17T09:42:11Z`.
    pub at: String,
}

impl Vault {
    /// Keeps a copied image. Returns the clip, which is the one already kept if this image
    /// was copied before.
    pub fn keep_clip(&self, bytes: &[u8]) -> Result<Clip> {
        let Some((ext, _)) = crate::util::image_ext(bytes) else {
            return Err(Error::Invalid(
                "That isn't an image Inline can keep.".into(),
            ));
        };
        if bytes.len() > MAX_CLIP_BYTES {
            return Err(Error::Invalid("That image is too big to keep.".into()));
        }
        let hash = &crate::store::sha256_hex(bytes)[..12];
        let lock = self.write_lock()?;
        if let Some(c) = self
            .clips()
            .into_iter()
            .find(|c| clip_hash(&c.name) == Some(hash))
        {
            return Ok(c);
        }
        let now = crate::util::now_rfc3339();
        let name = format!(
            "{}-{}{}{}-{hash}.{ext}",
            &now[..10],
            &now[11..13],
            &now[14..16],
            &now[17..19]
        );
        self.commit_locked(
            &lock,
            "keep_clip",
            vec![],
            vec![format!("clip:{name}")],
            vec![Change::write(format!("{CLIPS_REL}/{name}"), bytes.to_vec()).if_unchanged(None)],
            None,
        )?;
        Ok(clip(self, &name).unwrap_or(Clip {
            path: self.root().join(CLIPS_REL).join(&name),
            at: now,
            name,
        }))
    }

    /// Every kept image, newest first.
    pub fn clips(&self) -> Vec<Clip> {
        let Ok(entries) = fs::read_dir(self.root().join(CLIPS_REL)) else {
            return Vec::new();
        };
        let mut out: Vec<Clip> = entries
            .flatten()
            .filter_map(|e| clip(self, e.file_name().to_str()?))
            .collect();
        out.sort_by(|a, b| b.name.cmp(&a.name));
        out
    }

    /// Removes a kept image. Its bytes stay in Inline's history, so it can be undone.
    pub fn remove_clip(&self, name: &str) -> Result<()> {
        if clip(self, name).is_none() {
            return Err(Error::NotFound(format!(
                "There's no kept image called {name}."
            )));
        }
        let lock = self.write_lock()?;
        self.commit_locked(
            &lock,
            "remove_clip",
            vec![],
            vec![format!("clip:{name}")],
            vec![Change::delete(format!("{CLIPS_REL}/{name}"))],
            None,
        )?;
        Ok(())
    }
}

/// `2026-12-17-094211-<hash>.png` as a clip, if the name is one Inline wrote.
fn clip(v: &Vault, name: &str) -> Option<Clip> {
    let (stem, ext) = name.rsplit_once('.')?;
    let b = stem.as_bytes();
    let digits =
        |r: std::ops::Range<usize>| b.get(r).is_some_and(|s| s.iter().all(u8::is_ascii_digit));
    let ok = stem.len() == 30
        && digits(0..4)
        && b[4] == b'-'
        && digits(5..7)
        && b[7] == b'-'
        && digits(8..10)
        && b[10] == b'-'
        && digits(11..17)
        && b[17] == b'-'
        && stem[18..].bytes().all(|c| c.is_ascii_hexdigit())
        && matches!(ext, "png" | "jpg" | "gif" | "webp");
    let path = v.root().join(CLIPS_REL).join(name);
    (ok && path.is_file()).then(|| Clip {
        at: format!(
            "{}T{}:{}:{}Z",
            &stem[..10],
            &stem[11..13],
            &stem[13..15],
            &stem[15..17]
        ),
        name: name.to_string(),
        path,
    })
}

fn clip_hash(name: &str) -> Option<&str> {
    name.rsplit_once('.')
        .map(|(s, _)| s)
        .and_then(|s| s.get(18..))
}
