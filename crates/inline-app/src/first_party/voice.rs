//! Voice memos: a Record button in a note's add box. The memo is a WAV file
//! next to the note, with a dated line in it, and plays in place. Nothing is sent anywhere
//! and nothing is transcribed. While it records, the live slot says so with Stop.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{AnyElement, App, AppContext, Context, Global, IntoElement, Window};
use inline_core::Vault;
use inline_ui::plugin::{Plugin, PluginContext, PluginInfo, listener};

use crate::components::empty_state;
use crate::components::voice_live::RecordingPill;
use crate::platform::sound;
use crate::theme;

pub const ID: &str = "voice";

/// The longest memo, so a forgotten recording can't fill the disk.
const MAX: Duration = Duration::from_secs(30 * 60);

/// A recording in progress: which note it's for, and since when.
#[derive(Clone)]
pub struct Recording {
    pub note: String,
    pub started: Instant,
}

/// What the voice memo plugin is doing, shared with the note page.
#[derive(Clone, Default)]
pub struct VoiceState {
    pub recording: Option<Recording>,
    /// The last thing to tell the person, such as an error, once.
    pub said: Option<String>,
}

impl Global for VoiceState {}

fn state(cx: &App) -> VoiceState {
    cx.try_global::<VoiceState>().cloned().unwrap_or_default()
}

pub fn recording(cx: &App) -> Option<Recording> {
    state(cx).recording
}

pub struct VoicePlugin {
    vault: Option<Vault>,
    cache: PathBuf,
}

impl Plugin for VoicePlugin {
    fn info() -> PluginInfo {
        PluginInfo {
            id: ID,
            name: "Voice memos",
            about: "Record a memo from a note's add box; it stays next to the note.",
        }
    }

    fn new(ctx: PluginContext, cx: &mut Context<Self>) -> Self {
        // Ticks once a second while recording, so the live slot's time moves.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this.update(cx, |this, cx| {
                    if let Some(r) = recording(cx) {
                        if r.started.elapsed() >= MAX {
                            this.stop(cx);
                        }
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            vault: Vault::open(&ctx.vault).ok().map(|v| v.with_agent("app")),
            cache: ctx.cache,
        }
    }

    fn page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        empty_state(
            "Record a voice memo from any note's add box. It's saved next to the note.",
            theme::palette(cx),
        )
    }

    fn live(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let r = recording(cx)?;
        let secs = r.started.elapsed().as_secs();
        Some(
            RecordingPill::new(
                theme::palette(cx),
                format!("{}:{:02}", secs / 60, secs % 60),
            )
            .on_stop(listener(cx, |this, _, _, cx| this.stop(cx)))
            .into_any_element(),
        )
    }
}

impl VoicePlugin {
    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(vault) = self.vault.clone() {
            stop(vault, self.cache.clone(), cx);
        }
        cx.notify();
    }
}

/// Stops the recording and saves it into its note, off the UI thread.
pub fn stop(vault: Vault, cache: PathBuf, cx: &mut App) {
    let mut st = state(cx);
    let Some(r) = st.recording.take() else {
        return;
    };
    let stopped = stop_into(&cache, &r);
    cx.set_global(st);
    cx.refresh_windows();
    let task = cx.background_spawn(async move {
        let (wav, seconds) = stopped?;
        keep(&vault, &r, &wav, seconds)
    });
    cx.spawn(async move |cx| {
        if let Err(e) = task.await {
            let _ = cx.update(|cx| {
                let mut st = state(cx);
                st.said = Some(e);
                cx.set_global(st);
                cx.refresh_windows();
            });
        }
    })
    .detach();
}

/// Stops the recording and saves it into its note before returning, for when Inline is about
/// to quit. Nothing happens if none is running.
pub fn stop_now(vault: &Vault, cache: &std::path::Path, cx: &mut App) -> Result<(), String> {
    let mut st = state(cx);
    let Some(r) = st.recording.take() else {
        return Ok(());
    };
    cx.set_global(st);
    let (wav, seconds) = stop_into(cache, &r)?;
    keep(vault, &r, &wav, seconds)
}

/// Stops the recorder with the memo in a file of its own: the file, and how long it is.
fn stop_into(cache: &std::path::Path, r: &Recording) -> Result<(PathBuf, u32), String> {
    let seconds = u32::try_from(r.started.elapsed().as_secs().max(1)).unwrap_or(u32::MAX);
    let _ = std::fs::create_dir_all(cache);
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let wav = cache.join(format!("memo-{at}.wav"));
    sound::record_stop(&wav)?;
    Ok((wav, seconds))
}

/// Puts a memo's file next to its note.
fn keep(vault: &Vault, r: &Recording, wav: &std::path::Path, seconds: u32) -> Result<(), String> {
    let bytes = std::fs::read(wav).map_err(|e| format!("Couldn't read the memo: {e}"))?;
    vault
        .add_voice_memo(&format!("id:{}", r.note), bytes, seconds)
        .map_err(|e| format!("{e} The recording is kept at {}.", wav.display()))?;
    let _ = std::fs::remove_file(wav);
    Ok(())
}

/// Starts recording for a note. Called from the note's add box.
pub fn start(note: &str, cx: &mut App) -> Result<(), String> {
    if recording(cx).is_some() {
        return Err("A memo is already recording. Stop it first.".into());
    }
    sound::record_start()?;
    let mut st = state(cx);
    st.recording = Some(Recording {
        note: note.to_string(),
        started: Instant::now(),
    });
    cx.set_global(st);
    cx.refresh_windows();
    Ok(())
}

/// The one message waiting for the person, taken once.
pub fn take_said(cx: &mut App) -> Option<String> {
    let mut st = state(cx);
    let said = st.said.take();
    if said.is_some() {
        cx.set_global(st);
    }
    said
}
