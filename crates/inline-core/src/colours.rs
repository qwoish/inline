//! The colours you picked off the screen, in `<vault>/colours.toml`: what each is called and
//! the project it's for. A project's own are named to every agent that starts in it.

use std::fs;

use serde::{Deserialize, Serialize};

use crate::store::{Change, sha256_hex};
use crate::util::{one_line, truncate};
use crate::{Error, Project, Result, Vault};

pub(crate) const FILE: &str = "colours.toml";
const TOP: &str = "# The colours you picked, as Inline's Colours page shows them.\n\n";
/// How many of a project's colours agents are told at the start.
const TOLD: usize = 16;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Colour {
    #[serde(default)]
    pub id: String,
    /// `#E5484D`
    pub hex: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The project it's for, by its folder's name in the vault.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(flatten)]
    other: toml::Table,
}

impl Colour {
    /// Red, green and blue.
    pub fn parts(&self) -> [u8; 3] {
        read_hex(&self.hex).unwrap_or_default()
    }

    /// `rgb(229, 72, 77)`
    pub fn rgb_words(&self) -> String {
        let [r, g, b] = self.parts();
        format!("rgb({r}, {g}, {b})")
    }

    /// As a Roblox script writes it.
    pub fn roblox_words(&self) -> String {
        let [r, g, b] = self.parts();
        format!("Color3.fromRGB({r}, {g}, {b})")
    }
}

/// `#E5484D`, `e5484d` or `#e4d` as red, green and blue.
pub fn read_hex(text: &str) -> Option<[u8; 3]> {
    let h = text.trim().trim_start_matches('#');
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    match h.len() {
        6 => Some([(n >> 16) as u8, (n >> 8) as u8, n as u8]),
        3 => Some([
            (n >> 8 & 15) as u8 * 17,
            (n >> 4 & 15) as u8 * 17,
            (n & 15) as u8 * 17,
        ]),
        _ => None,
    }
}

pub fn write_hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

#[derive(Default, Serialize, Deserialize)]
struct Picked {
    #[serde(default)]
    colour: Vec<Colour>,
    #[serde(flatten)]
    other: toml::Table,
}

/// The file's text as Inline writes it, for one put together by an undo (`lists.rs`).
pub(crate) fn rewrite(text: &str) -> Option<String> {
    let all: Picked = toml::from_str(text).ok()?;
    Some(format!("{TOP}{}", toml::to_string_pretty(&all).ok()?))
}

