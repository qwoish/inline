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

/// A clip reference shows something, it isn't a film.
const CLIP_SECONDS: f64 = 600.0;
/// One that's bigger is kept as a smaller copy: it's in the vault and in every copy of it.
const CLIP_BYTES: u64 = 100 * 1024 * 1024;
/// How long making that copy may take.
const SMALLER_LIMIT: Duration = Duration::from_secs(600);

/// How many frames agents see: more of a long one.
fn clip_frames(seconds: f64) -> usize {
    if seconds > 60.0 { 48 } else { 24 }
}

/// A video as a reference: the file itself, and a picture of its frames for agents.
pub(crate) struct ClipStrip {
    pub video: Vec<u8>,
    pub ext: String,
    /// JPEG: frames left to right, then down.
    pub strip: Vec<u8>,
    seconds: f64,
    across: usize,
    frames: usize,
    timed: bool,
}

impl ClipStrip {
    pub fn length_words(&self) -> String {
        match self.seconds {
            s if s < 60.0 => format!("{s:.1} seconds"),
            s => {
                let s = s.round() as u64;
                format!("{}:{:02} minutes", s / 60, s % 60)
            }
        }
    }

    /// How to read the picture.
    pub fn words(&self) -> String {
        let times = if self.timed {
            "Each has its time in seconds in its corner.".to_string()
        } else {
            let every = self.seconds / self.frames as f64;
            format!("They are {every:.2} s apart, the first at 0.")
        };
        format!(
            "The picture is a clip of {}: up to {} frames, {} in a row, left to right, then down. {times} \
             The clip itself is beside it; take more frames from it with ffmpeg when you need them.",
            self.length_words(),
            self.frames,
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
    let bytes = fs::metadata(video).map_err(|e| Error::io(video.display(), e))?;
    let look = video_preview(video)?;
    if look.seconds > CLIP_SECONDS {
        return Err(Error::Invalid(format!(
            "That video is {:.0} minutes long, and a reference can be 10 at most. Put it in \
             Videos\\Inline and cut out the part you mean in Saved \u{203A} Recordings.",
            (look.seconds / 60.0).ceil()
        )));
    }
    let Some(ffmpeg) = find_on_path("ffmpeg") else {
        return Err(Error::NotFound(
            "Keeping a clip needs ffmpeg, which isn't on this PC.".into(),
        ));
    };
    let smaller = (bytes.len() > CLIP_BYTES)
        .then(|| smaller_copy(&ffmpeg, video, look.seconds))
        .transpose()?;
    // Everything after this reads the copy that's kept.
    let video = smaller.as_ref().map_or(video, |s| s.0.as_path());
    let tall = look
        .frames
        .first()
        .and_then(|f| crate::markup::image_size(f).ok())
        .is_some_and(|(w, h)| h > w);
    let frames = clip_frames(look.seconds);
    let (across, down, wide) = match (tall, frames > 24) {
        (true, false) => (8, 3, 240),
        (false, false) => (6, 4, 320),
        (true, true) => (12, 4, 180),
        (false, true) => (8, 6, 240),
    };
    let out = crate::plugin_run::cache_root()
        .join("previews")
        .join(format!("{}.jpg", crate::util::new_id()));
    let every = frames as f64 / look.seconds;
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
        run_for(cmd, LIMIT * 9)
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
        frames,
        timed,
    })
}

/// A file that's gone once nothing needs it any more.
struct Passing(PathBuf);

impl Drop for Passing {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// How many kilobits a second a clip this long can have, and how wide or tall its longer side
/// can be, to come out under [`CLIP_BYTES`] and still look right.
fn fits(seconds: f64) -> (u32, u32) {
    let room = CLIP_BYTES as f64 * 0.9 * 8.0 / 1000.0 / seconds.max(1.0);
    let kbits = (room - 128.0).clamp(300.0, 10_000.0) as u32;
    (kbits, if kbits >= 3_000 { 1920 } else { 1280 })
}

/// A copy of a big video that fits in the vault. The video itself stays as it is.
fn smaller_copy(ffmpeg: &Path, video: &Path, seconds: f64) -> Result<Passing> {
    let dir = crate::plugin_run::cache_root().join("previews");
    fs::create_dir_all(&dir).map_err(|e| Error::io(dir.display(), e))?;
    let out = Passing(dir.join(format!("{}.mp4", crate::util::new_id())));
    let (kbits, side) = fits(seconds);
    let make = |encoder: &[&str]| {
        let mut cmd = Command::new(ffmpeg);
        cmd.args(["-v", "error", "-y", "-i"])
            .arg(video)
            .args(["-map", "0:v:0", "-map", "0:a:0?", "-vf"])
            .arg(format!(
                "scale=w='if(gt(iw,ih),min({side},iw),-2)':h='if(gt(iw,ih),-2,min({side},ih))',\
                 scale=trunc(iw/2)*2:trunc(ih/2)*2,format=yuv420p"
            ))
            .args(["-r", "30", "-c:v"])
            .args(encoder)
            .args(["-b:v", &format!("{kbits}k")])
            .args(["-maxrate", &format!("{kbits}k")])
            .args(["-bufsize", &format!("{}k", kbits * 2)])
            .args(["-c:a", "aac", "-b:a", "128k", "-ac", "2"])
            .args(["-movflags", "+faststart"])
            .arg(&out.0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::util::no_window(&mut cmd);
        run_for(cmd, SMALLER_LIMIT)
    };
    // Not every ffmpeg has x264; Windows' own encoder is always there.
    make(&["libx264", "-preset", "veryfast"]).or_else(|_| make(&["h264_mf"]))?;
    Ok(out)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smaller_copy_fits_however_long_the_clip_is() {
        for seconds in [5.0, 60.0, 180.0, 600.0] {
            let (kbits, side) = fits(seconds);
            let bytes = (f64::from(kbits) + 128.0) * 1000.0 / 8.0 * seconds;
            assert!(bytes < CLIP_BYTES as f64, "{seconds} s is {bytes} bytes");
            assert!(kbits >= 1_000 && side >= 1280);
        }
        assert_eq!(fits(30.0), (10_000, 1920));
    }

    /// The real thing, where ffmpeg is: over 100 MB in, a clip that fits out.
    #[test]
    #[ignore = "needs ffmpeg and half a minute"]
    fn a_big_video_is_kept_smaller() {
        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("big.mp4");
        let ffmpeg = find_on_path("ffmpeg").expect("ffmpeg");
        let made = Command::new(&ffmpeg)
            .args(["-v", "error", "-f", "lavfi", "-i"])
            .arg("testsrc2=size=2560x1440:rate=30:duration=95,noise=alls=40:allf=t")
            .args(["-f", "lavfi", "-i", "sine=duration=95"])
            .args([
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-b:v",
                "14M",
                "-c:a",
                "aac",
            ])
            .arg(&big)
            .status()
            .unwrap();
        assert!(made.success());
        assert!(fs::metadata(&big).unwrap().len() > CLIP_BYTES);
        let clip = clip_strip(&big).unwrap();
        assert!((clip.video.len() as u64) < CLIP_BYTES && clip.ext == "mp4");
        assert_eq!(
            (clip.frames, clip.length_words().as_str()),
            (48, "1:35 minutes")
        );
        assert!(clip.strip.starts_with(&[0xFF, 0xD8]));
        fs::write(std::env::temp_dir().join("inline-strip.jpg"), &clip.strip).unwrap();
        assert!(big.exists(), "yours stays as it is");
    }
}
