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

fn run(cmd: Command) -> Result<Vec<u8>> {
    match run_with_limit(cmd, LIMIT) {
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
