//! Previews for tool screens: a video's length and a strip of its frames, so a range field
//! can be picked by eye. Made with ffprobe and ffmpeg when they're on PATH; the plugins
//! that take videos need them anyway. Cached by file, size and time, so a preview is made
//! once.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::Serialize;

use crate::plugin_run::{Ran, find_on_path, run_with_limit};
use crate::{Error, Result};

const FRAMES: usize = 12;
const FRAME_WIDTH: u32 = 960;
const LIMIT: Duration = Duration::from_secs(20);

/// A video's length and frames spread evenly through it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VideoPreview {
    pub seconds: f64,
    /// JPEGs in time order; frame `i` is at `seconds * (i + 0.5) / frames.len()`.
    pub frames: Vec<PathBuf>,
}

/// The preview of a video, made with ffmpeg and kept in Inline's cache.
pub fn video_preview(video: &Path) -> Result<VideoPreview> {
    let meta = fs::metadata(video).map_err(|e| Error::io(video.display(), e))?;
    let stamp = format!(
        "{}|{}|{:?}|{FRAME_WIDTH}",
        crate::util::absolute(video).display(),
        meta.len(),
        meta.modified().ok()
    );
    let key = &crate::store::sha256_hex(stamp.as_bytes())[..16];
    let dir = crate::plugin_run::cache_root().join("previews").join(key);
    let length_file = dir.join("seconds.txt");
    let frame = |i: usize| dir.join(format!("frame-{i:02}.jpg"));
    if let Ok(t) = fs::read_to_string(&length_file)
        && let Ok(seconds) = t.trim().parse::<f64>()
        && (0..FRAMES).all(|i| frame(i).is_file())
    {
        return Ok(VideoPreview {
            seconds,
            frames: (0..FRAMES).map(frame).collect(),
        });
    }
    let (Some(ffprobe), Some(ffmpeg)) = (find_on_path("ffprobe"), find_on_path("ffmpeg")) else {
        return Err(Error::NotFound(
            "Showing a video needs ffmpeg, which isn't on this PC.".into(),
        ));
    };
    fs::create_dir_all(&dir).map_err(|e| Error::io(dir.display(), e))?;
    let mut probe = Command::new(ffprobe);
    probe
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(video)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::util::no_window(&mut probe);
    let out = run(probe)?;
    let seconds = String::from_utf8_lossy(&out)
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|s| s.is_finite() && *s > 0.0)
        .ok_or_else(|| Error::Invalid("That file isn't a video ffmpeg can read.".into()))?;
    for i in 0..FRAMES {
        let at = seconds * (i as f64 + 0.5) / FRAMES as f64;
        let mut cmd = Command::new(&ffmpeg);
        cmd.args(["-v", "error", "-y", "-ss", &format!("{at:.3}"), "-i"])
            .arg(video)
            .args([
                "-frames:v",
                "1",
                "-vf",
                &format!("scale={FRAME_WIDTH}:-2"),
                "-q:v",
                "4",
            ])
            .arg(frame(i))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::util::no_window(&mut cmd);
        run(cmd)?;
        if !frame(i).is_file() {
            return Err(Error::Invalid(
                "ffmpeg couldn't take frames from that video.".into(),
            ));
        }
    }
    let _ = fs::write(&length_file, format!("{seconds}"));
    Ok(VideoPreview {
        seconds,
        frames: (0..FRAMES).map(frame).collect(),
    })
}

/// A clip reference is about one movement, not a film.
const CLIP_SECONDS: f64 = 60.0;
const CLIP_BYTES: u64 = 100 * 1024 * 1024;
const CLIP_FRAMES: usize = 24;

/// A video as a reference: the file itself, and a picture of its frames for agents.
pub(crate) struct ClipStrip {
    pub video: Vec<u8>,
    pub ext: String,
    /// JPEG: frames left to right, then down.
    pub strip: Vec<u8>,
    seconds: f64,
    across: usize,
    timed: bool,
}

impl ClipStrip {
    pub fn length_words(&self) -> String {
        format!("{:.1} seconds", self.seconds)
    }

    /// How to read the picture.
    pub fn words(&self) -> String {
        let times = if self.timed {
            "Each has its time in seconds in its corner.".to_string()
        } else {
            let every = self.seconds / CLIP_FRAMES as f64;
            format!("They are {every:.2} s apart, the first at 0.")
        };
        format!(
            "The picture is a clip of {}: up to {CLIP_FRAMES} frames, {} in a row, left to right, then down. {times} \
             The clip itself is beside it; take more frames from it with ffmpeg when you need them.",
            self.length_words(),
            self.across
        )
    }
}

