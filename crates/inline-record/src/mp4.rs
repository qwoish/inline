//! The file: H.264 pictures and AAC sound in an MP4, through Windows' Media Foundation, on
//! the graphics card's encoder when it has one.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, ID3D11Texture2D,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{GUID, HSTRING, Interface, w};

use crate::gpu::{Gpu, Texture};
use crate::recorder::{ROOM, room_in};
use crate::sound::RATE;
use crate::{Doing, Error, Result, SECOND};

pub struct Mp4 {
    path: PathBuf,
    /// Written in pieces that each play by themselves, until it's finished.
    live: bool,
    writer: IMFSinkWriter,
    video: u32,
    sound: u32,
    samples: IMFVideoSampleAllocatorEx,
    last: i64,
    /// Waits for the encoder instead of leaving a picture out: for what isn't live.
    pub patient: bool,
    _manager: IMFDXGIDeviceManager,
}

/// The files being recorded into now: those aren't for mending.
static LIVE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn live_files() -> std::sync::MutexGuard<'static, Vec<PathBuf>> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

impl Drop for Mp4 {
    fn drop(&mut self) {
        live_files().retain(|p| *p != self.path);
    }
}

/// Gets Windows' video parts ready. An N edition of Windows comes without them, so Inline loads
/// them only now, and calling one that isn't there would end it.
pub(crate) fn start_media_foundation() -> Result<()> {
    static THERE: OnceLock<bool> = OnceLock::new();
    let there = *THERE.get_or_init(|| {
        [w!("mfplat.dll"), w!("mfreadwrite.dll")]
            .into_iter()
            .all(|name| {
                // SAFETY: Windows' own files, from its own folder, kept for the program's life.
                unsafe { LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.is_ok()
            })
            // SAFETY: started once and kept for the program's life.
            && unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.is_ok()
    });
    if there {
        return Ok(());
    }
    Err(Error(
        "This Windows has no video parts, as the N editions don't. Add the free Media Feature Pack: \
         Windows Settings › System › Optional features."
            .into(),
    ))
}

/// Two numbers in one, as Media Foundation keeps sizes and rates.
pub(crate) fn pair(a: u32, b: u32) -> u64 {
    ((a as u64) << 32) | b as u64
}

/// Bits a second: sharp enough for text, and about what other screen recorders use.
fn bitrate(width: u32, height: u32, fps: u32) -> u32 {
    let pixels = width as f64 * height as f64;
    // Twice the frames aren't twice the news.
    let frames = 30.0 * (fps.max(1) as f64 / 30.0).powf(0.6);
    (pixels * frames * 0.13).clamp(3e6, 80e6) as u32
}

pub(crate) fn kind(major: GUID, sub: GUID) -> windows::core::Result<IMFMediaType> {
    // SAFETY: a new object with two of its values set.
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &major)?;
        t.SetGUID(&MF_MT_SUBTYPE, &sub)?;
        Ok(t)
    }
}

/// Keeps Windows' colour converter from evening the frames out to the rate the file started
/// with, so a rate chosen while recording is what you get.
fn as_given(writer: &IMFSinkWriter, stream: u32) {
    let Ok(more) = writer.cast::<IMFSinkWriterEx>() else {
        return;
    };
    for i in 0..8 {
        let mut step = None;
        // SAFETY: asks for one step of the way to the file and sets a value on it.
        unsafe {
            if more
                .GetTransformForStream(stream, i, None, &mut step)
                .is_err()
            {
                return;
            }
            if let Some(a) = step.and_then(|s| s.GetAttributes().ok()) {
                let _ = a.SetUINT32(&MF_XVP_DISABLE_FRC, 1);
            }
        }
    }
}

/// How good every picture is, of 100. Left to a number of bits a second, the graphics card's
/// encoder made busy moments so coarse that dark greys turned purple in blocks until the next
/// whole picture. At this it's quantiser 21 or so throughout, and a still screen costs nothing.
const QUALITY: u32 = 80;

