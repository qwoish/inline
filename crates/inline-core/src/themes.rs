//! Theme files: a name, Night or Day, and the colours it changes
//! from that built-in. Text size isn't a theme's: it stays one setting, so switching between a
//! Night and a Day theme never resizes the app.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::{Error, Result};

/// Every colour a theme may set, by the palette's own names.
pub const THEME_COLOURS: [&str; 20] = [
    "bar",
    "shell",
    "well",
    "paper",
    "surface",
    "surface_hi",
    "lift",
    "float",
    "control",
    "control_hi",
    "edge",
    "line",
    "line_strong",
    "text",
    "ink",
    "muted",
    "accent",
    "on_accent",
    "danger",
    "badge",
];

/// The themes that come with Inline besides Night and Day: file name and text.
pub const EXAMPLE_THEMES: [(&str, &str); 4] = [
    (
        "graphite.toml",
        "name = \"Graphite\"\nmode = \"night\"\n\n# A step lighter than Night, for long sessions.\n[colours]\nbar = \"#222222\"\nshell = \"#1A1A1A\"\nwell = \"#141414\"\npaper = \"#1F1F1F\"\nsurface = \"#202020\"\nsurface_hi = \"#2A2A2A\"\nlift = \"#2F2F2F\"\nfloat = \"#242424\"\ncontrol = \"#353535\"\ncontrol_hi = \"#404040\"\nline = \"#FFFFFF17\"\nink = \"#D9D9D9\"\nmuted = \"#ABABAB\"\n",
    ),
    (
        "black.toml",
        "name = \"Black\"\nmode = \"night\"\n\n# True black, for OLED screens.\n[colours]\nbar = \"#0A0A0A\"\nshell = \"#000000\"\nwell = \"#000000\"\npaper = \"#0A0A0A\"\nsurface = \"#0C0C0C\"\nsurface_hi = \"#181818\"\nlift = \"#1C1C1C\"\nfloat = \"#111111\"\ncontrol = \"#222222\"\ncontrol_hi = \"#2E2E2E\"\n",
    ),
    (
        "mist.toml",
        "name = \"Mist\"\nmode = \"day\"\n\n# Softer than Day: less glare.\n[colours]\nbar = \"#E4E4E4\"\nshell = \"#EFEFEF\"\nwell = \"#E6E6E5\"\npaper = \"#F7F7F7\"\nsurface = \"#F7F7F7\"\nsurface_hi = \"#EAEAEA\"\nlift = \"#F7F7F7\"\nfloat = \"#F7F7F7\"\ncontrol = \"#F7F7F7\"\ncontrol_hi = \"#ECECEC\"\nline = \"#0000001A\"\ntext = \"#1C1C1C\"\nink = \"#383838\"\nmuted = \"#595959\"\n",
    ),
    (
        "sky.toml",
        "name = \"Sky\"\nmode = \"day\"\n\n# Day with a blue main button.\n[colours]\naccent = \"#1F63D8\"\non_accent = \"#FFFFFF\"\n",
    ),
];

/// What a theme file says, written out: for making a new theme from one in use.
pub fn theme_text(name: &str, night: bool, colours: &[(&str, u32)]) -> String {
    let mut out = format!(
        "name = {}\nmode = \"{}\"\n\n# Change any colour, or take a line out to use {}'s.\n[colours]\n",
        toml::Value::String(name.to_string()),
        if night { "night" } else { "day" },
        if night { "Night" } else { "Day" },
    );
    for (k, v) in colours {
        if v & 0xFF == 0xFF {
            out.push_str(&format!("{k} = \"#{:06X}\"\n", v >> 8));
        } else {
            out.push_str(&format!("{k} = \"#{v:08X}\"\n"));
        }
    }
    out
}

/// The themes that come with Inline, then the ones in `dir`. One in `dir` with the same name
/// and mode as an example takes its place, so a copy you changed is the one used.
pub fn all_themes(dir: &Path) -> Vec<ThemeEntry> {
    let mine = read_themes(dir);
    let same = |a: &Theme, b: &Theme| a.night == b.night && a.name.eq_ignore_ascii_case(&b.name);
    let mut out: Vec<ThemeEntry> = EXAMPLE_THEMES
        .iter()
        .map(|(file, text)| ThemeEntry {
            path: PathBuf::from(file),
            theme: parse_theme(text).map_err(|e| e.to_string()),
        })
        .filter(|e| {
            let Ok(ex) = &e.theme else { return true };
            !mine
                .iter()
                .any(|m| m.theme.as_ref().is_ok_and(|t| same(t, ex)))
        })
        .collect();
    out.extend(mine);
    out
}

