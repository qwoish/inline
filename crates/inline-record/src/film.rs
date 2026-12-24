//! Reading a recording: its pictures and sound one after another, a strip of stills, and a new
//! file from some of its pieces.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Graphics::Direct3D11::{D3D11_BOX, ID3D11Texture2D};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{GUID, HSTRING, Interface};

use crate::gpu::{Gpu, Texture};
use crate::mp4::{Mp4, kind, start_media_foundation};
use crate::recorder::Picture;
use crate::sound::RATE;
use crate::windows_on_screen::Area;
use crate::{Doing, Error, Result, SECOND};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const SOUND: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

/// A video being read.
pub struct Film {
    reader: IMFSourceReader,
    pub width: u32,
    pub height: u32,
    /// Pictures a second.
    pub fps: f64,
    /// In seconds.
    pub length: f64,
    pub has_sound: bool,
    _manager: IMFDXGIDeviceManager,
}

/// Lets this thread use Media Foundation.
pub(crate) fn begin() -> Result<()> {
    // SAFETY: the thread is ours, and stays in the apartment until it ends.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    start_media_foundation()
}

fn ticks(seconds: f64) -> i64 {
    (seconds * SECOND as f64).round() as i64
}

fn samples(time: i64) -> i64 {
    (time as i128 * RATE as i128 / SECOND as i128) as i64
}

impl Film {
    pub(crate) fn open(gpu: &Gpu, path: &Path) -> Result<Self> {
        begin()?;
        let opened = || -> windows::core::Result<Self> {
            // SAFETY: Media Foundation calls on objects made here; the crate counts references.
            unsafe {
                let (mut token, mut manager) = (0u32, None);
                MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
                let manager = manager.ok_or_else(windows::core::Error::empty)?;
                manager.ResetDevice(&gpu.device, token)?;
                let mut how = None;
                MFCreateAttributes(&mut how, 3)?;
                let how = how.ok_or_else(windows::core::Error::empty)?;
                how.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &manager)?;
                how.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
                how.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
                let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &how)?;

                let own = reader.GetNativeMediaType(VIDEO, 0)?;
                let two = |v: u64| ((v >> 32) as u32, v as u32);
                let (width, height) = two(own.GetUINT64(&MF_MT_FRAME_SIZE)?);
                let (n, d) = own.GetUINT64(&MF_MT_FRAME_RATE).map_or((60, 1), two);
                reader.SetCurrentMediaType(
                    VIDEO,
                    None,
                    &kind(MFMediaType_Video, MFVideoFormat_ARGB32)?,
                )?;
                let sound = || -> windows::core::Result<()> {
                    let pcm = kind(MFMediaType_Audio, MFAudioFormat_PCM)?;
                    pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                    pcm.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
                    pcm.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                    reader.SetCurrentMediaType(SOUND, None, &pcm)
                };
                let has_sound = sound().is_ok();
                let length = reader.GetPresentationAttribute(
                    MF_SOURCE_READER_MEDIASOURCE.0 as u32,
                    &MF_PD_DURATION,
                )?;
                let length = u64::try_from(&length).unwrap_or(0);
                Ok(Self {
                    reader,
                    width,
                    height,
                    fps: n.max(1) as f64 / d.max(1) as f64,
                    length: length as f64 / SECOND as f64,
                    has_sound,
                    _manager: manager,
                })
            }
        };
        opened().map_err(|e| Error(format!("Windows can't open this video: {}", e.message())))
    }

    /// The next thing read comes from here, or from a little before it.
    pub(crate) fn seek(&self, to: i64) -> Result<()> {
        // SAFETY: a time in 100 ns steps, as the empty format says.
        unsafe {
            self.reader
                .SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(to))
        }
        .doing("go to that part of the video")
    }

    fn next(&self, stream: u32) -> Result<Option<(i64, IMFSample)>> {
        loop {
            let (mut flags, mut at, mut sample) = (0u32, 0i64, None);
            // SAFETY: every out value lives here until the call is done.
            unsafe {
                self.reader.ReadSample(
                    stream,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut at),
                    Some(&mut sample),
                )
            }
            .doing("read the video")?;
            if let Some(s) = sample {
                return Ok(Some((at, s)));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(None);
            }
        }
    }

    /// The next picture, and when it comes up.
    pub(crate) fn next_picture(&self) -> Result<Option<(i64, IMFSample)>> {
        self.next(VIDEO)
    }

    /// The next bit of sound, left and right in turn, and when it starts.
    fn next_sound(&self) -> Result<Option<(i64, Vec<i16>)>> {
        let Some((at, sample)) = self.next(SOUND)? else {
            return Ok(None);
        };
        // SAFETY: the bytes are copied out while the buffer is locked.
        let both = unsafe {
            sample.ConvertToContiguousBuffer().and_then(|b| {
                let (mut from, mut len) = (std::ptr::null_mut(), 0u32);
                b.Lock(&mut from, None, Some(&mut len))?;
                let bytes = std::slice::from_raw_parts(from, len as usize);
                let both = bytes.as_chunks::<2>().0.iter();
                let both = both.map(|b| i16::from_le_bytes(*b)).collect();
                b.Unlock()?;
                Ok(both)
            })
        }
        .doing("read the sound")?;
        Ok(Some((at, both)))
    }

    /// Lays a picture that was read on `to`, which is as big as the video.
    pub(crate) fn lay(&self, gpu: &Gpu, sample: &IMFSample, to: &Texture) -> Result<()> {
        let part = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: self.width.min(to.width),
            bottom: self.height.min(to.height),
            back: 1,
        };
        // SAFETY: the copies stay inside both pictures, and memory is only read while locked.
        unsafe {
            let buffer = sample.GetBufferByIndex(0).doing("read the video")?;
            if let Ok(on_card) = buffer.cast::<IMFDXGIBuffer>() {
                let mut raw: Option<ID3D11Texture2D> = None;
                on_card
                    .GetResource(
                        &ID3D11Texture2D::IID,
                        (&mut raw as *mut Option<ID3D11Texture2D>).cast(),
                    )
                    .doing("read the video")?;
                let which = on_card.GetSubresourceIndex().doing("read the video")?;
                if let Some(raw) = raw {
                    gpu.context.CopySubresourceRegion(
                        &to.raw,
                        0,
                        0,
                        0,
                        0,
                        &raw,
                        which,
                        Some(&part),
                    );
                    return Ok(());
                }
            }
            // Without a graphics card that decodes it, it's in ordinary memory.
            let two: IMF2DBuffer = buffer.cast().doing("read the video")?;
            let (mut from, mut row) = (std::ptr::null_mut(), 0i32);
            two.Lock2D(&mut from, &mut row).doing("read the video")?;
            if row > 0 {
                gpu.context
                    .UpdateSubresource(&to.raw, 0, Some(&part), from.cast(), row as u32, 0);
            }
            two.Unlock2D().doing("read the video")
        }
    }
}

