//! What the Recorder remembers, and where its clips are. The recording itself is
//! inline-record's; clips are plain MP4s in your Videos folder, not in the vault, so a vault
//! kept with Git never carries them.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// The frame rates to pick from.
pub const FRAME_RATES: [u32; 3] = [30, 60, 120];
/// Seconds to count down before it starts; 0 starts at once.
pub const COUNTDOWNS: [u32; 3] = [0, 3, 10];

/// A program picked for its sound, or to leave out: how Windows calls it, and its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickedApp {
    pub exe: String,
    pub name: String,
}

/// How the next recording is made. Changed while one runs, it's changed there too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingChoices {
    /// Windows' name for the display; the main one if it isn't there.
    pub display: String,
    pub fps: u32,
    pub countdown: u32,
    /// Everything you hear; otherwise only `sound_from`.
    pub everything: bool,
    pub sound_from: Vec<PickedApp>,
    pub microphone: bool,
    /// Programs left out of the picture.
    pub hidden: Vec<PickedApp>,
}

impl Default for RecordingChoices {
    fn default() -> Self {
        Self {
            display: String::new(),
            fps: 60,
            countdown: 0,
            everything: true,
            sound_from: Vec::new(),
            microphone: false,
            hidden: Vec::new(),
        }
    }
}

/// Takes the program out of the list, or adds it.
fn flip(list: &mut Vec<PickedApp>, app: &PickedApp) {
    let before = list.len();
    list.retain(|a| a.exe != app.exe);
    if list.len() == before {
        list.push(app.clone());
    }
}

impl RecordingChoices {
    /// Reads them; anything missing or odd is as Inline starts.
    pub fn read(file: &Path) -> Self {
        let mut c: Self = std::fs::read_to_string(file)
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default();
        if !FRAME_RATES.contains(&c.fps) {
            c.fps = Self::default().fps;
        }
        if !COUNTDOWNS.contains(&c.countdown) {
            c.countdown = Self::default().countdown;
        }
        c
    }

    pub fn write(&self, file: &Path) -> Result<()> {
        let text = toml::to_string(self).map_err(|e| Error::Invalid(e.to_string()))?;
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| Error::io(dir.display(), e))?;
        }
        std::fs::write(file, text).map_err(|e| Error::io(file.display(), e))
    }

    /// Everything you hear, on or off. Off with no program picked is silence.
    pub fn flip_everything(&mut self) {
        self.everything = !self.everything;
        if self.everything {
            self.sound_from.clear();
        }
    }

    /// One program's sound. Picking one means only the picked ones are heard.
    pub fn flip_sound(&mut self, app: &PickedApp) {
        self.everything = false;
        flip(&mut self.sound_from, app);
    }

    pub fn flip_hidden(&mut self, app: &PickedApp) {
        flip(&mut self.hidden, app);
    }

    /// The sound in a few words: `Chrome, Spotify`.
    pub fn sound_words(&self) -> String {
        let mut all: Vec<&str> = match self.everything {
            true => vec!["Everything"],
            false => self.sound_from.iter().map(|a| a.name.as_str()).collect(),
        };
        if self.microphone {
            all.push("Microphone");
        }
        few(&all, "None")
    }

    pub fn hidden_words(&self) -> String {
        let all: Vec<&str> = self.hidden.iter().map(|a| a.name.as_str()).collect();
        few(&all, "Nothing")
    }

    pub fn countdown_words(&self) -> String {
        match self.countdown {
            0 => "Off".into(),
            n => format!("{n} seconds"),
        }
    }
}

/// Two names, then how many more.
fn few(all: &[&str], none: &str) -> String {
    match all {
        [] => none.into(),
        [a] => (*a).into(),
        [a, b] => format!("{a}, {b}"),
        [a, rest @ ..] => format!("{a} and {} more", rest.len()),
    }
}

