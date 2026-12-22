//! Sound from chosen programs, from everything, or from the microphone, mixed into one track.
//!
//! Windows hands out one program's sound (with the programs it started), or all sound but
//! one program's. Each is read on a thread of its own and stamped with when it played, so it
//! lands at the right place in the video.

use std::collections::{HashMap, VecDeque};
use std::mem::{ManuallyDrop, size_of};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{
    BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{Interface, implement};

use crate::windows_on_screen::{App, named};
use crate::{SECOND, now};

/// Samples a second, each a pair of left and right.
pub const RATE: u32 = 48_000;
/// How late sound is mixed, so every program's has arrived.
const LATE: i64 = SECOND * 6 / 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Place {
    /// This process and what it started.
    Program(u32),
    /// Everything but Inline.
    Everything,
    Microphone,
}

type Packets = Arc<Mutex<Vec<(i64, Vec<f32>)>>>;

/// One place sound comes from, being read.
struct Source {
    packets: Packets,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    /// Sound waiting to be mixed; its first pair belongs at `at` in the video.
    waiting: VecDeque<f32>,
    at: u64,
}

impl Drop for Source {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Ready(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Ready_Impl {
    fn ActivateCompleted(
        &self,
        _: windows::core::Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// Asks Windows for a program's sound, or everyone's but its.
fn of_process(pid: u32, all_but: bool) -> windows::core::Result<IAudioClient> {
    let mut ask = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: if all_but {
                    PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE
                } else {
                    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE
                },
            },
        },
    };
    // Not dropped: it points at `ask`, which Windows must not free.
    let with = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                        pBlobData: (&mut ask as *mut AUDIOCLIENT_ACTIVATION_PARAMS).cast(),
                    },
                },
            }),
        },
    });
    let (tx, rx) = mpsc::channel();
    let ready: IActivateAudioInterfaceCompletionHandler = Ready(tx).into();
    // SAFETY: `with` and `ask` live until the answer is in; the client comes back counted.
    unsafe {
        let doing = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*with),
            &ready,
        )?;
        let _ = rx.recv_timeout(Duration::from_secs(5));
        let (mut said, mut client) = (windows::core::HRESULT(0), None);
        doing.GetActivateResult(&mut said, &mut client)?;
        said.ok()?;
        client.ok_or_else(windows::core::Error::empty)?.cast()
    }
}

fn microphone() -> windows::core::Result<IAudioClient> {
    // SAFETY: plain COM creation.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        all.GetDefaultAudioEndpoint(eCapture, eConsole)?
            .Activate(CLSCTX_ALL, None)
    }
}

/// Reads one source until told to stop.
fn read(from: Place, packets: &Packets, stop: &AtomicBool) -> windows::core::Result<()> {
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
        nChannels: 2,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 8,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    // Windows turns whatever the device or program has into that.
    let turn = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    // SAFETY: COM calls in the documented order; each packet is copied before it's let go.
    unsafe {
        let (client, how) = match from {
            Place::Program(pid) => (of_process(pid, false)?, turn | AUDCLNT_STREAMFLAGS_LOOPBACK),
            Place::Everything => (
                of_process(std::process::id(), true)?,
                turn | AUDCLNT_STREAMFLAGS_LOOPBACK,
            ),
            Place::Microphone => (microphone()?, turn),
        };
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, how, 2_000_000, 0, &format, None)?;
        let sound: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(8));
            while sound.GetNextPacketSize()? != 0 {
                let (mut data, mut pairs, mut flags, mut when) =
                    (std::ptr::null_mut(), 0u32, 0u32, 0u64);
                sound.GetBuffer(&mut data, &mut pairs, &mut flags, None, Some(&mut when))?;
                let n = pairs as usize * 2;
                let quiet = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
                let got = if quiet {
                    vec![0.0; n]
                } else {
                    std::slice::from_raw_parts(data as *const f32, n).to_vec()
                };
                sound.ReleaseBuffer(pairs)?;
                let when = if when == 0 {
                    now() - pairs as i64 * SECOND / RATE as i64
                } else {
                    when as i64
                };
                if let Ok(mut p) = packets.lock() {
                    // Nobody is taking it: don't keep it for ever.
                    if p.len() > 2000 {
                        p.clear();
                    }
                    p.push((when, got));
                }
            }
        }
        let _ = client.Stop();
    }
    Ok(())
}

