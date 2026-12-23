//! The Clipboard view's copied images, kept in
//! `<vault>/plugins/clipboard/data/` as `<date>-<time>-<hash>.<ext>`, newest last by name.
//! The same image copied twice is kept once.

use std::fs;
use std::path::PathBuf;

use serde::Serialize;

use crate::store::Change;
use crate::{BoardEdit, BoardEdited, Error, ImageInput, NewNode, NewSaved, Result, Vault, What};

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
        self.remove_clips(&[name]).map(|_| ())
    }

    /// Removes several at once, as one change: its id, which one Undo takes back.
    pub fn remove_clips(&self, names: &[&str]) -> Result<String> {
        if let Some(gone) = names.iter().find(|n| clip(self, n).is_none()) {
            return Err(Error::NotFound(format!(
                "There's no kept image called {gone}."
            )));
        }
        if names.is_empty() {
            return Err(Error::Invalid("Pick a picture first.".into()));
        }
        let lock = self.write_lock()?;
        self.commit_locked(
            &lock,
            "remove_clip",
            vec![],
            names.iter().map(|n| format!("clip:{n}")).collect(),
            names
                .iter()
                .map(|n| Change::delete(format!("{CLIPS_REL}/{n}")))
                .collect(),
            None,
        )
    }

    /// Puts copied pictures on a board: each is kept in Saved, so it stays there when the
    /// copy goes, and they stand in rows under what's on the board already. The board's own
    /// change can be undone at once.
    pub fn clips_to_board(&self, names: &[&str], board: &str) -> Result<BoardEdited> {
        let on = self.find_board(board)?;
        let mut add = Vec::new();
        for name in names {
            let c = clip(self, name)
                .ok_or_else(|| Error::NotFound(format!("There's no kept image called {name}.")))?;
            let size = crate::markup::image_size(&c.path).ok();
            add.push((self.save_clip(&c)?.id, size));
        }
        self.rows_on_board(&on, add)
    }

    /// The board pictures are drawn on, made the first time.
    fn drawings(&self) -> Result<crate::Board> {
        const NAME: &str = "Drawings";
        let found = self
            .boards()
            .into_iter()
            .find(|b| b.about.is_none() && b.title.eq_ignore_ascii_case(NAME));
        match found {
            Some(b) => self.find_board(&b.slug),
            None => self.new_board(NAME, None, None),
        }
    }

    /// Puts a picture that's in Inline on the board Drawings, once, to draw on it there.
    /// Says which board and which thing on it.
    pub fn draw_on_item(&self, id: &str) -> Result<(String, String)> {
        let on = self.drawings()?;
        let is = |n: &&crate::BoardNode| {
            let item = n.item.as_deref();
            item.is_some_and(|i| i.eq_ignore_ascii_case(id))
        };
        if let Some(n) = on.nodes.iter().find(is) {
            return Ok((on.slug.clone(), n.id.clone()));
        }
        let done = self.picked_to_board(&[id.to_string()], &on.slug)?;
        let node = done.ids.into_iter().flatten().next();
        node.map(|n| (on.slug, n))
            .ok_or_else(|| Error::NotFound("That picture isn't there any more.".into()))
    }

    /// The same with a copied picture, which is kept in Saved the first time.
    pub fn draw_on_clip(&self, name: &str) -> Result<(String, String)> {
        let c = clip(self, name)
            .ok_or_else(|| Error::NotFound(format!("There's no kept image called {name}.")))?;
        let on = self.drawings()?;
        let title = c.title();
        let known = self
            .board_things(&on)
            .into_values()
            .find(|t| t.title == title);
        let id = match known {
            Some(t) => t.id,
            None => self.save_clip(&c)?.id,
        };
        self.draw_on_item(&id)
    }

    /// Puts things that are in Inline on a board, in rows under what's on it, as one change.
    /// What's on it already is left out.
    pub fn picked_to_board(&self, ids: &[String], board: &str) -> Result<BoardEdited> {
        let edits = self.edits_for_picked(ids, board)?;
        self.edit_board(&self.find_board(board)?.slug, edits)
    }

    /// The edits that would do it, for a board that's open to make them itself.
    pub fn edits_for_picked(&self, ids: &[String], board: &str) -> Result<Vec<BoardEdit>> {
        let on = self.find_board(board)?;
        let there = on.item_ids();
        let add: Vec<String> = ids
            .iter()
            .filter(|i| !there.iter().any(|t| t.eq_ignore_ascii_case(i)))
            .cloned()
            .collect();
        let things = self.things(&add);
        let add = add
            .into_iter()
            .map(|id| {
                let size = things
                    .get(&id.to_ascii_uppercase())
                    .filter(|t| t.url.is_none() && !t.note)
                    .and_then(|t| crate::markup::image_size(t.path.as_ref()?).ok());
                (id, size)
            })
            .collect();
        Ok(Self::rows_under(&on, add))
    }

    fn rows_on_board(
        &self,
        on: &crate::Board,
        add: Vec<(String, Option<(u32, u32)>)>,
    ) -> Result<BoardEdited> {
        self.edit_board(&on.slug, Self::rows_under(on, add))
    }

    /// Items with their pictures' sizes, in rows of one height under what's on the board. One
    /// with no picture keeps its own size.
    fn rows_under(on: &crate::Board, add: Vec<(String, Option<(u32, u32)>)>) -> Vec<BoardEdit> {
        const HIGH: f64 = 240.0;
        const ROW: f64 = 1200.0;
        const GAP: f64 = 24.0;
        let left = on.nodes.iter().map(|n| n.x).min().unwrap_or(0) as f64;
        let under = on.nodes.iter().map(|n| n.bottom()).max();
        let (mut x, mut y) = (left, under.map_or(0.0, |b| b as f64 + 50.0));
        let mut adds = Vec::new();
        for (id, size) in add {
            let (w, h) = size.map_or((300.0, 96.0), |(w, h)| {
                let (w, h) = (w.max(1) as f64, h.max(1) as f64);
                let wide = (HIGH * w / h).clamp(80.0, 640.0);
                (wide, wide * h / w)
            });
            if x > left && x + w > left + ROW {
                (x, y) = (left, y + HIGH + GAP);
            }
            adds.push(BoardEdit::Add(
                NewNode::new(What::Item(id)).at(x, y).size(w, h),
            ));
            x += w + GAP;
        }
        adds
    }

    /// Keeps a copied picture in Saved, named by when it was copied.
    pub fn save_clip(&self, clip: &Clip) -> Result<crate::Saved> {
        self.save_item(NewSaved {
            title: Some(clip.title()),
            image: Some(ImageInput::Path(clip.path.clone())),
            ..Default::default()
        })
    }
}

impl Clip {
    /// What it's called once it's kept somewhere: `Copied 2026-12-17 09.42`, in UTC.
    pub fn title(&self) -> String {
        format!(
            "Copied {} {}",
            &self.at[..10],
            self.at[11..16].replace(':', ".")
        )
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
