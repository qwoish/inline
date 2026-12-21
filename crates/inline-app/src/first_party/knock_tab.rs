//! The Knock tab: what Knock's tray is doing, read through its CLI, and
//! Answer in Knock, which opens its tray. Inline never answers for the person and never
//! starts Knock: it asks only while Knock's tray is already running.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{AnyElement, AppContext, Context, Global, Window};
use inline_core::{KnockDone, KnockStatus, knock_finished, knock_status};
use inline_ui::plugin::{Plugin, PluginContext, PluginInfo};

use crate::components::empty_state;
use crate::theme;

pub const ID: &str = "knock";

/// How often Inline asks Knock while its tray runs.
const EVERY: Duration = Duration::from_secs(15);

/// Where knock.exe is, from Settings (`knock_exe`), else `knock` on PATH.
#[derive(Clone, Default)]
pub struct KnockPath(pub Option<PathBuf>);

impl Global for KnockPath {}

/// The inbox line while requests wait, for the main window.
#[derive(Clone, Default)]
pub struct KnockWaiting(pub Option<String>);

impl Global for KnockWaiting {}

/// What Knock's bar says, for the Knock page: who's checked in and waiting, and the jobs
/// agents finished. Empty while Knock's tray isn't running or the plugin is off.
#[derive(Clone, Default, PartialEq)]
pub struct KnockLive {
    pub status: Option<KnockStatus>,
    pub done: Vec<KnockDone>,
}

impl Global for KnockLive {}

pub struct KnockPlugin {
    status: Option<Result<Option<KnockStatus>, String>>,
}

impl Plugin for KnockPlugin {
    fn info() -> PluginInfo {
        PluginInfo {
            id: ID,
            name: "Knock",
            about: "Puts what Knock's bar knows on the Knock page: who's working, what they're waiting for, and what they finished.",
        }
    }

    fn new(_ctx: PluginContext, cx: &mut Context<Self>) -> Self {
        // One quiet loop: a process check, and `knock status` only while the tray runs.
        cx.spawn(async move |this, cx| {
            loop {
                let exe = cx
                    .update(|cx| cx.try_global::<KnockPath>().and_then(|p| p.0.clone()))
                    .ok()
                    .flatten();
                let (status, done) = match exe {
                    Some(exe) => {
                        let (status, done) = cx
                            .background_spawn(async move {
                                let status = knock_status(&exe).map_err(|e| e.to_string());
                                // Finished jobs only when the tray answered.
                                let done = match &status {
                                    Ok(Some(_)) => {
                                        knock_finished(&exe).ok().flatten().unwrap_or_default()
                                    }
                                    _ => Vec::new(),
                                };
                                (status, done)
                            })
                            .await;
                        (Some(status), done)
                    }
                    None => (None, Vec::new()),
                };
                let alive = this.update(cx, |this, cx| {
                    let waiting = match &status {
                        Some(Ok(Some(s))) => s.waiting_line(),
                        _ => None,
                    };
                    cx.set_global(KnockWaiting(waiting));
                    let live = KnockLive {
                        status: match &status {
                            Some(Ok(Some(s))) => Some(s.clone()),
                            _ => None,
                        },
                        done,
                    };
                    if cx.try_global::<KnockLive>() != Some(&live) {
                        cx.set_global(live);
                    }
                    if this.status != status {
                        this.status = status;
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
                cx.background_executor().timer(EVERY).await;
            }
        })
        .detach();
        Self { status: None }
    }

    fn page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // What Knock's bar knows is on the Knock page; this page is only reached by an old tab.
        let pal = theme::palette(cx);
        let said = match &self.status {
            None => {
                "Inline can't find knock.exe. Set where it is in Settings › Plugins.".to_string()
            }
            Some(Err(e)) => e.clone(),
            Some(Ok(_)) => "What Knock's bar knows is on the Knock page.".to_string(),
        };
        empty_state(said, pal)
    }
}
