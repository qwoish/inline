//! Records a screen to an MP4: Windows' own screen capture, its H.264 encoder and its sound,
//! nothing else to install. Everything can be changed while it records.
//!
//! An app can be left out of the picture. Windows only lets a program hide its *own* windows,
//! so for other apps the engine takes their place apart: where a hidden window is, it draws
//! what's behind it from captures of those windows (see `scene`). The picture is written a
//! moment late, so a window that opens is known before the first frame it's in is drawn.

mod film;
mod gpu;
mod mp4;
mod player;
mod recorder;
mod scene;
mod screens;
mod sound;
mod windows_on_screen;

pub use film::{Film, picture_at, save_pieces, stills};
pub use mp4::mend;
pub use player::{Now, Player};
pub use recorder::{Picture, Recorder, Settings, Sound};
pub use screens::{Display, displays};
pub use sound::apps_with_sound;
pub use windows_on_screen::{App, apps_on_screen, leave_out_of_recordings};

/// What went wrong, in words for the person recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

pub type Result<T> = std::result::Result<T, Error>;

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// Adds what was being done to Windows' own message.
trait Doing<T> {
    fn doing(self, what: &str) -> Result<T>;
}

impl<T> Doing<T> for windows::core::Result<T> {
    fn doing(self, what: &str) -> Result<T> {
        self.map_err(|e| Error(format!("Windows couldn't {what}: {}", e.message())))
    }
}

/// Now, in 100 ns steps of the clock Windows stamps frames and sound with.
fn now() -> i64 {
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    let (mut at, mut per_second) = (0i64, 1i64);
    // SAFETY: both only write the number they're given.
    unsafe {
        let _ = QueryPerformanceCounter(&mut at);
        let _ = QueryPerformanceFrequency(&mut per_second);
    }
    (at as i128 * SECOND as i128 / per_second.max(1) as i128) as i64
}

/// One second in the clock's steps.
const SECOND: i64 = 10_000_000;
const MS: i64 = SECOND / 1000;
