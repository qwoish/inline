//! What the Ghost shows and how: the picture or the script that floats over other apps. The
//! choices are this PC's; the script itself is in the vault with everything else you write.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::store::Change;
use crate::{Error, Result, Vault};

/// How solid it may be: any fainter and it can't be found again.
pub const FAINTEST: f32 = 0.1;
/// The picture's height, as a share of the display's.
const SMALLEST: f32 = 0.1;
/// The script's letters, in px.
const TEXT: (f32, f32) = (18.0, 64.0);
/// Lines of it a minute.
const PACE: (f32, f32) = (6.0, 70.0);
/// The script's width, in px.
const WIDTH: (f32, f32) = (320.0, 1100.0);
/// How many lines of the script show at once.
pub const LINES: f32 = 5.0;
/// Space between the script's lines, by its letters' size.
pub const LEADING: f32 = 1.4;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GhostKind {
    #[default]
    Picture,
    Script,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GhostChoices {
    pub kind: GhostKind,
    pub picture: Option<PathBuf>,
    /// How solid the picture is, to 1.
    pub solid: f32,
    pub size: f32,
    /// Clicks reach what's under the picture.
    pub through: bool,
    /// Recordings and screenshots don't have it.
    pub left_out: bool,
    pub text: f32,
    pub pace: f32,
    pub width: f32,
    /// How solid the script's paper is. Its words always are.
    pub paper: f32,
    /// Where each was, on the desktop.
    pub picture_at: Option<(i32, i32)>,
    pub script_at: Option<(i32, i32)>,
}

impl Default for GhostChoices {
    fn default() -> Self {
        Self {
            kind: GhostKind::Picture,
            picture: None,
            solid: 0.5,
            size: 0.5,
            through: false,
            left_out: true,
            text: 30.0,
            pace: 24.0,
            width: 640.0,
            paper: 0.75,
            picture_at: None,
            script_at: None,
        }
    }
}

/// A slider on its page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GhostSlider {
    Solid,
    Size,
    Text,
    Pace,
    Width,
    Paper,
}

impl GhostSlider {
    fn ends(self) -> (f32, f32) {
        match self {
            GhostSlider::Solid => (FAINTEST, 1.0),
            GhostSlider::Size => (SMALLEST, 1.0),
            GhostSlider::Text => TEXT,
            GhostSlider::Pace => PACE,
            GhostSlider::Width => WIDTH,
            GhostSlider::Paper => (0.0, 1.0),
        }
    }
}

impl GhostChoices {
    fn value(&mut self, s: GhostSlider) -> &mut f32 {
        match s {
            GhostSlider::Solid => &mut self.solid,
            GhostSlider::Size => &mut self.size,
            GhostSlider::Text => &mut self.text,
            GhostSlider::Pace => &mut self.pace,
            GhostSlider::Width => &mut self.width,
            GhostSlider::Paper => &mut self.paper,
        }
    }

    /// Where a slider stands, from 0 to 1.
    pub fn at(&self, s: GhostSlider) -> f32 {
        let (from, to) = s.ends();
        ((*self.clone().value(s) - from) / (to - from)).clamp(0.0, 1.0)
    }

    /// Puts a slider there, from 0 to 1.
    pub fn slide(&mut self, s: GhostSlider, at: f32) {
        let (from, to) = s.ends();
        *self.value(s) = from + (to - from) * at.clamp(0.0, 1.0);
    }

    /// What a slider's at, in words.
    pub fn words(&self, s: GhostSlider) -> String {
        let v = *self.clone().value(s);
        match s {
            GhostSlider::Solid | GhostSlider::Size | GhostSlider::Paper => {
                format!("{:.0}%", v * 100.0)
            }
            GhostSlider::Text | GhostSlider::Width => format!("{v:.0}"),
            GhostSlider::Pace => format!("{v:.0} lines a minute"),
        }
    }