/// One clip in the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    pub path: PathBuf,
    /// Its file's name without `.mp4`.
    pub name: String,
    pub made: SystemTime,
    pub bytes: u64,
}

impl Recording {
    /// The clip in this file. None when it isn't an MP4.
    pub fn of(path: &Path) -> Option<Self> {
        path.extension().filter(|x| x.eq_ignore_ascii_case("mp4"))?;
        let meta = path.metadata().ok().filter(|m| m.is_file())?;
        Some(Self {
            name: path.file_stem()?.to_string_lossy().into_owned(),
            made: meta.modified().ok()?,
            bytes: meta.len(),
            path: path.to_path_buf(),
        })
    }
}

/// The clips in a folder, newest first. No folder is no clips.
pub fn recordings(folder: &Path) -> Vec<Recording> {
    let mut all: Vec<Recording> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Recording::of(&e.path()))
        .collect();
    all.sort_by(|a, b| b.made.cmp(&a.made).then_with(|| b.name.cmp(&a.name)));
    all
}

/// A file for a new clip: `Recording 2026-12-22 14.05.mp4`, numbered if that's there already.
pub fn new_recording(folder: &Path, when: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(folder).map_err(|e| Error::io(folder.display(), e))?;
    let name = |n: u32| match n {
        1 => format!("Recording {when}.mp4"),
        n => format!("Recording {when} ({n}).mp4"),
    };
    (1..10_000)
        .map(|n| folder.join(name(n)))
        .find(|p| !p.exists())
        .ok_or_else(|| Error::Invalid("There are too many recordings from this minute.".into()))
}

/// A clip's name without the ` cut` or ` cut 2` it ends in, if it does.
fn without_cut(name: &str) -> &str {
    let plain = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let numbered = plain
        .strip_suffix(" cut ")
        .filter(|_| plain.len() < name.len());
    let of = numbered.or_else(|| name.strip_suffix(" cut"));
    of.filter(|n| !n.trim().is_empty()).unwrap_or(name)
}

/// A file for what's left of a clip after cutting: `Recording 2026-12-22 14.05 cut.mp4` beside
/// it, numbered if that's there already.
pub fn cut_recording(of: &Path) -> Result<PathBuf> {
    let name = of.file_stem().map(|n| n.to_string_lossy().into_owned());
    let name = name.unwrap_or_else(|| "Recording".into());
    // One cut from a cut isn't called `cut cut`.
    let name = without_cut(&name);
    (1..10_000)
        .map(|n| match n {
            1 => of.with_file_name(format!("{name} cut.mp4")),
            n => of.with_file_name(format!("{name} cut {n}.mp4")),
        })
        .find(|p| !p.exists())
        .ok_or_else(|| Error::Invalid("There are too many cuts of this one.".into()))
}

/// Where removed clips wait inside the folder, by the day they were removed.
pub const REMOVED: &str = "Removed";
/// How long they wait before they go to the Recycle Bin.
pub const REMOVED_DAYS: i64 = 30;

/// Another name for a clip, in the same folder. Gives its new place.
pub fn rename_recording(of: &Path, name: &str) -> Result<PathBuf> {
    let name = crate::util::one_line(name);
    let name = name.trim_end_matches(['.', ' ']);
    let name = match name.len().checked_sub(4).and_then(|at| name.get(at..)) {
        Some(end) if end.eq_ignore_ascii_case(".mp4") => name[..name.len() - 4].trim_end(),
        _ => name,
    };
    if name.is_empty() {
        return Err(Error::Invalid("Give the recording a name.".into()));
    }
    if name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
        || name.chars().any(char::is_control)
    {
        return Err(Error::Invalid(
            "Windows doesn't allow < > : \" / \\ | ? * in a file's name.".into(),
        ));
    }
    if name.chars().count() > 120 {
        return Err(Error::Invalid("That name is too long.".into()));
    }
    let to = of.with_file_name(format!("{name}.mp4"));
    if to == of {
        return Ok(to);
    }
    // The same name with other capitals is the same file to Windows.
    let same = to.to_string_lossy().to_lowercase() == of.to_string_lossy().to_lowercase();
    if to.exists() && !same {
        return Err(Error::Conflict(format!(
            "There's already a recording called {name}."
        )));
    }
    std::fs::rename(of, &to).map_err(|e| in_use(of, e))?;
    Ok(to)
}