fn steady_quality() -> windows::core::Result<IMFAttributes> {
    let mut how = None;
    // SAFETY: a new object with two of its values set.
    unsafe {
        MFCreateAttributes(&mut how, 2)?;
        let how = how.ok_or_else(windows::core::Error::empty)?;
        how.SetUINT32(
            &CODECAPI_AVEncCommonRateControlMode,
            eAVEncCommonRateControlMode_Quality.0 as u32,
        )?;
        how.SetUINT32(&CODECAPI_AVEncCommonQuality, QUALITY)?;
        Ok(how)
    }
}

/// Whether an H.264 picture can be shown without those before it. None when it can't be told.
fn picture_stands_alone(s: &IMFSample) -> windows::core::Result<Option<bool>> {
    // SAFETY: the buffer is locked while its bytes are read, and they're as many as it says.
    unsafe {
        let buffer = s.ConvertToContiguousBuffer()?;
        let (mut at, mut len) = (std::ptr::null_mut(), 0u32);
        buffer.Lock(&mut at, None, Some(&mut len))?;
        let whole = match at.is_null() {
            true => None,
            false => stands_alone(std::slice::from_raw_parts(at, len as usize)),
        };
        buffer.Unlock()?;
        Ok(whole)
    }
}

/// The same for the picture's bytes: its parts each begin with 0, 0, 1 and what they are, and
/// a 5 is a picture that stands alone. None when it doesn't begin like that.
fn stands_alone(b: &[u8]) -> Option<bool> {
    if !b.starts_with(&[0, 0, 1]) && !b.starts_with(&[0, 0, 0, 1]) {
        return None;
    }
    // What's told about the picture comes first; its first part says which kind it is.
    let mut parts = b
        .windows(4)
        .filter(|w| w[..3] == [0, 0, 1])
        .map(|w| w[3] & 31);
    parts.find(|p| (1..=5).contains(p)).map(|p| p == 5)
}

/// The same pictures and sound in a plain MP4, which every program opens: nothing is made
/// again, so it goes as fast as the disk does.
fn plain(from: &Path, to: &Path, cut_off: bool) -> windows::core::Result<()> {
    // SAFETY: Media Foundation calls on objects made here; the crate counts references.
    unsafe {
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(from.as_os_str()), None)?;
        let mut how = None;
        MFCreateAttributes(&mut how, 2)?;
        let how = how.ok_or_else(windows::core::Error::empty)?;
        how.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        how.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(to.as_os_str()), None, &how)?;
        let mut to = Vec::new();
        while let Ok(kind) = reader.GetNativeMediaType(to.len() as u32, 0) {
            let i = to.len() as u32;
            reader.SetStreamSelection(i, true)?;
            reader.SetCurrentMediaType(i, None, &kind)?;
            let stream = writer.AddStream(&kind)?;
            writer.SetInputMediaType(stream, &kind, None)?;
            to.push((stream, kind.GetMajorType()? == MFMediaType_Video));
        }
        writer.BeginWriting()?;
        let mut left = to.len();
        let mut any = false;
        while left > 0 {
            let (mut stream, mut flags, mut sample) = (0u32, 0u32, None);
            let read = reader.ReadSample(
                MF_SOURCE_READER_ANY_STREAM.0 as u32,
                0,
                Some(&mut stream),
                Some(&mut flags),
                None,
                Some(&mut sample),
            );
            match read {
                Ok(()) => {}
                // The last piece of one that was cut off can be half there.
                Err(_) if any && cut_off => break,
                Err(e) => return Err(e),
            }
            any |= sample.is_some();
            if let (Some(s), Some((to, video))) = (sample, to.get(stream as usize)) {
                // Read back from its pieces, a picture that can't be started from is marked as
                // one that can, and going to a moment near it shows another.
                if *video && let Some(whole) = picture_stands_alone(&s)? {
                    s.SetUINT32(&MFSampleExtension_CleanPoint, whole.into())?;
                }
                writer.WriteSample(*to, &s)?;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                left -= 1;
            }
        }
        writer.Finalize()
    }
}

/// Whether a recording was cut off: it's still in pieces, and doesn't say how long it is.
fn in_pieces(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let look = || -> std::io::Result<bool> {
        let mut file = std::fs::File::open(path)?;
        let mut at = 0u64;
        for _ in 0..8 {
            let mut head = [0u8; 8];
            file.seek(SeekFrom::Start(at))?;
            file.read_exact(&mut head)?;
            if head[4..] == *b"moof" {
                return Ok(true);
            }
            match u32::from_be_bytes([head[0], head[1], head[2], head[3]]) {
                n if n < 8 => return Ok(false),
                n => at += n as u64,
            }
        }
        Ok(false)
    };
    look().unwrap_or(false)
}