impl Source {
    fn open(from: Place) -> Self {
        let packets = Packets::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (p, s) = (packets.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("inline-sound".into())
            .spawn(move || {
                // SAFETY: this thread's own COM.
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                // A device that's unplugged, or a program that quit: try again now and then.
                while !s.load(Ordering::Relaxed) {
                    if let Err(e) = read(from, &p, &s)
                        && std::env::var_os("INLINE_RECORD_LOG").is_some()
                    {
                        eprintln!("sound from {from:?}: {e}");
                    }
                    for _ in 0..50 {
                        if s.load(Ordering::Relaxed) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                }
            })
            .ok();
        Self {
            packets,
            stop,
            thread,
            waiting: VecDeque::new(),
            at: 0,
        }
    }
}

/// Where a program's sound can start: its processes that no other process of it started.
fn roots(exes: &[String]) -> Vec<u32> {
    let mut all: HashMap<u32, (u32, String)> = HashMap::new();
    // SAFETY: a snapshot walked with a sized entry, closed after.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return Vec::new();
        };
        let mut e = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more {
            let len = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase();
            all.insert(e.th32ProcessID, (e.th32ParentProcessID, name));
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    all.iter()
        .filter(|(_, (_, name))| exes.iter().any(|x| x == name))
        .filter(|(_, (parent, name))| all.get(parent).is_none_or(|(_, p)| p != name))
        .map(|(pid, _)| *pid)
        .collect()
}

/// Everything heard, put together.
pub struct Mixer {
    sources: HashMap<Place, Source>,
    apps: Vec<String>,
    looked: i64,
    /// Pairs mixed so far.
    done: u64,
}

impl Mixer {
    pub fn new() -> Self {
        Self {
            sources: HashMap::new(),
            apps: Vec::new(),
            looked: 0,
            done: 0,
        }
    }

    /// Which sound to take from now on.
    pub fn choose(&mut self, everything: bool, apps: &[String], microphone: bool) {
        self.apps = apps.iter().map(|a| a.to_lowercase()).collect();
        self.set(Place::Everything, everything);
        self.set(Place::Microphone, microphone);
        self.looked = 0;
        self.find_programs();
    }

    fn set(&mut self, from: Place, on: bool) {
        if !on {
            self.sources.remove(&from);
        } else {
            self.sources
                .entry(from)
                .or_insert_with(|| Source::open(from));
        }
    }

    /// A chosen program can be opened after the recording started.
    fn find_programs(&mut self) {
        let t = now();
        if t - self.looked < SECOND {
            return;
        }
        self.looked = t;
        let pids = if self.apps.is_empty() {
            Vec::new()
        } else {
            roots(&self.apps)
        };
        self.sources
            .retain(|f, _| !matches!(f, Place::Program(p) if !pids.contains(p)));
        for p in pids {
            self.set(Place::Program(p), true);
        }
    }

    /// Mixes what's there, up to a moment before `length`. `place` says where in the video a
    /// time is, or None while it's paused. Gives the sound and how many pairs came before it.
    pub fn mix(&mut self, length: i64, place: impl Fn(i64) -> Option<i64>) -> (Vec<i16>, u64) {
        self.find_programs();
        let to = (length - LATE).max(0) as i128 * RATE as i128 / SECOND as i128;
        self.mix_to(to as u64, place)
    }

    /// Mixes exactly up to `to` pairs.
    pub fn mix_to(&mut self, to: u64, place: impl Fn(i64) -> Option<i64>) -> (Vec<i16>, u64) {
        let from = self.done;
        let pairs = to.saturating_sub(from) as usize;
        let mut out = vec![0f32; pairs * 2];
        for s in self.sources.values_mut() {
            let packets = s
                .packets
                .lock()
                .map(|mut p| std::mem::take(&mut *p))
                .unwrap_or_default();
            for (when, got) in packets {
                if let Some(at) = place(when) {
                    let at = (at.max(0) as i128 * RATE as i128 / SECOND as i128) as u64;
                    lay(&mut s.waiting, &mut s.at, at, &got);
                }
            }
            take(&mut s.waiting, &mut s.at, from, &mut out);
        }
        self.done = from + pairs as u64;
        let out = out
            .into_iter()
            .map(|v| (v.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
            .collect();
        (out, from)
    }
}

/// Puts a packet that belongs at `at` after what's waiting. A small difference is the clocks
/// not agreeing and is ignored; a real gap is filled with silence.
fn lay(waiting: &mut VecDeque<f32>, first: &mut u64, at: u64, got: &[f32]) {
    const CLOSE: u64 = RATE as u64 * 3 / 100;
    if waiting.is_empty() && at.abs_diff(*first) > CLOSE {
        *first = at;
    }
    let next = *first + waiting.len() as u64 / 2;
    if at > next + CLOSE {
        waiting.extend(std::iter::repeat_n(0.0, (at - next) as usize * 2));
    }
    waiting.extend(got);
}

/// Adds what's waiting from `from` on to `out`, and lets it go.
fn take(waiting: &mut VecDeque<f32>, first: &mut u64, from: u64, out: &mut [f32]) {
    // What came too late to be heard.
    let old = (from.saturating_sub(*first) as usize * 2).min(waiting.len());
    waiting.drain(..old);
    *first += old as u64 / 2;
    if waiting.is_empty() {
        return;
    }
    let skip = (*first - from) as usize * 2;
    if skip >= out.len() {
        return;
    }
    let n = (out.len() - skip).min(waiting.len());
    for (o, v) in out[skip..].iter_mut().zip(waiting.drain(..n)) {
        *o += v;
    }
    *first += n as u64 / 2;
}

/// Programs that have sound open now, playing or quiet.
pub fn apps_with_sound() -> Vec<App> {
    let pids = || -> windows::core::Result<Vec<u32>> {
        let mut pids = Vec::new();
        // SAFETY: plain COM enumeration; every object is counted by the crate.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let devices = all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for i in 0..devices.GetCount()? {
                let Ok(m) = devices
                    .Item(i)?
                    .Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)
                else {
                    continue;
                };
                let sessions = m.GetSessionEnumerator()?;
                for j in 0..sessions.GetCount()? {
                    let Ok(s) = sessions
                        .GetSession(j)
                        .and_then(|s| s.cast::<IAudioSessionControl2>())
                    else {
                        continue;
                    };
                    if s.GetState().is_ok_and(|st| st == AudioSessionStateExpired)
                        || s.IsSystemSoundsSession().0 == 0
                    {
                        continue;
                    }
                    if let Ok(p) = s.GetProcessId()
                        && p != 0
                        && p != std::process::id()
                    {
                        pids.push(p);
                    }
                }
            }
        }
        Ok(pids)
    };
    named(pids().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_land_where_they_were_heard() {
        let (mut w, mut first) = (VecDeque::new(), 0);
        // Starts 2,000 pairs in, and the next one is a hair early.
        lay(&mut w, &mut first, 2000, &[0.5; 200]);
        lay(&mut w, &mut first, 2090, &[0.25; 200]);
        assert_eq!((first, w.len()), (2000, 400));
        let mut out = [0f32; 4400];
        take(&mut w, &mut first, 0, &mut out);
        assert_eq!(
            (out[3999], out[4000], out[4199], out[4200], out[4399]),
            (0.0, 0.5, 0.5, 0.25, 0.25)
        );
        assert!(w.is_empty());
        // A gap in the middle is silence.
        lay(&mut w, &mut first, 4000, &[1.0; 2]);
        lay(&mut w, &mut first, 8000, &[1.0; 2]);
        let mut out = [0f32; 20_000];
        take(&mut w, &mut first, 2200, &mut out);
        assert_eq!((out[3600], out[3602], out[11_600]), (1.0, 0.0, 1.0));
    }

    #[test]
    fn what_comes_too_late_is_left_out_and_not_heard_late() {
        let (mut w, mut first) = (VecDeque::new(), 0);
        lay(&mut w, &mut first, 5000, &[0.5; 200]);
        let mut out = [0f32; 100];
        take(&mut w, &mut first, 5050, &mut out);
        assert_eq!(out, [0.5; 100]);
        assert!(w.is_empty());
    }

    #[test]
    fn this_test_program_is_found_by_name() {
        let me = std::env::current_exe().unwrap();
        let exe = crate::windows_on_screen::exe_of(&me);
        assert!(roots(&[exe]).contains(&std::process::id()));
        assert!(roots(&["no-such-program.exe".into()]).is_empty());
    }
}