fn in_use(file: &Path, e: std::io::Error) -> Error {
    match e.raw_os_error() {
        Some(32) => {
            Error::Invalid("Another program has it open. Close it there and try again.".into())
        }
        _ => Error::io(file.display(), e),
    }
}

/// Moves a clip out of the list, to where it waits for [`REMOVED_DAYS`]. Gives where it is.
pub fn remove_recording(of: &Path, today: &str) -> Result<PathBuf> {
    let (Some(folder), Some(stem)) = (of.parent(), of.file_stem()) else {
        return Err(Error::Invalid("That isn't a recording.".into()));
    };
    let to = folder.join(REMOVED).join(today);
    std::fs::create_dir_all(&to).map_err(|e| Error::io(to.display(), e))?;
    move_to_free(of, &to, &stem.to_string_lossy())
}

/// Puts a removed clip back. Gives where it is.
pub fn restore_recording(of: &Path) -> Result<PathBuf> {
    let folder = of.parent().and_then(Path::parent).and_then(Path::parent);
    let (Some(folder), Some(stem)) = (folder, of.file_stem()) else {
        return Err(Error::Invalid("That isn't a recording.".into()));
    };
    let back = move_to_free(of, folder, &stem.to_string_lossy())?;
    // Only goes when nothing is left in it.
    if let Some(day) = of.parent() {
        let _ = std::fs::remove_dir(day);
    }
    Ok(back)
}

fn move_to_free(of: &Path, folder: &Path, stem: &str) -> Result<PathBuf> {
    let to = (1..10_000)
        .map(|n| match n {
            1 => folder.join(format!("{stem}.mp4")),
            n => folder.join(format!("{stem} ({n}).mp4")),
        })
        .find(|p| !p.exists())
        .ok_or_else(|| Error::Invalid("There are too many of this name.".into()))?;
    std::fs::rename(of, &to).map_err(|e| in_use(of, e))?;
    Ok(to)
}

/// A clip that was removed and can come back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedRecording {
    pub clip: Recording,
    /// `YYYY-MM-DD`.
    pub day: String,
}

/// The clips removed lately, the last day first.
pub fn removed_recordings(folder: &Path) -> Vec<RemovedRecording> {
    let mut all: Vec<RemovedRecording> = std::fs::read_dir(folder.join(REMOVED))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            Some((
                crate::util::check_day(&e.file_name().to_string_lossy())?,
                e.path(),
            ))
        })
        .flat_map(|(day, path)| {
            recordings(&path)
                .into_iter()
                .map(move |clip| RemovedRecording {
                    clip,
                    day: day.clone(),
                })
        })
        .collect();
    all.sort_by(|a, b| b.day.cmp(&a.day));
    all
}

/// Of the removed clips, those that waited long enough.
pub fn removed_too_long(folder: &Path, today: &str) -> Vec<PathBuf> {
    removed_recordings(folder)
        .into_iter()
        .filter(|r| crate::util::days_between(&r.day, today).is_some_and(|d| d > REMOVED_DAYS))
        .map(|r| r.clip.path)
        .collect()
}