/// Makes a recording that was cut off a video like any other. True when it was one and is now.
/// One being recorded into is left alone.
pub fn mend(path: &Path) -> bool {
    if live_files().iter().any(|p| p == path) || !in_pieces(path) {
        return false;
    }
    if crate::film::begin().is_err() {
        return false;
    }
    let part = path.with_extension("part");
    let when = std::fs::metadata(path).and_then(|m| m.modified());
    let done = plain(path, &part, true).is_ok() && std::fs::rename(&part, path).is_ok();
    if !done {
        let _ = std::fs::remove_file(&part);
        return false;
    }
    // It keeps its place among the others.
    if let (Ok(when), Ok(f)) = (when, std::fs::File::options().write(true).open(path)) {
        let _ = f.set_modified(when);
    }
    true
}

impl Mp4 {
    /// A file for what's happening now. If Inline or the PC stops halfway, it plays up to
    /// about then.
    pub fn live(gpu: &Gpu, path: &Path, width: u32, height: u32, fps: u32) -> Result<Self> {
        live_files().push(path.to_path_buf());
        let made = Self::made(gpu, path, (width, height), fps, true);
        if made.is_err() {
            live_files().retain(|p| p != path);
        }
        made
    }

    pub fn create(gpu: &Gpu, path: &Path, width: u32, height: u32, fps: u32) -> Result<Self> {
        Self::made(gpu, path, (width, height), fps, false)
    }

    fn made(
        gpu: &Gpu,
        path: &Path,
        (width, height): (u32, u32),
        fps: u32,
        live: bool,
    ) -> Result<Self> {
        start_media_foundation()?;
        let made = || -> windows::core::Result<Self> {
            // SAFETY: Media Foundation calls on objects made here; the crate counts references.
            unsafe {
                let (mut token, mut manager) = (0u32, None);
                MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
                let manager = manager.ok_or_else(windows::core::Error::empty)?;
                manager.ResetDevice(&gpu.device, token)?;

                let mut how = None;
                MFCreateAttributes(&mut how, 4)?;
                let how = how.ok_or_else(windows::core::Error::empty)?;
                how.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
                how.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
                let container = match live {
                    true => MFTranscodeContainerType_FMPEG4,
                    false => MFTranscodeContainerType_MPEG4,
                };
                how.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &container)?;
                how.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &manager)?;
                let writer =
                    MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &how)?;