/// Whether this is a video, by its name.
pub fn is_clip(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["mp4", "m4v", "mov", "webm", "mkv"]
            .iter()
            .any(|x| e.eq_ignore_ascii_case(x))
    })
}

/// Reads a video for [`Vault::add_reference`](crate::Vault::add_reference).
pub(crate) fn clip_strip(video: &Path) -> Result<ClipStrip> {
    let meta = fs::metadata(video).map_err(|e| Error::io(video.display(), e))?;
    let too_long = || {
        Error::Invalid(
            "A clip can be a minute and 100 MB at most. Cut it to the part you mean first.".into(),
        )
    };
    if meta.len() > CLIP_BYTES {
        return Err(too_long());
    }
    let look = video_preview(video)?;
    if look.seconds > CLIP_SECONDS {
        return Err(too_long());
    }
    let Some(ffmpeg) = find_on_path("ffmpeg") else {
        return Err(Error::NotFound(
            "Keeping a clip needs ffmpeg, which isn't on this PC.".into(),
        ));
    };
    let tall = look
        .frames
        .first()
        .and_then(|f| crate::markup::image_size(f).ok())
        .is_some_and(|(w, h)| h > w);
    let (across, down, wide) = if tall { (8, 3, 240) } else { (6, 4, 320) };
    let out = crate::plugin_run::cache_root()
        .join("previews")
        .join(format!("{}.jpg", crate::util::new_id()));
    let every = CLIP_FRAMES as f64 / look.seconds;
    let make = |time: &str| {
        // The time is written on before frames are left out, so it's each frame's own.
        let mut cmd = Command::new(&ffmpeg);
        cmd.args(["-v", "error", "-y", "-i"])
            .arg(video)
            .args([
                "-vf",
                &format!("scale={wide}:-2,{time}fps={every:.5},tile={across}x{down}:padding=4"),
                "-frames:v",
                "1",
                "-q:v",
                "3",
            ])
            .arg(&out)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::util::no_window(&mut cmd);
        run_for(cmd, LIMIT * 3)
    };
    // An ffmpeg without letters in it still gives the frames.
    let timed = time_filter().is_some_and(|t| make(&t).is_ok());
    if !timed {
        make("")?;
    }
    let strip = fs::read(&out).map_err(|e| Error::io(out.display(), e));
    let _ = fs::remove_file(&out);
    Ok(ClipStrip {
        video: fs::read(video).map_err(|e| Error::io(video.display(), e))?,
        ext: video
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_else(|| "mp4".into()),
        strip: strip?,
        seconds: look.seconds,
        across,
        timed,
    })
}

/// Draws the time of a frame in its corner, such as `1.27`. None without Windows' fonts.
fn time_filter() -> Option<String> {
    let font = PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts/arial.ttf");
    let file = font
        .is_file()
        .then(|| font.to_string_lossy().into_owned())?;
    let file = file.replace('\\', "/").replace(':', "\\:");
    Some(format!(
        "drawtext=fontfile='{file}':fontsize=18:fontcolor=white:box=1:boxcolor=black@0.7:\
         boxborderw=4:x=6:y=6:\
         text='%{{eif\\:trunc(t)\\:d}}.%{{eif\\:mod(trunc(t*100)\\,100)\\:d\\:2}}',"
    ))
}

fn run(cmd: Command) -> Result<Vec<u8>> {
    run_for(cmd, LIMIT)
}

fn run_for(cmd: Command, limit: Duration) -> Result<Vec<u8>> {
    match run_with_limit(cmd, limit) {
        Ok(f) if f.success => Ok(f.stdout),
        Ok(f) => Err(Error::Invalid(format!(
            "ffmpeg couldn't read that video: {}",
            crate::util::truncate(String::from_utf8_lossy(&f.stderr).trim(), 300)
        ))),
        Err(Ran::Spawn(e)) => Err(Error::Invalid(format!("Couldn't start ffmpeg: {e}"))),
        Err(Ran::TimedOut) => Err(Error::Invalid(
            "ffmpeg took too long to read that video.".into(),
        )),
    }
}