/// How long an MP4 is, in seconds, from its own header. None when it can't be told.
pub fn mp4_seconds(path: &Path) -> Option<f64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let mut end = file.metadata().ok()?.len();
    let mut at = 0u64;
    // Boxes, one after another: a size, a name, what's in it. `moov` holds `mvhd`.
    for _ in 0..256 {
        if at + 8 > end {
            return None;
        }
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut head = [0u8; 16];
        file.read_exact(&mut head[..8]).ok()?;
        let name = [head[4], head[5], head[6], head[7]];
        let short = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as u64;
        let (start, size) = match short {
            1 => {
                file.read_exact(&mut head[8..]).ok()?;
                (at + 16, u64::from_be_bytes(head[8..].try_into().ok()?))
            }
            0 => (at + 8, end - at),
            n => (at + 8, n),
        };
        if size < 8 || at.checked_add(size)? > end {
            return None;
        }
        match &name {
            b"moov" => (at, end) = (start, at + size),
            b"mvhd" => {
                file.seek(SeekFrom::Start(start)).ok()?;
                let mut b = [0u8; 32];
                file.read_exact(&mut b).ok()?;
                let four = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
                let (steps, long) = match b[0] {
                    1 => (four(20), (four(24) as u64) << 32 | four(28) as u64),
                    _ => (four(12), four(16) as u64),
                };
                return (steps > 0).then(|| long as f64 / steps as f64);
            }
            _ => at += size,
        }
    }
    None
}