    /// Reads them. A file that's missing or broken gives the ones it starts with.
    pub fn read(file: &Path) -> Self {
        let mut c: Self = fs::read(file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        for s in [
            GhostSlider::Solid,
            GhostSlider::Size,
            GhostSlider::Text,
            GhostSlider::Pace,
            GhostSlider::Width,
            GhostSlider::Paper,
        ] {
            let at = c.at(s);
            c.slide(s, if at.is_finite() { at } else { 0.5 });
        }
        c
    }

    pub fn save(&self, file: &Path) -> Result<()> {
        let text = serde_json::to_vec_pretty(self)
            .map_err(|e| Error::Invalid(format!("Couldn't write the Ghost's choices: {e}")))?;
        crate::util::cache_write(file, &text)
    }

    /// The picture's size in px, on a display with this much room.
    pub fn picture_size(&self, picture: (u32, u32), room: (f32, f32)) -> (f32, f32) {
        let (w, h) = (picture.0.max(1) as f32, picture.1.max(1) as f32);
        let by = (room.1 * self.size / h).min(room.0 / w);
        ((w * by).max(24.0), (h * by).max(24.0))
    }

    /// The height of a line of the script, in px.
    pub fn line(&self) -> f32 {
        (self.text * LEADING).round()
    }

    /// How far the script moves in this many seconds, in px.
    pub fn moved(&self, seconds: f32) -> f32 {
        self.pace / 60.0 * self.line() * seconds
    }
}

/// Where the script is: in the plugin's own folder of the vault.
const SCRIPT: &str = "plugins/ghost/data/script.md";

impl Vault {
    /// The script. Empty when there's none yet.
    pub fn ghost_script(&self) -> Result<String> {
        match fs::read(self.path(SCRIPT)) {
            Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(Error::io(SCRIPT, e)),
        }
    }

    /// Saves the script. What was there before, yours or someone else's, is in History.
    pub fn save_ghost_script(&self, text: &str) -> Result<()> {
        let lock = self.write_lock()?;
        self.commit_locked(
            &lock,
            "save_script",
            vec![],
            vec!["plugin:ghost".into()],
            vec![Change::write(SCRIPT, text)],
            None,
        )
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slider_goes_there_and_back() {
        let mut c = GhostChoices::default();
        c.slide(GhostSlider::Solid, 0.0);
        assert_eq!(c.solid, FAINTEST, "it never vanishes");
        c.slide(GhostSlider::Text, 0.5);
        assert_eq!(c.text, 41.0);
        assert!((c.at(GhostSlider::Text) - 0.5).abs() < 0.001);
        assert_eq!(c.words(GhostSlider::Solid), "10%");
    }

    #[test]
    fn a_picture_keeps_its_shape_and_fits() {
        let mut c = GhostChoices::default();
        assert_eq!(
            c.picture_size((400, 200), (1920.0, 1000.0)),
            (1000.0, 500.0)
        );
        c.size = 1.0;
        let (w, h) = c.picture_size((4000, 1000), (1920.0, 1000.0));
        assert_eq!((w, h), (1920.0, 480.0));
    }

    #[test]
    fn a_broken_file_gives_good_choices() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a").join("ghost.json");
        assert_eq!(GhostChoices::read(&file), GhostChoices::default());
        let c = GhostChoices {
            picture_at: Some((-300, 40)),
            ..GhostChoices::default()
        };
        c.save(&file).unwrap();
        assert_eq!(GhostChoices::read(&file), c);
        fs::write(&file, r#"{"solid":-4,"text":900}"#).unwrap();
        let c = GhostChoices::read(&file);
        assert_eq!((c.solid, c.text), (FAINTEST, 64.0));
    }

    #[test]
    fn a_script_changed_by_something_else_is_in_history() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        assert_eq!(vault.ghost_script().unwrap(), "");
        vault.save_ghost_script("Mine").unwrap();
        fs::write(vault.path(SCRIPT), "Theirs").unwrap();
        assert_eq!(vault.ghost_script().unwrap(), "Theirs");
        vault.save_ghost_script("Mine again").unwrap();
        vault.undo(None).unwrap();
        assert_eq!(vault.ghost_script().unwrap(), "Theirs");
    }

    #[test]
    fn a_script_moves_by_its_lines() {
        let c = GhostChoices {
            text: 20.0,
            pace: 60.0,
            ..GhostChoices::default()
        };
        assert_eq!(c.moved(1.0), c.line());
    }
}
