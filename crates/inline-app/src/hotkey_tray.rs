//! Dedicated Win32 message-loop thread owning `global-hotkey` and `tray-icon`.
//!
//! Communicates with the GPUI main thread over an `async_channel` for instant wakeup (< 5 ms).

use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PostThreadMessageW, TranslateMessage, WM_APP, WM_HOTKEY,
    WM_QUIT,
};

use crate::settings::parse_hotkey;

/// Events sent from background threads (hotkey, tray, vault watcher) to the GPUI app.
#[derive(Debug, Clone)]
pub enum AppEvent {
    HotkeyPressed { pressed_at: Instant },
    TrayOpen,
    TrayCapture,
    TraySettings,
    TrayQuit,
    VaultChanged,
}

enum HotkeyCmd {
    Rebind(String, mpsc::Sender<Result<(), String>>),
}

pub struct HotkeyTrayHandle {
    thread_id: u32,
    cmd_tx: mpsc::Sender<HotkeyCmd>,
    pub initial_error: Option<String>,
}

impl HotkeyTrayHandle {
    /// Spawns the Win32 hotkey + tray thread. Never fails startup if a hotkey is already taken;
    /// instead records `initial_error` so Settings can explain what happened.
    pub fn spawn(hotkey_spec: String, event_tx: async_channel::Sender<AppEvent>) -> Self {
        let (tid_tx, tid_rx) = mpsc::channel();
        let (status_tx, status_rx) = mpsc::channel::<Option<String>>();
        let (cmd_tx, cmd_rx) = mpsc::channel::<HotkeyCmd>();

        thread::spawn(move || {
            // SAFETY: Win32 GetCurrentThreadId on current thread.
            let tid = unsafe { GetCurrentThreadId() };
            let _ = tid_tx.send(tid);

            let manager = GlobalHotKeyManager::new().ok();
            let mut active_hotkey: Option<HotKey> = None;
            let mut init_err: Option<String> = None;

            if let Some(ref mgr) = manager {
                match parse_hotkey(&hotkey_spec) {
                    Ok(hk) => match mgr.register(hk) {
                        Ok(()) => active_hotkey = Some(hk),
                        Err(e) => {
                            init_err = Some(format!(
                                "{hotkey_spec} is already used by another app ({e}). Pick another shortcut in Settings."
                            ));
                        }
                    },
                    Err(e) => init_err = Some(e),
                }
            } else {
                init_err = Some("Could not start the Windows hotkey manager.".into());
            }

            let menu = Menu::new();
            let item_open = MenuItem::new("Open Inline", true, None);
            let item_capture = MenuItem::new("Quick capture", true, None);
            let item_settings = MenuItem::new("Settings", true, None);
            let item_quit = MenuItem::new("Quit", true, None);
            let id_open = item_open.id().clone();
            let id_capture = item_capture.id().clone();
            let id_settings = item_settings.id().clone();
            let id_quit = item_quit.id().clone();

            let _ = menu.append(&item_open);
            let _ = menu.append(&item_capture);
            let _ = menu.append(&item_settings);
            let _ = menu.append(&item_quit);

            let _tray = make_tray_icon().and_then(|icon| {
                TrayIconBuilder::new()
                    .with_tooltip("Inline")
                    .with_icon(icon)
                    .with_menu(Box::new(menu))
                    .build()
                    .ok()
            });

            let _ = status_tx.send(init_err);

            let hk_rx = GlobalHotKeyEvent::receiver();
            let menu_rx = MenuEvent::receiver();
            let tray_rx = TrayIconEvent::receiver();

            let mut msg = MSG::default();
            // SAFETY: Dedicated Win32 message loop for the thread that created global-hotkey and tray-icon.
            unsafe {
                while GetMessageW(&mut msg, Some(HWND::default()), 0, 0).as_bool() {
                    if msg.message == WM_APP + 2 {
                        while let Ok(HotkeyCmd::Rebind(spec, reply)) = cmd_rx.try_recv() {
                            let res = rebind_hotkey(manager.as_ref(), &mut active_hotkey, &spec);
                            let _ = reply.send(res);
                        }
                        continue;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);

                    if msg.message == WM_HOTKEY {
                        while let Ok(ev) = hk_rx.try_recv() {
                            if ev.state == HotKeyState::Pressed
                                && active_hotkey.is_some_and(|hk| hk.id() == ev.id)
                            {
                                let _ = event_tx.send_blocking(AppEvent::HotkeyPressed {
                                    pressed_at: Instant::now(),
                                });
                            }
                        }
                    }
                    while let Ok(ev) = menu_rx.try_recv() {
                        if ev.id == id_open {
                            let _ = event_tx.send_blocking(AppEvent::TrayOpen);
                        } else if ev.id == id_capture {
                            let _ = event_tx.send_blocking(AppEvent::TrayCapture);
                        } else if ev.id == id_settings {
                            let _ = event_tx.send_blocking(AppEvent::TraySettings);
                        } else if ev.id == id_quit {
                            let _ = event_tx.send_blocking(AppEvent::TrayQuit);
                        }
                    }
                    while let Ok(ev) = tray_rx.try_recv() {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = ev
                        {
                            let _ = event_tx.send_blocking(AppEvent::TrayOpen);
                        }
                    }
                }
            }

            if let (Some(mgr), Some(hk)) = (manager.as_ref(), active_hotkey) {
                let _ = mgr.unregister(hk);
            }
        });

        let thread_id = tid_rx.recv().unwrap_or(0);
        let initial_error = status_rx.recv().ok().flatten();
        Self {
            thread_id,
            cmd_tx,
            initial_error,
        }
    }

    /// Rebinds the global hotkey live when changed in Settings.
    pub fn rebind(&self, spec: String) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx
            .send(HotkeyCmd::Rebind(spec, tx))
            .map_err(|_| "Hotkey thread is not running.".to_string())?;
        if self.thread_id != 0 {
            // SAFETY: Waking our own background Win32 thread with custom WM_APP+2 message.
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, WM_APP + 2, WPARAM(0), LPARAM(0));
            }
        }
        rx.recv()
            .map_err(|_| "Hotkey thread did not respond.".to_string())?
    }

    pub fn shutdown(&self) {
        if self.thread_id != 0 {
            // SAFETY: Posting WM_QUIT to our own background Win32 thread on exit.
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn rebind_hotkey(
    manager: Option<&GlobalHotKeyManager>,
    active: &mut Option<HotKey>,
    spec: &str,
) -> Result<(), String> {
    let mgr = manager.ok_or_else(|| "Windows hotkey manager unavailable.".to_string())?;
    let next = parse_hotkey(spec)?;
    if let Some(old) = *active {
        let _ = mgr.unregister(old);
        *active = None;
    }
    match mgr.register(next) {
        Ok(()) => {
            *active = Some(next);
            Ok(())
        }
        Err(e) => Err(format!("{spec} is already used by another app ({e}).")),
    }
}

fn make_tray_icon() -> Option<Icon> {
    // 16×16 minimal geometric icon: cool blue rounded square with an inline white bar.
    let size = 16usize;
    let mut rgba = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let i = (y * size + x) * 4;
            let corner = (x == 0 || x == 15) && (y == 0 || y == 15);
            if corner {
                continue;
            }
            let in_bar = (x == 7 || x == 8) && (3..=12).contains(&y);
            if in_bar {
                rgba[i..i + 4].copy_from_slice(&[246, 247, 249, 255]);
            } else {
                rgba[i..i + 4].copy_from_slice(&[47, 91, 255, 255]);
            }
        }
    }
    Icon::from_rgba(rgba, size as u32, size as u32).ok()
}