/// Makes a new theme file in `dir` from `colours`, named "My Night" (or "My Night 2" …) so
/// it's clear of every name in `taken` and every file there. Returns its name and path.
pub fn make_theme_file(
    dir: &Path,
    night: bool,
    colours: &[(&str, u32)],
    taken: &[String],
) -> Result<(String, PathBuf)> {
    fs::create_dir_all(dir).map_err(|e| Error::io(dir.display(), e))?;
    let word = if night { "Night" } else { "Day" };
    let (name, path) = (1..1000)
        .map(|n| {
            let name = if n == 1 {
                format!("My {word}")
            } else {
                format!("My {word} {n}")
            };
            let file = dir.join(format!("{}.toml", name.to_lowercase().replace(' ', "-")));
            (name, file)
        })
        .find(|(name, file)| !taken.iter().any(|t| t.eq_ignore_ascii_case(name)) && !file.exists())
        .ok_or_else(|| Error::Invalid(format!("There are too many themes called My {word}.")))?;
    fs::write(&path, theme_text(&name, night, colours))
        .map_err(|e| Error::io(path.display(), e))?;
    Ok((name, path))
}

/// A theme as its file says it.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub name: String,
    /// A Night theme starts from Night's colours, a Day theme from Day's.
    pub night: bool,
    /// The colours it changes, as `0xRRGGBBAA`.
    pub colours: BTreeMap<String, u32>,
}

/// One file in the themes folder: the theme, or why it can't be used.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeEntry {
    pub path: PathBuf,
    pub theme: std::result::Result<Theme, String>,
}

impl ThemeEntry {
    /// The name to show: the theme's own, else the file's.
    pub fn name(&self) -> String {
        match &self.theme {
            Ok(t) => t.name.clone(),
            Err(_) => self
                .path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }
}

/// Reads a theme file's text.
pub fn parse_theme(text: &str) -> Result<Theme> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct File {
        name: String,
        mode: String,
        #[serde(default)]
        colours: BTreeMap<String, String>,
    }
    let f: File = toml::from_str(text).map_err(|e| Error::Invalid(toml_error(text, &e)))?;
    let name = f.name.trim().to_string();
    if name.is_empty() {
        return Err(Error::Invalid("The theme needs a name.".into()));
    }
    let night = match f.mode.trim().to_ascii_lowercase().as_str() {
        "night" => true,
        "day" => false,
        other => {
            return Err(Error::Invalid(format!(
                "mode is \"{other}\": it's \"night\" or \"day\"."
            )));
        }
    };
    let mut colours = BTreeMap::new();
    for (key, value) in f.colours {
        if !THEME_COLOURS.contains(&key.as_str()) {
            return Err(Error::Invalid(format!(
                "There's no colour called \"{key}\". The names are {}.",
                THEME_COLOURS.join(", ")
            )));
        }
        let c = parse_colour(&value).ok_or_else(|| {
            Error::Invalid(format!(
                "{key} is \"{value}\": a colour is written #RGB, #RRGGBB or #RRGGBBAA."
            ))
        })?;
        colours.insert(key, c);
    }
    Ok(Theme {
        name,
        night,
        colours,
    })
}

/// `#RGB`, `#RRGGBB` or `#RRGGBBAA` as `0xRRGGBBAA`.
pub fn parse_colour(s: &str) -> Option<u32> {
    let hex = s.trim().strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        3 => {
            let (r, g, b) = ((v >> 8) & 0xF, (v >> 4) & 0xF, v & 0xF);
            Some((r * 17) << 24 | (g * 17) << 16 | (b * 17) << 8 | 0xFF)
        }
        6 => Some(v << 8 | 0xFF),
        8 => Some(v),
        _ => None,
    }
}

/// What TOML said, with the line it's on.
fn toml_error(text: &str, e: &toml::de::Error) -> String {
    let what = e.message().trim_end_matches('.').to_string();
    match e.span() {
        Some(span) => {
            let line = text[..span.start.min(text.len())].matches('\n').count() + 1;
            format!("Line {line}: {what}.")
        }
        None => format!("{what}."),
    }
}

