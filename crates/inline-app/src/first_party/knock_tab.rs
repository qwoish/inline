//! The Knock tab: what Knock's tray is doing, read through its CLI, and
//! Answer in Knock, which opens its tray. Inline never answers for the person and never
//! starts Knock: it asks only while Knock's tray is already running.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{AnyElement, AppContext, Context, Global, IntoElement, Window};
use inline_core::{KnockStatus, knock_open, knock_status};
use inline_ui::plugin::{Plugin, PluginContext, PluginInfo, listener};

use crate::components::empty_state;
use crate::components::knock_page::{KnockPage, KnockRow};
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

pub struct KnockPlugin {
    status: Option<Result<Option<KnockStatus>, String>>,
    view: usize,
    said: Option<String>,
}

impl Plugin for KnockPlugin {
    fn info() -> PluginInfo {
        PluginInfo {
            id: ID,
            name: "Knock",
            about: "Shows what Knock's agents are doing and what waits for your answer.",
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
                let status = match exe {
                    Some(exe) => Some(
                        cx.background_spawn(async move {
                            knock_status(&exe).map_err(|e| e.to_string())
                        })
                        .await,
                    ),
                    None => None,
                };
                let alive = this.update(cx, |this, cx| {
                    let waiting = match &status {
                        Some(Ok(Some(s))) => s.waiting_line(),
                        _ => None,
                    };
                    cx.set_global(KnockWaiting(waiting));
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
        Self {
            status: None,
            view: 0,
            said: None,
        }
    }

    fn page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = theme::palette(cx);
        let status = match &self.status {
            None => {
                return empty_state(
                    "Inline can't find knock.exe. Set where it is in Settings › Plugins.",
                    pal,
                );
            }
            Some(Err(e)) => return empty_state(e.clone(), pal),
            Some(Ok(None)) => {
                return KnockPage::new(pal, Vec::new(), Vec::new(), 0)
                    .not_running(true)
                    .said(self.said.clone())
                    .on_open(listener(cx, |this, _, _, cx| this.open(cx)))
                    .into_any_element();
            }
            Some(Ok(Some(s))) => s.clone(),
        };
        let mut requests = Vec::new();
        if let Some(line) = status.waiting_line() {
            requests.push(KnockRow::Waiting(line.replace(" in Knock.", " for you.")));
        } else {
            requests.push(KnockRow::Line("Nothing is waiting for you.".into()));
        }
        if let Some(lease) = &status.lease {
            requests.push(KnockRow::Line(format!(
                "{} has the mouse and keyboard until {}.",
                lease.chat,
                clock_ms(lease.until)
            )));
        }
        let mut ahead = status.lease.as_ref().map(|l| l.chat.clone());
        for q in &status.input_queue {
            requests.push(KnockRow::Line(match &ahead {
                Some(a) => format!(
                    "{} is waiting for the mouse and keyboard, next after {a}.",
                    q.chat
                ),
                None => format!("{} is waiting for the mouse and keyboard.", q.chat),
            }));
            ahead = Some(q.chat.clone());
        }
        if status.quiet_window.open {
            let q = &status.quiet_window;
            let reason = if q.reason.trim().is_empty() {
                String::new()
            } else {
                format!(": {}", q.reason.trim())
            };
            requests.push(KnockRow::Line(format!(
                "{} asked for quiet until {}{reason}.",
                if q.chat.is_empty() {
                    "An agent"
                } else {
                    &q.chat
                },
                clock_ms(q.until)
            )));
        }
        if !status.presence.message.trim().is_empty() {
            requests.push(KnockRow::Line(status.presence.message.trim().to_string()));
        }
        let agents = status
            .agents
            .iter()
            .map(|a| KnockRow::Agent {
                name: if a.title.trim().is_empty() {
                    a.chat.clone()
                } else {
                    a.title.clone()
                },
                doing: a.status_text.clone(),
            })
            .collect();
        KnockPage::new(pal, requests, agents, self.view)
            .said(self.said.clone())
            .on_view(listener(cx, |this, i: &usize, _, cx| {
                this.view = *i;
                cx.notify();
            }))
            .on_open(listener(cx, |this, _, _, cx| this.open(cx)))
            .into_any_element()
    }
}

impl KnockPlugin {
    /// Opens Knock's tray, where the person answers. This is the one thing that may start it,
    /// because the person asked.
    fn open(&mut self, cx: &mut Context<Self>) {
        let Some(exe) = cx.try_global::<KnockPath>().and_then(|p| p.0.clone()) else {
            return;
        };
        let task = cx.background_spawn(async move { knock_open(&exe).map_err(|e| e.to_string()) });
        cx.spawn(async move |this, cx| {
            let out = task.await;
            let _ = this.update(cx, |this, cx| {
                this.said = Some(match out {
                    Ok(()) => "Opened Knock. Answer there.".into(),
                    Err(e) => e,
                });
                cx.notify();
            });
        })
        .detach();
    }
}

/// Unix milliseconds as local `14:30`.
fn clock_ms(ms: i64) -> String {
    let secs = u64::try_from(ms / 1000).unwrap_or(0);
    crate::platform::local_time(secs)
        .map(|t| format!("{:02}:{:02}", t.hour, t.minute))
        .unwrap_or_else(|| "later".into())
}