/// `count` small pictures from all along the video, `high` pixels tall, given one by one with
/// their number, until `each` says no. Slow: for a thread of its own.
pub fn stills(
    path: &Path,
    count: usize,
    high: u32,
    each: impl FnMut(usize, Picture) -> bool,
) -> Result<()> {
    let gpu = Gpu::new()?;
    let film = Film::open(&gpu, path)?;
    let moments: Vec<f64> = (0..count)
        .map(|i| film.length * (i as f64 + 0.5) / count as f64)
        .collect();
    pictures_at(&gpu, &film, &moments, high, each)
}

/// Closer together than this, in seconds, pictures are read one after another.
const READ_ON: f64 = 3.0;

/// The picture at this moment, as big as the video is. Slow too.
pub fn picture_at(path: &Path, at: f64) -> Result<Picture> {
    let gpu = Gpu::new()?;
    let film = Film::open(&gpu, path)?;
    let mut found = None;
    pictures_at(&gpu, &film, &[at], film.height, |_, p| {
        found = Some(p);
        false
    })?;
    found.ok_or_else(|| Error("There's no picture there.".into()))
}

fn pictures_at(
    gpu: &Gpu,
    film: &Film,
    moments: &[f64],
    high: u32,
    mut each: impl FnMut(usize, Picture) -> bool,
) -> Result<()> {
    let canvas = gpu.texture(film.width, film.height)?;
    let wide = (film.width * high / film.height.max(1)).max(2);
    let small = gpu.texture(wide, high)?;
    let (all, whole) = (
        Area::sized(film.width as i32, film.height as i32),
        Area::sized(wide as i32, high as i32),
    );
    let mut before: Option<f64> = None;
    for (i, &moment) in moments.iter().enumerate() {
        let at = ticks(moment);
        // Going on is quicker than starting again from the last whole picture.
        if before.is_none_or(|b| !(0.0..READ_ON).contains(&(moment - b))) {
            film.seek(at)?;
        }
        before = Some(moment);
        // It starts at a whole picture before `at`; the last one up to `at` is what shows then.
        let mut shown = None;
        for _ in 0..600 {
            match film.next_picture()? {
                Some((t, s)) => {
                    let there = t >= at;
                    if shown.is_none() || !there {
                        shown = Some(s);
                    }
                    if there {
                        break;
                    }
                }
                None => break,
            }
        }
        let Some(s) = shown else { continue };
        film.lay(gpu, &s, &canvas)?;
        gpu.draw(&canvas, all, &small, whole, whole);
        let picture = Picture {
            width: wide,
            height: high,
            bgra: gpu.read_now(&small)?,
        };
        if !each(i, picture) {
            break;
        }
    }
    Ok(())
}