/// Every `*.toml` in `dir`, by name. A folder that isn't there has none.
pub fn read_themes(dir: &Path) -> Vec<ThemeEntry> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<ThemeEntry> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("toml"))
        })
        .map(|path| {
            let theme = fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|t| parse_theme(&t).map_err(|e| e.to_string()));
            ThemeEntry { path, theme }
        })
        .collect();
    out.sort_by_key(|e| (e.name().to_lowercase(), e.path.clone()));
    // Two files with one name for one mode can't both be picked by name: the later one says so.
    for i in 1..out.len() {
        let clash = match &out[i].theme {
            Ok(t) => out[..i].iter().any(|e| {
                e.theme
                    .as_ref()
                    .is_ok_and(|u| u.night == t.night && u.name.eq_ignore_ascii_case(&t.name))
            }),
            Err(_) => false,
        };
        if clash {
            let name = out[i].name();
            out[i].theme = Err(format!(
                "Another theme file is already called \"{name}\". Give this one another name."
            ));
        }
    }
    out
}

/// How far apart two colours read, 1 to 21 (WCAG). `fg` may be see-through; it's laid on `bg`.
pub fn contrast(fg: u32, bg: u32) -> f32 {
    let lum = |c: u32| {
        let ch = |shift: u32| {
            let v = ((c >> shift) & 0xFF) as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(24) + 0.7152 * ch(16) + 0.0722 * ch(8)
    };
    let a = (fg & 0xFF) as f32 / 255.0;
    let mix = |shift: u32| {
        let f = ((fg >> shift) & 0xFF) as f32;
        let b = ((bg >> shift) & 0xFF) as f32;
        ((f * a + b * (1.0 - a)).round() as u32) << shift
    };
    let laid = mix(24) | mix(16) | mix(8) | 0xFF;
    let (x, y) = (lum(laid), lum(bg | 0xFF));
    let (hi, lo) = if x > y { (x, y) } else { (y, x) };
    (hi + 0.05) / (lo + 0.05)
}

/// What would be hard to read in a whole palette (every name in [`THEME_COLOURS`]).
pub fn theme_warnings(colours: &BTreeMap<String, u32>) -> Vec<String> {
    const PAIRS: [(&str, &str, f32, &str); 6] = [
        ("text", "shell", 4.5, "Text on the page"),
        ("text", "surface", 4.5, "Text on cards"),
        ("ink", "paper", 4.5, "A note's words"),
        ("muted", "shell", 3.0, "Quiet text on the page"),
        ("on_accent", "accent", 4.5, "Words on the main buttons"),
        ("text", "bar", 4.5, "The sidebar's words"),
    ];
    PAIRS
        .iter()
        .filter_map(|(fg, bg, need, what)| {
            let ratio = contrast(*colours.get(*fg)?, *colours.get(*bg)?);
            (ratio < *need).then(|| format!("{what} would be hard to read ({ratio:.1} to 1)."))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_reads_its_colours_and_says_what_is_wrong() {
        let t = parse_theme(
            "name = \"Slate\"\nmode = \"Night\"\n[colours]\naccent = \"#4C8DFF\"\nedge = \"#FFFFFF12\"\ntext = \"#eee\"\n",
        )
        .unwrap();
        assert_eq!(t.name, "Slate");
        assert!(t.night);
        assert_eq!(t.colours["accent"], 0x4C8DFFFF);
        assert_eq!(t.colours["edge"], 0xFFFFFF12);
        assert_eq!(t.colours["text"], 0xEEEEEEFF);

        let e = parse_theme("name = \"X\"\nmode = \"night\"\n[colours]\nbackground = \"#000\"\n")
            .unwrap_err()
            .to_string();
        assert!(e.contains("no colour called \"background\""), "{e}");
        let e = parse_theme("name = \"X\"\nmode = \"night\"\n[colours]\ntext = \"white\"\n")
            .unwrap_err()
            .to_string();
        assert!(e.contains("#RRGGBB"), "{e}");
        let e = parse_theme("name = \"X\"\nmode = \"dusk\"\n")
            .unwrap_err()
            .to_string();
        assert!(e.contains("\"night\" or \"day\""), "{e}");
        let e = parse_theme("name = \"X\"\n\nmode = night\n")
            .unwrap_err()
            .to_string();
        assert!(e.starts_with("Line 3:"), "{e}");
        assert!(parse_colour("#12345").is_none());
        assert!(parse_colour("123456").is_none());
    }

    #[test]
    fn hard_to_read_colours_are_warned_about() {
        assert!((contrast(0x000000FF, 0xFFFFFFFF) - 21.0).abs() < 0.01);
        assert!((contrast(0x777777FF, 0x777777FF) - 1.0).abs() < 0.01);
        // See-through white on black reads as the grey it makes.
        assert!((contrast(0xFFFFFF80, 0x000000FF) - contrast(0x808080FF, 0x000000FF)).abs() < 0.05);

        let mut c: BTreeMap<String, u32> = THEME_COLOURS
            .iter()
            .map(|k| (k.to_string(), 0x101010FF))
            .collect();
        for k in ["text", "ink", "muted", "accent"] {
            c.insert(k.into(), 0xEDEDEDFF);
        }
        c.insert("on_accent".into(), 0x121212FF);
        assert!(theme_warnings(&c).is_empty());
        c.insert("muted".into(), 0x333333FF);
        assert_eq!(
            theme_warnings(&c),
            ["Quiet text on the page would be hard to read (1.5 to 1)."]
        );
    }

    #[test]
    fn the_examples_read_and_a_written_theme_reads_back() {
        for (file, text) in EXAMPLE_THEMES {
            let t = parse_theme(text).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert_eq!(file, format!("{}.toml", t.name.to_lowercase()));
        }
        let text = theme_text(
            "My \"Night\"",
            true,
            &[("accent", 0x1F63D8FF), ("edge", 0xFFFFFF12)],
        );
        let t = parse_theme(&text).unwrap();
        assert_eq!(t.name, "My \"Night\"");
        assert!(t.night);
        assert_eq!(t.colours["accent"], 0x1F63D8FF);
        assert_eq!(t.colours["edge"], 0xFFFFFF12);

        // Your own Sky takes the example's place; the others stay.
        let tmp = tempfile::tempdir().unwrap();
        fs::write(
            tmp.path().join("sky.toml"),
            "name = \"Sky\"\nmode = \"day\"\n",
        )
        .unwrap();
        let all = all_themes(tmp.path());
        let names: Vec<String> = all.iter().map(ThemeEntry::name).collect();
        assert_eq!(names, ["Graphite", "Black", "Mist", "Sky"]);
        assert!(all[3].path.starts_with(tmp.path()));
        // A Night theme called Mist leaves the Day Mist alone.
        fs::write(
            tmp.path().join("mist.toml"),
            "name = \"Mist\"\nmode = \"night\"\n",
        )
        .unwrap();
        let all = all_themes(tmp.path());
        let mists: Vec<bool> = all
            .iter()
            .filter_map(|e| e.theme.as_ref().ok())
            .filter(|t| t.name == "Mist")
            .map(|t| t.night)
            .collect();
        assert_eq!(mists.len(), 2);
        assert!(mists.contains(&true) && mists.contains(&false));

        // Making a theme picks a free name and writes a file that reads back.
        let taken = vec!["My Night".to_string()];
        let (name, path) =
            make_theme_file(tmp.path(), true, &[("accent", 0x1F63D8FF)], &taken).unwrap();
        assert_eq!(name, "My Night 2");
        let t = parse_theme(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!((t.name.as_str(), t.night), ("My Night 2", true));
        let (again, _) = make_theme_file(tmp.path(), true, &[], &taken).unwrap();
        assert_eq!(again, "My Night 3");
    }

    #[test]
    fn the_themes_folder_lists_good_and_broken_files_by_name() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(
            tmp.path().join("b.toml"),
            "name = \"Zinc\"\nmode = \"day\"\n",
        )
        .unwrap();
        fs::write(
            tmp.path().join("a.toml"),
            "name = \"Ash\"\nmode = \"night\"\n",
        )
        .unwrap();
        fs::write(tmp.path().join("broken.toml"), "name = \"Q\"\n").unwrap();
        fs::write(
            tmp.path().join("zz-ash.toml"),
            "name = \"ash\"\nmode = \"night\"\n",
        )
        .unwrap();
        fs::write(tmp.path().join("notes.txt"), "not a theme").unwrap();
        let all = read_themes(tmp.path());
        let names: Vec<String> = all.iter().map(ThemeEntry::name).collect();
        assert_eq!(names, ["Ash", "zz-ash", "broken", "Zinc"]);
        assert!(
            all[1]
                .theme
                .as_ref()
                .unwrap_err()
                .contains("already called \"ash\"")
        );
        assert!(all[2].theme.as_ref().unwrap_err().contains("mode"));
        assert!(read_themes(&tmp.path().join("none")).is_empty());
    }
}