/// Seconds as a player shows them: `0:16`, `1:02:05`.
pub fn clock_words(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// How big a file is, as people say it: `12 MB`.
pub fn size_words(bytes: u64) -> String {
    let mb = bytes as f64 / 1_000_000.0;
    match mb {
        m if m >= 1000.0 => format!("{:.1} GB", m / 1000.0),
        m if m >= 10.0 => format!("{m:.0} MB"),
        m => format!("{:.1} MB", m.max(0.1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str) -> PickedApp {
        PickedApp {
            exe: format!("{}.exe", name.to_lowercase()),
            name: name.into(),
        }
    }

    #[test]
    fn choices_are_kept_and_odd_ones_put_right() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("data/recorder.toml");
        assert_eq!(RecordingChoices::read(&file), RecordingChoices::default());
        let mut c = RecordingChoices {
            fps: 120,
            countdown: 10,
            ..Default::default()
        };
        c.flip_hidden(&app("Discord"));
        c.write(&file).unwrap();
        assert_eq!(RecordingChoices::read(&file), c);
        std::fs::write(&file, "fps = 7\ncountdown = 99\nmicrophone = true\n").unwrap();
        let odd = RecordingChoices::read(&file);
        assert_eq!((odd.fps, odd.countdown, odd.microphone), (60, 0, true));
    }

    #[test]
    fn picking_a_program_s_sound_leaves_everything() {
        let mut c = RecordingChoices::default();
        assert_eq!(c.sound_words(), "Everything");
        c.flip_sound(&app("Chrome"));
        assert_eq!(c.sound_words(), "Chrome");
        c.flip_sound(&app("Spotify"));
        c.microphone = true;
        assert_eq!(c.sound_words(), "Chrome and 2 more");
        c.microphone = false;
        c.flip_sound(&app("Chrome"));
        c.flip_sound(&app("Spotify"));
        assert_eq!(c.sound_words(), "None");
        c.flip_everything();
        assert!(c.everything && c.sound_from.is_empty());
        assert_eq!(c.hidden_words(), "Nothing");
    }

    #[test]
    fn a_cut_goes_beside_the_first_file() {
        let tmp = tempfile::tempdir().unwrap();
        let first = tmp.path().join("Recording 2026-12-22 14.05.mp4");
        let a = cut_recording(&first).unwrap();
        assert!(a.ends_with("Recording 2026-12-22 14.05 cut.mp4"));
        std::fs::write(&a, b"x").unwrap();
        let b = cut_recording(&a).unwrap();
        assert!(b.ends_with("Recording 2026-12-22 14.05 cut 2.mp4"));
        let named = |n: &str| super::without_cut(n).to_string();
        assert_eq!(named("Wood cutting demo"), "Wood cutting demo");
        assert_eq!(named("Boss fight cut 12"), "Boss fight");
        assert_eq!(named("Level 2"), "Level 2");
    }

    #[test]
    fn a_video_s_length_comes_from_its_header() {
        let boxed = |name: &[u8; 4], inside: &[u8]| {
            let mut b = (inside.len() as u32 + 8).to_be_bytes().to_vec();
            b.extend(name);
            b.extend(inside);
            b
        };
        let mut head = vec![0u8; 12];
        head.extend(1000u32.to_be_bytes());
        head.extend(16_500u32.to_be_bytes());
        head.extend([0; 80]);
        let mut file = boxed(b"ftyp", b"isom0000");
        file.extend(boxed(b"mdat", &[7; 300]));
        file.extend(boxed(b"moov", &boxed(b"mvhd", &head)));
        let tmp = tempfile::tempdir().unwrap();
        let at = tmp.path().join("a.mp4");
        std::fs::write(&at, &file).unwrap();
        assert_eq!(mp4_seconds(&at), Some(16.5));
        // One that stops halfway, and one that isn't a video.
        std::fs::write(&at, &file[..200]).unwrap();
        assert_eq!(mp4_seconds(&at), None);
        std::fs::write(&at, b"hello there, no boxes").unwrap();
        assert_eq!(mp4_seconds(&at), None);
        assert_eq!(clock_words(16.9), "0:16");
        assert_eq!(clock_words(3725.0), "1:02:05");
    }

    #[test]
    fn a_clip_gets_another_name_and_only_a_good_one() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("Recording 2026-12-22 14.05.mp4");
        std::fs::write(&a, b"one").unwrap();
        std::fs::write(tmp.path().join("Taken.mp4"), b"two").unwrap();
        for bad in ["", "  ", "a/b", "what?", "Taken", "..."] {
            assert!(rename_recording(&a, bad).is_err(), "{bad:?}");
        }
        let b = rename_recording(&a, " Boss fight.mp4 ").unwrap();
        assert!(b.ends_with("Boss fight.mp4") && b.is_file() && !a.exists());
        let c = rename_recording(&b, "boss fight").unwrap();
        assert_eq!(recordings(tmp.path())[0].bytes, 3);
        assert!(c.ends_with("boss fight.mp4"));
    }

    #[test]
    fn a_removed_clip_waits_and_comes_back() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let a = dir.join("Boss fight.mp4");
        std::fs::write(&a, b"one").unwrap();
        let gone = remove_recording(&a, "2026-11-20").unwrap();
        assert!(recordings(dir).is_empty() && gone.is_file());
        assert_eq!(removed_recordings(dir)[0].day, "2026-11-20");
        assert!(removed_too_long(dir, "2026-12-20").is_empty());
        assert_eq!(
            removed_too_long(dir, "2026-12-21"),
            std::slice::from_ref(&gone)
        );
        // One made since keeps its name.
        std::fs::write(&a, b"other").unwrap();
        let back = restore_recording(&gone).unwrap();
        assert!(back.ends_with("Boss fight (2).mp4"));
        assert!(removed_recordings(dir).is_empty());
        assert!(!dir.join("Removed/2026-11-20").exists());
    }

    #[test]
    fn clips_are_newest_first_and_never_written_over() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Inline");
        assert!(recordings(&dir).is_empty());
        let a = new_recording(&dir, "2026-12-22 14.05").unwrap();
        std::fs::write(&a, b"one").unwrap();
        let b = new_recording(&dir, "2026-12-22 14.05").unwrap();
        assert_ne!(a, b);
        std::fs::write(&b, b"three").unwrap();
        std::fs::write(dir.join("notes.txt"), b"no").unwrap();
        let old = SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&a)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let all = recordings(&dir);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].path, b);
        assert_eq!(all[1].name, "Recording 2026-12-22 14.05");
        assert_eq!(size_words(12_400_000), "12 MB");
    }
}