                let out = kind(MFMediaType_Video, MFVideoFormat_H264)?;
                out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate(width, height, fps))?;
                out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
                out.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
                out.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
                out.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
                out.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
                // With alpha, though it's never used: a copy between two kinds of texture does
                // nothing, and Windows doesn't say so.
                let given = kind(MFMediaType_Video, MFVideoFormat_ARGB32)?;
                given.SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4)?;
                for t in [&out, &given] {
                    t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                    t.SetUINT64(&MF_MT_FRAME_SIZE, pair(width, height))?;
                    t.SetUINT64(&MF_MT_FRAME_RATE, pair(fps.max(1), 1))?;
                    t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
                }
                let video = writer.AddStream(&out)?;
                // An encoder that doesn't know this keeps to the bits a second above.
                if writer
                    .SetInputMediaType(video, &given, &steady_quality()?)
                    .is_err()
                {
                    writer.SetInputMediaType(video, &given, None)?;
                }
                as_given(&writer, video);

                let out = kind(MFMediaType_Audio, MFAudioFormat_AAC)?;
                out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
                let pcm = kind(MFMediaType_Audio, MFAudioFormat_PCM)?;
                pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
                pcm.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4)?;
                for t in [&out, &pcm] {
                    t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                    t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
                    t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                }
                let sound = writer.AddStream(&out)?;
                writer.SetInputMediaType(sound, &pcm, None)?;

                let mut samples: Option<IMFVideoSampleAllocatorEx> = None;
                MFCreateVideoSampleAllocatorEx(
                    &IMFVideoSampleAllocatorEx::IID,
                    (&mut samples as *mut Option<IMFVideoSampleAllocatorEx>).cast(),
                )?;
                let samples = samples.ok_or_else(windows::core::Error::empty)?;
                samples.SetDirectXManager(&manager)?;
                let mut room = None;
                MFCreateAttributes(&mut room, 1)?;
                let room = room.ok_or_else(windows::core::Error::empty)?;
                room.SetUINT32(
                    &MF_SA_D3D11_BINDFLAGS,
                    (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                )?;
                samples.InitializeSampleAllocatorEx(4, 24, &room, &given)?;
                writer.BeginWriting()?;
                Ok(Self {
                    path: path.to_path_buf(),
                    live,
                    writer,
                    video,
                    sound,
                    samples,
                    last: -1,
                    patient: false,
                    _manager: manager,
                })
            }
        };
        made().map_err(|e| {
            let _ = std::fs::remove_file(path);
            Error(format!(
                "Windows couldn't start the video file: {}",
                e.message()
            ))
        })
    }

    /// Adds the picture as it is now, `at` into the video. One that can't be taken because the
    /// encoder is behind is left out; the one before stays up a little longer.
    pub fn picture(&mut self, gpu: &Gpu, canvas: &Texture, at: i64, lasts: i64) -> Result<()> {
        if at <= self.last {
            return Ok(());
        }
        let wrote = || -> windows::core::Result<()> {
            // SAFETY: the sample is ours until it's handed to the writer.
            unsafe {
                let started = std::time::Instant::now();
                let sample = loop {
                    match self.samples.AllocateSample() {
                        Ok(s) => break s,
                        Err(e) if e.code() != MF_E_SAMPLEALLOCATOR_EMPTY => return Err(e),
                        Err(_) if !self.patient => return Ok(()),
                        Err(e) if started.elapsed().as_secs() > 10 => return Err(e),
                        Err(_) => std::thread::sleep(std::time::Duration::from_millis(1)),
                    }
                };
                let buffer = sample.GetBufferByIndex(0)?;
                let on_card: IMFDXGIBuffer = buffer.cast()?;
                let mut raw: Option<ID3D11Texture2D> = None;
                on_card.GetResource(
                    &ID3D11Texture2D::IID,
                    (&mut raw as *mut Option<ID3D11Texture2D>).cast(),
                )?;
                gpu.copy(canvas, &raw.ok_or_else(windows::core::Error::empty)?);
                let two: IMF2DBuffer = buffer.cast()?;
                buffer.SetCurrentLength(two.GetContiguousLength()?)?;
                sample.SetSampleTime(at)?;
                sample.SetSampleDuration(lasts)?;
                self.writer.WriteSample(self.video, &sample)
            }
        };
        wrote().doing("write the video")?;
        self.last = at;
        Ok(())
    }

    /// Adds sound, starting `from` samples into the video.
    pub fn sound(&mut self, both: &[i16], from: u64) -> Result<()> {
        if both.is_empty() {
            return Ok(());
        }
        let time = |samples: u64| (samples as i128 * SECOND as i128 / RATE as i128) as i64;
        let wrote = || -> windows::core::Result<()> {
            // SAFETY: the buffer is as long as what's copied into it, and unlocked before use.
            unsafe {
                let len = size_of_val(both) as u32;
                let buffer = MFCreateMemoryBuffer(len)?;
                let mut to = std::ptr::null_mut();
                buffer.Lock(&mut to, None, None)?;
                std::ptr::copy_nonoverlapping(both.as_ptr().cast(), to, len as usize);
                buffer.Unlock()?;
                buffer.SetCurrentLength(len)?;
                let sample = MFCreateSample()?;
                sample.AddBuffer(&buffer)?;
                sample.SetSampleTime(time(from))?;
                sample.SetSampleDuration(time(both.len() as u64 / 2))?;
                self.writer.WriteSample(self.sound, &sample)
            }
        };
        wrote().doing("write the sound")
    }

    /// Finishes the file, so any player can open it. In a `hurry` a live one stays in its
    /// pieces, which most players take.
    pub fn finish(self, hurry: bool) -> Result<PathBuf> {
        // SAFETY: nothing is written after this.
        unsafe { self.writer.Finalize() }.doing("finish the video file")?;
        let (path, live) = (self.path.clone(), self.live);
        // The writer holds the file until it's gone.
        drop(self);
        let size = std::fs::metadata(&path).map_or(0, |m| m.len());
        let room = path.parent().and_then(room_in);
        let fits = room.is_none_or(|left| left > size + ROOM);
        if live && !hurry && fits {
            let part = path.with_extension("part");
            // It plays as it is, so one that can't be made plain (no room, say) is left alone.
            if plain(&path, &part, false).is_err() || std::fs::rename(&part, &path).is_err() {
                let _ = std::fs::remove_file(&part);
            }
        }
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows_on_screen::Area;

    #[test]
    fn bigger_and_smoother_gets_more_but_not_silly() {
        let hd = bitrate(1920, 1080, 60);
        assert!((10_000_000..16_000_000).contains(&hd), "{hd}");
        assert!(bitrate(1920, 1080, 30) < hd && hd < bitrate(3840, 2160, 60));
        assert!(bitrate(1920, 1080, 120) < hd * 2);
        assert_eq!(bitrate(100, 100, 30), 3_000_000);
    }

    #[test]
    fn a_picture_that_stands_alone_is_told_apart() {
        assert_eq!(
            stands_alone(&[0, 0, 0, 1, 0x67, 9, 0, 0, 1, 0x65, 1]),
            Some(true)
        );
        assert_eq!(
            stands_alone(&[0, 0, 0, 1, 9, 16, 0, 0, 1, 0x41, 1]),
            Some(false)
        );
        assert_eq!(stands_alone(&[33, 16, 4, 96]), None);
    }

    /// Two seconds of a dark page being scrolled, then still. `INLINE_VIDEO_OUT` says where
    /// it goes, for a script that measures the greys.
    #[test]
    #[ignore = "needs a graphics card, and writes the file the script measures"]
    fn a_dark_page_scrolled() {
        let out = std::env::var("INLINE_VIDEO_OUT").expect("where to write");
        // SAFETY: as the recorder's own thread does.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        let gpu = Gpu::new().expect("gpu");
        let canvas = gpu.texture(1920, 1080).expect("texture");
        let mut file = Mp4::create(&gpu, Path::new(&out), 1920, 1080, 60).expect("file");
        let grey = |v: u8| [v as f32 / 255.0; 3];
        let page = gpu.texture(1920, 1080 + 120 * 14).expect("page");
        gpu.clear(&page, grey(0x18));
        let mut n = 1u32;
        for row in 0..60 {
            let (mut x, y) = (300, row * 44);
            while x < 1500 {
                n = n.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let w = 3 + (n >> 16) as i32 % 9;
                // Most words are light, some coloured, as in an editor.
                let part = |by: u32| 0.4 + (n >> by & 7) as f32 / 12.0;
                let ink = match n >> 20 & 3 {
                    0 => [part(9), part(12), part(15)],
                    _ => grey(0xd0),
                };
                gpu.fill(&page, Area::new(x, y + 8, x + w, y + 24), ink);
                x += w + 4 + ((n >> 24) as i32 % 5) * 3;
            }
        }
        let all = Area::sized(1920, 1080);
        let start = std::time::Instant::now();
        for frame in 0..240i32 {
            // Every second: a third of it moving fast, never by whole pixels, then still.
            let (page_at, t) = (frame / 60 * 397, (frame % 60).min(20));
            let part = Area::new(t, page_at + t * 13, 1920 - t, page_at + t * 13 + 1080 - t);
            gpu.draw(&page, part, &canvas, all, all);
            file.picture(&gpu, &canvas, frame as i64 * SECOND / 60, SECOND / 60)
                .expect("frame");
            // The writer keeps sound and pictures side by side, and waits for either.
            file.sound(&[0; 1600], frame as u64 * 800).expect("sound");
            let next = std::time::Duration::from_millis(frame as u64 * 1000 / 60);
            std::thread::sleep(next.saturating_sub(start.elapsed()));
        }
        file.finish(false).expect("finish");
    }
}