/// The sound of the new file, which has none missing: what isn't there is silence.
struct Heard {
    /// Samples written, each a left and a right.
    so_far: i64,
}

impl Heard {
    fn quiet_until(&mut self, file: &mut Mp4, until: i64) -> Result<()> {
        const MOST: i64 = 4800;
        while self.so_far < until {
            let n = (until - self.so_far).min(MOST);
            file.sound(&vec![0; n as usize * 2], self.so_far as u64)?;
            self.so_far += n;
        }
        Ok(())
    }

    fn write(&mut self, file: &mut Mp4, both: &[i16], at: i64) -> Result<()> {
        // A gap of a few samples is only rounding.
        if at > self.so_far + 32 {
            self.quiet_until(file, at)?;
        }
        file.sound(both, self.so_far as u64)?;
        self.so_far += both.len() as i64 / 2;
        Ok(())
    }
}

/// Makes a new video from these pieces of one, in seconds, one after another, at the quality
/// recordings have. The first file is only read. `said` hears how far it is, 0 to 1; `stop`
/// ends it early, with nothing left behind.
pub fn save_pieces(
    from: &Path,
    to: &Path,
    pieces: &[(f64, f64)],
    said: impl Fn(f32),
    stop: &AtomicBool,
) -> Result<()> {
    if from == to || to.exists() {
        return Err(Error("There's a file with that name already.".into()));
    }
    // Under another name until it's whole, so nothing lists half a video.
    let part = to.with_extension("part");
    let done = write_pieces(from, &part, pieces, said, stop)
        .and_then(|()| std::fs::rename(&part, to).map_err(|e| Error(e.to_string())));
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

fn write_pieces(
    from: &Path,
    to: &Path,
    pieces: &[(f64, f64)],
    said: impl Fn(f32),
    stop: &AtomicBool,
) -> Result<()> {
    /// How far the sound runs ahead: the file is written in turns, and waits for both.
    const AHEAD: i64 = SECOND;
    let gpu = Gpu::new()?;
    let film = Film::open(&gpu, from)?;
    let canvas = gpu.texture(film.width, film.height)?;
    let mut file = Mp4::create(
        &gpu,
        to,
        film.width,
        film.height,
        film.fps.round().max(1.0) as u32,
    )?;
    file.patient = true;
    let one = (SECOND as f64 / film.fps) as i64;
    let all: f64 = pieces.iter().map(|(a, b)| b - a).sum();
    let mut heard = Heard { so_far: 0 };
    // Where this piece starts in the new one.
    let mut start = 0i64;
    for (a, b) in pieces {
        let (a, b) = (ticks(*a), ticks(b.min(film.length)));
        if b <= a {
            continue;
        }
        film.seek(a)?;
        let (mut seen, mut heard_to) = (a, a);
        let (mut pictures, mut sound) = (true, film.has_sound);
        // The one that's up when the piece starts began before it.
        let mut waiting = false;
        let mut last = None;
        let first = samples(start);
        let ends = first + samples(b - a);
        while pictures || sound {
            if stop.load(Ordering::Relaxed) {
                return Err(Error("Stopped.".into()));
            }
            if sound && (heard_to < seen + AHEAD || !pictures) {
                let Some((t, both)) = film.next_sound()? else {
                    sound = false;
                    continue;
                };
                let long = both.len() as i64 / 2;
                let at = samples(t - a);
                heard_to = t + long * SECOND / RATE as i64;
                // Only what's inside the piece.
                let skip = (-at).clamp(0, long);
                let until = (ends - first - at).clamp(skip, long);
                if until > skip {
                    let part = &both[skip as usize * 2..until as usize * 2];
                    heard.write(&mut file, part, first + at + skip)?;
                }
                sound = at + long < ends - first;
                continue;
            }
            if !film.has_sound {
                let until = samples(start + seen - a + AHEAD).min(ends);
                heard.quiet_until(&mut file, until)?;
            }
            let Some((t, s)) = film.next_picture()? else {
                pictures = false;
                continue;
            };
            if t >= b {
                pictures = false;
                continue;
            }
            seen = seen.max(t);
            if t > a && waiting {
                file.picture(&gpu, &canvas, start, one)?;
                waiting = false;
            }
            film.lay(&gpu, &s, &canvas)?;
            if t <= a {
                waiting = true;
            } else {
                file.picture(&gpu, &canvas, start + t - a, one)?;
                last = Some(start + t - a);
            }
            let so_far = (start + t.max(a) - a) as f64 / SECOND as f64;
            said((so_far / all.max(0.001)) as f32);
        }
        heard.quiet_until(&mut file, ends)?;
        if waiting {
            file.picture(&gpu, &canvas, start, one)?;
            last = Some(start);
        }
        start += b - a;
        // A picture that stands still to the end is said once more, so it lasts that long.
        if last.is_none_or(|l| l + 2 * one < start) {
            file.picture(&gpu, &canvas, start - one, one)?;
        }
    }
    if start == 0 {
        return Err(Error("Nothing is left of it.".into()));
    }
    file.finish(false)?;
    said(1.0);
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Six seconds: each its own grey, and a tone in every second one.
    pub(crate) fn a_clip(path: &Path) {
        clip(path, false, |_| {});
    }

    fn clip(path: &Path, live: bool, mut each: impl FnMut(i64)) {
        begin().unwrap();
        let gpu = Gpu::new().expect("gpu");
        let canvas = gpu.texture(640, 360).expect("texture");
        let made = match live {
            true => Mp4::live(&gpu, path, 640, 360, 30),
            false => Mp4::create(&gpu, path, 640, 360, 30),
        };
        let mut file = made.expect("file");
        file.patient = true;
        for frame in 0..180i64 {
            let second = frame / 30;
            gpu.clear(&canvas, [(40 + second * 30) as f32 / 255.0; 3]);
            let both: Vec<i16> = (0..1600i64)
                .flat_map(|i| {
                    let t = (frame * 1600 + i) as f32 / RATE as f32;
                    let loud = if second % 2 == 1 { 8000.0 } else { 0.0 };
                    let v = ((t * 440.0 * std::f32::consts::TAU).sin() * loud) as i16;
                    [v, v]
                })
                .collect();
            file.sound(&both, frame as u64 * 1600).expect("sound");
            file.picture(&gpu, &canvas, frame * SECOND / 30, SECOND / 30)
                .expect("picture");
            each(frame);
        }
        file.finish(false).expect("finish");
    }

    /// The grey at each of these moments, and how loud it is there.
    fn looks(path: &Path, at: &[f64]) -> (f64, Vec<(u8, i32)>) {
        let gpu = Gpu::new().expect("gpu");
        let film = Film::open(&gpu, path).expect("open");
        let canvas = gpu.texture(film.width, film.height).expect("texture");
        let mut out = Vec::new();
        for t in at {
            film.seek(ticks(*t)).expect("seek");
            while let Some((when, s)) = film.next_picture().expect("picture") {
                film.lay(&gpu, &s, &canvas).expect("lay");
                if when + SECOND / 40 >= ticks(*t) {
                    break;
                }
            }
            let grey = gpu.read_now(&canvas).expect("read")[4 * (640 * 180 + 320)];
            let mut loud = 0;
            while let Some((when, both)) = film.next_sound().expect("sound") {
                if when >= ticks(*t) {
                    loud = both.iter().map(|v| i32::from(*v).abs()).max().unwrap_or(0);
                    break;
                }
            }
            out.push((grey, loud));
        }
        (film.length, out)
    }

    #[test]
    #[ignore = "needs a graphics card or a minute without one"]
    fn pieces_are_joined_in_picture_and_sound() {
        let dir = std::env::temp_dir().join(format!("inline-cut-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let (a, b) = (dir.join("a.mp4"), dir.join("b.mp4"));
        a_clip(&a);
        // From the middle of the second second to the middle of the third, then the fifth on.
        let started = std::time::Instant::now();
        let go = AtomicBool::new(false);
        save_pieces(&a, &b, &[(1.5, 2.5), (4.0, 6.0)], |_| {}, &go).expect("save");
        eprintln!("saved in {:?}", started.elapsed());
        let (length, seen) = looks(&b, &[0.2, 0.8, 1.4, 2.5]);
        eprintln!("{length} {seen:?}");
        assert!((length - 3.0).abs() < 0.08, "{length}");
        for ((grey, loud), second) in seen.iter().zip([1u8, 2, 4, 5]) {
            assert!(grey.abs_diff(40 + second * 30) < 5, "{seen:?}");
            assert_eq!(*loud > 3000, second % 2 == 1, "{seen:?}");
        }
        // The first is untouched, and one that's there is never written over.
        let (length, _) = looks(&a, &[1.0]);
        assert!((length - 6.0).abs() < 0.08);
        assert!(save_pieces(&a, &b, &[(0.0, 1.0)], |_| {}, &go).is_err());
        assert!(b.exists());
        // Stopped, nothing stays behind.
        let c = dir.join("c.mp4");
        let stop = AtomicBool::new(true);
        assert!(save_pieces(&a, &c, &[(0.0, 1.0)], |_| {}, &stop).is_err());
        assert!(!c.exists());

        let mut greys = Vec::new();
        stills(&a, 6, 54, |i, p| {
            assert_eq!((i, p.height), (greys.len(), 54));
            greys.push(p.bgra[4 * (p.width as usize * 27 + 40)]);
            true
        })
        .expect("stills");
        for (second, g) in greys.iter().enumerate() {
            assert!(g.abs_diff(40 + second as u8 * 30) < 5, "{greys:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "needs a graphics card or a minute without one"]
    fn a_recording_cut_off_halfway_still_plays() {
        let dir = std::env::temp_dir().join(format!("inline-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let (a, half) = (dir.join("a.mp4"), dir.join("half.mp4"));
        clip(&a, true, |frame| {
            // As fast as it's really recorded, or everything is still on its way.
            std::thread::sleep(std::time::Duration::from_millis(33));
            if frame == 150 {
                // What the disk has when the PC stops here, five seconds in.
                std::fs::copy(&a, &half).expect("copy");
                assert!(!crate::mend(&a), "it's still being recorded");
            }
        });
        // Its last piece is only half there.
        let short = std::fs::metadata(&half).expect("file").len() - 3000;
        let file = std::fs::File::options().write(true).open(&half);
        file.expect("open").set_len(short).expect("cut");
        assert!(crate::mend(&half) && !crate::mend(&half) && !crate::mend(&a));
        let (length, seen) = looks(&half, &[0.5, 3.5]);
        eprintln!("cut off: {length} {seen:?}");
        assert!(length > 4.0, "{length}");
        assert!(
            seen[0].0.abs_diff(40) < 5 && seen[1].0.abs_diff(130) < 5,
            "{seen:?}"
        );
        let (length, seen) = looks(&a, &[0.5, 5.5]);
        assert!((length - 6.0).abs() < 0.08, "{length}");
        assert!(seen[1].0.abs_diff(190) < 5 && seen[1].1 > 3000, "{seen:?}");
        // Finished, it's a plain one: no pieces, and nothing left beside it.
        let bytes = std::fs::read(&a).expect("read");
        assert!(!bytes.windows(4).any(|w| w == b"moof"));
        assert_eq!(std::fs::read_dir(&dir).expect("dir").count(), 2);
        if std::env::var_os("INLINE_KEEP").is_none() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