impl Vault {
    fn colour_box(&self) -> Result<(Picked, Option<String>)> {
        let path = self.root().join(FILE);
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Picked::default(), None));
            }
            Err(e) => return Err(Error::io(path.display(), e)),
        };
        let all = toml::from_str(&text).map_err(|e| {
            Error::Invalid(format!(
                "Inline can't read {}: {}",
                path.display(),
                one_line(e.message())
            ))
        })?;
        Ok((all, Some(sha256_hex(text.as_bytes()))))
    }

    /// Every colour, the newest first.
    pub fn colours(&self) -> Result<Vec<Colour>> {
        let mut all = self.colour_box()?.0.colour;
        all.retain(|c| read_hex(&c.hex).is_some());
        all.reverse();
        Ok(all)
    }

    fn change_colours(
        &self,
        what: &str,
        item: &str,
        f: impl FnOnce(&mut Vec<Colour>) -> Result<()>,
    ) -> Result<String> {
        let lock = self.write_lock()?;
        let (mut all, was) = self.colour_box()?;
        f(&mut all.colour)?;
        let text = toml::to_string_pretty(&all)
            .map_err(|e| Error::Invalid(format!("Couldn't write your colours: {e}")))?;
        let change = Change::write(FILE, format!("{TOP}{text}")).if_unchanged(was);
        let items = vec![format!("colour:{item}")];
        self.commit_locked(&lock, what, vec![], items, vec![change], None)
    }

    /// Keeps a colour. One you have for the same project comes to the front instead of being
    /// there twice.
    pub fn keep_colour(&self, rgb: [u8; 3], project: Option<&str>) -> Result<Colour> {
        let project = match project {
            Some(p) => Some(self.project(p)?.name),
            None => None,
        };
        let hex = write_hex(rgb);
        let mut kept = Colour {
            id: crate::util::new_id(),
            hex: hex.clone(),
            project,
            ..Colour::default()
        };
        self.change_colours("keep_colour", &hex, |all| {
            let same = |c: &Colour| c.hex.eq_ignore_ascii_case(&hex) && c.project == kept.project;
            if let Some(i) = all.iter().position(same) {
                kept = all.remove(i);
            }
            all.push(kept.clone());
            Ok(())
        })?;
        Ok(kept)
    }

    /// Changes what one is called or the project it's for. Returns what `undo` takes.
    pub fn change_colour(&self, colour: &Colour) -> Result<String> {
        let mut c = colour.clone();
        c.name = truncate(&one_line(c.name.trim()), 60);
        if let Some(p) = &c.project {
            c.project = Some(self.project(p)?.name);
        }
        self.change_colours("edit_colour", &c.hex.clone(), |all| {
            let i = all
                .iter()
                .position(|o| o.id == c.id)
                .ok_or_else(|| Error::NotFound("That colour isn't there any more.".into()))?;
            all[i] = c;
            Ok(())
        })
    }

    /// Removes one. Returns what `undo` takes to bring it back.
    pub fn remove_colour(&self, id: &str) -> Result<String> {
        let all = self.colour_box()?.0.colour;
        let hex = all
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.hex.clone())
            .ok_or_else(|| Error::NotFound("That colour isn't there any more.".into()))?;
        self.change_colours("remove_colour", &hex, |all| {
            all.retain(|c| c.id != id);
            Ok(())
        })
    }

    /// The line a project says about its colours. A file that can't be read never gets in the
    /// way of the project.
    pub(crate) fn colour_line(&self, project: &Project) -> String {
        let mine: Vec<String> = self
            .colours()
            .unwrap_or_default()
            .into_iter()
            .filter(|c| c.project.as_deref() == Some(project.name.as_str()))
            .take(TOLD)
            .map(|c| match c.name.is_empty() {
                true => c.hex,
                false => format!("{} {}", c.name, c.hex),
            })
            .collect();
        match mine.is_empty() {
            true => String::new(),
            false => format!("Colours the user picked for it: {}.\n", mine.join(", ")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_read_and_written() {
        assert_eq!(read_hex(" #e5484d"), Some([229, 72, 77]));
        assert_eq!(read_hex("fa0"), Some([255, 170, 0]));
        for bad in ["", "#12", "#12345", "blue", "+12345", "#1234567"] {
            assert_eq!(read_hex(bad), None, "{bad}");
        }
        assert_eq!(write_hex([229, 72, 7]), "#E54807");
    }

    #[test]
    fn colours_are_kept_named_and_told_to_agents() {
        let dir = tempfile::tempdir().unwrap();
        let v = Vault::open(dir.path()).unwrap();
        fs::create_dir_all(v.root().join("projects")).unwrap();
        fs::write(
            v.root().join("projects/night-market.md"),
            "---\ntitle: Night Market\n---\nStalls\n",
        )
        .unwrap();
        let red = v.keep_colour([229, 72, 77], Some("night-market")).unwrap();
        v.keep_colour([1, 2, 3], None).unwrap();
        v.keep_colour([229, 72, 77], Some("night-market")).unwrap();
        let all = v.colours().unwrap();
        assert_eq!(all.len(), 2, "the same one isn't kept twice");
        assert_eq!(all[0].id, red.id, "it comes to the front");
        let named = Colour {
            name: "Lantern\n red".into(),
            ..red.clone()
        };
        v.change_colour(&named).unwrap();
        let p = v.project("night-market").unwrap();
        let said = v.project_text(&p);
        assert!(
            said.contains("Colours the user picked for it: Lantern red #E5484D."),
            "{said}"
        );
        assert!(!said.contains("#010203"));
        let undo = v.remove_colour(&red.id).unwrap();
        assert_eq!(v.colours().unwrap().len(), 1);
        v.undo(Some(&undo)).unwrap();
        assert_eq!(v.colours().unwrap().len(), 2);
        assert!(v.keep_colour([0, 0, 0], Some("no-such")).is_err());
    }
}
