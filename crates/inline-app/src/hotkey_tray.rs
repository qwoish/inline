//! Dedicated Win32 message-loop thread owning `global-hotkey`, `tray-icon` and the snip
//! clipboard listener.
//!
//! Communicates with the GPUI main thread over an `async_channel` for instant wakeup (< 5 ms).

use std::cell::RefCell;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, RemoveClipboardFormatListener,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetSystemMetrics, HWND_MESSAGE, MSG, PostMessageW, PostThreadMessageW, RegisterClassW,
    SM_CXSMICON, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLIPBOARDUPDATE,
    WM_QUIT, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

use crate::keys::{self, Mods};
use crate::platform;

/// Which of Inline's global hotkeys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeySlot {
    /// Shows or hides Inline.
    Show,
    /// Snips part of the screen, then opens Quick capture with it.
    Snip,
    /// Starts recording the screen, or stops.
    Record,
    /// Shows or puts away the Quick note.
    Note,
    /// Opens Quick capture.
    Capture,
    /// Pauses a recording, or goes on with it.
    Pause,
    /// Opens Go to anything.
    Find,
    /// Opens Knock's page.
    Knock,
    /// Opens the Inbox.
    Inbox,
    /// Opens the Clipboard's page.
    Clipboard,
    /// Takes a colour off the screen.
    Colour,
    /// Shows the Ghost, or puts it away.
    Ghost,
}

/// How many hotkeys there are.
pub const SLOTS: usize = 12;

impl HotkeySlot {
    pub const ALL: [HotkeySlot; SLOTS] = [
        HotkeySlot::Show,
        HotkeySlot::Snip,
        HotkeySlot::Record,
        HotkeySlot::Note,
        HotkeySlot::Capture,
        HotkeySlot::Pause,
        HotkeySlot::Find,
        HotkeySlot::Knock,
        HotkeySlot::Inbox,
        HotkeySlot::Clipboard,
        HotkeySlot::Colour,
        HotkeySlot::Ghost,
    ];

    /// Its setting's id.
    pub fn setting(self) -> &'static str {
        match self {
            HotkeySlot::Show => "hotkey",
            HotkeySlot::Snip => "snip_hotkey",
            HotkeySlot::Record => "record_hotkey",
            HotkeySlot::Note => "note_hotkey",
            HotkeySlot::Capture => "capture_hotkey",
            HotkeySlot::Pause => "pause_hotkey",
            HotkeySlot::Find => "find_hotkey",
            HotkeySlot::Knock => "knock_hotkey",
            HotkeySlot::Inbox => "inbox_hotkey",
            HotkeySlot::Clipboard => "clipboard_hotkey",
            HotkeySlot::Colour => "colour_hotkey",
            HotkeySlot::Ghost => "ghost_hotkey",
        }
    }

    /// What a key that has this does, after "already".
    pub fn does(self) -> &'static str {
        match self {
            HotkeySlot::Show => "shows and hides Inline",
            HotkeySlot::Snip => "snips your screen",
            HotkeySlot::Record => "records your screen",
            HotkeySlot::Note => "opens the Quick note",
            HotkeySlot::Capture => "opens Quick capture",
            HotkeySlot::Pause => "pauses a recording",
            HotkeySlot::Find => "opens Go to anything",
            HotkeySlot::Knock => "opens Knock",
            HotkeySlot::Inbox => "opens the Inbox",
            HotkeySlot::Clipboard => "opens the Clipboard",
            HotkeySlot::Colour => "picks a colour",
            HotkeySlot::Ghost => "shows the Ghost",
        }
    }

    /// Its place in [`HotkeySlot::ALL`], for what's kept one per slot.
    pub fn index(self) -> usize {
        self as usize
    }
}

/// Events sent from background threads (hotkey, tray, snip listener, vault watcher) and the
/// hotkey recorder to the GPUI app.
#[derive(Debug, Clone)]
pub enum AppEvent {
    HotkeyPressed(HotkeySlot),
    /// A key pressed while Settings records a hotkey (platform::start_key_capture).
    KeyRecorded {
        vk: u16,
        mods: Mods,
    },
    /// A new image reached the clipboard while a snip was running.
    SnipReady {
        start: u32,
    },
    TrayOpen,
    TrayCapture,
    TraySettings,
    TrayQuit,
    /// A Windows notification was pressed: which button, as notices.rs wrote it.
    NoticeAnswered(String),
    /// Quit although some writing couldn't be saved: you picked that.
    QuitAnyway,
    VaultChanged,
    /// Messages or previews under `activity/` changed: only they are read again.
    ActivityChanged,
}

enum Cmd {
    Set(HotkeySlot, Option<String>, mpsc::Sender<Result<(), String>>),
    SnipStart(u32),
    SnipStop,
    /// The tray shows the icon that's chosen now.
    Icon,
}

/// What the thread does besides listening for snips.
#[derive(Debug, Clone, Copy)]
pub struct ThreadOptions {
    /// Shows the tray icon and its menu.
    pub tray: bool,
    /// Registers global hotkeys. Off for test runs, so they never take a key from the desktop.
    pub hotkeys: bool,
}

pub struct HotkeyTrayHandle {
    thread_id: u32,
    /// The thread's own window, where commands go (0 if it couldn't be made).
    listener: isize,
    /// Whether the tray icon is there, so a closed window can wait behind it.
    pub in_tray: bool,
    cmd_tx: mpsc::Sender<Cmd>,
    /// Why a hotkey didn't register at startup, one per slot.
    pub initial_errors: [Option<String>; SLOTS],
}

const WM_INLINE_CMD: u32 = WM_APP + 2;

/// What the thread's window works through when a command arrives.
struct Commands {
    rx: mpsc::Receiver<Cmd>,
    hotkeys: Hotkeys,
    listener: Option<HWND>,
    tray: Option<TrayMenu>,
}

thread_local! {
    static COMMANDS: RefCell<Option<Commands>> = const { RefCell::new(None) };
    /// The snip listener's state on the hotkey thread: where to send `SnipReady`, and the
    /// clipboard sequence number when the snip started (None when no snip is running).
    static SNIP: RefCell<Option<(async_channel::Sender<AppEvent>, Option<u32>)>> =
        const { RefCell::new(None) };
}

impl HotkeyTrayHandle {
    /// Spawns the Win32 thread. Never fails startup if a hotkey is already taken; instead
    /// records `initial_errors` so Settings can explain what happened.
    pub fn spawn(
        specs: [Option<String>; SLOTS],
        opts: ThreadOptions,
        event_tx: async_channel::Sender<AppEvent>,
    ) -> Self {
        Self::spawn_with_backend(specs, opts, event_tx, || {
            GlobalHotKeyManager::new()
                .map(|m| Box::new(WinHotkeyBackend(m)) as Box<dyn HotkeyBackend>)
                .map_err(|e| format!("Windows hotkeys didn't start ({e})."))
        })
    }

    fn spawn_with_backend<F>(
        specs: [Option<String>; SLOTS],
        opts: ThreadOptions,
        event_tx: async_channel::Sender<AppEvent>,
        make_backend: F,
    ) -> Self
    where
        F: FnOnce() -> Result<Box<dyn HotkeyBackend>, String> + Send + 'static,
    {
        let (tid_tx, tid_rx) = mpsc::channel();
        let (status_tx, status_rx) = mpsc::channel::<([Option<String>; SLOTS], isize, bool)>();
        let (cmd_tx, cmd_rx) = mpsc::channel::<Cmd>();

        thread::spawn(move || {
            // SAFETY: Win32 GetCurrentThreadId on current thread.
            let tid = unsafe { GetCurrentThreadId() };
            let _ = tid_tx.send(tid);

            // Windows hands hotkeys, menu picks and tray clicks to these as they happen, also
            // while the tray menu is open: the menu runs a message loop of its own, so nothing
            // may wait for ours.
            let mut hotkeys = Hotkeys::new(opts.hotkeys, make_backend);
            if opts.hotkeys {
                let (ids, tx) = (hotkeys.ids.clone(), event_tx.clone());
                GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
                    if ev.state == HotKeyState::Pressed
                        && let Some(slot) = slot_of(&ids, ev.id)
                    {
                        let _ = tx.try_send(AppEvent::HotkeyPressed(slot));
                    }
                }));
            }
            let mut init_errs: [Option<String>; SLOTS] = Default::default();
            init_errs[0] = hotkeys.error.clone();
            if init_errs[0].is_none() {
                for (slot, spec) in HotkeySlot::ALL.into_iter().zip(&specs) {
                    if let Err(e) = hotkeys.set(slot, spec.as_deref()) {
                        init_errs[slot.index()] = Some(format!("{e} Record another below."));
                    }
                }
            }

            let tray = opts.tray.then(|| TrayMenu::new(&event_tx)).flatten();
            SNIP.with(|s| *s.borrow_mut() = Some((event_tx.clone(), None)));
            let listener = create_listener_window();

            let in_tray = tray.is_some();
            COMMANDS.with(|s| {
                *s.borrow_mut() = Some(Commands {
                    tray,
                    rx: cmd_rx,
                    hotkeys,
                    listener,
                });
            });

            let _ = status_tx.send((init_errs, listener.map_or(0, |h| h.0 as isize), in_tray));

            let mut msg = MSG::default();
            // SAFETY: Dedicated Win32 message loop for the thread that created global-hotkey,
            // tray-icon and the listener window.
            unsafe {
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    if msg.message == WM_INLINE_CMD {
                        run_commands();
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if let Some(hwnd) = listener {
                    let _ = RemoveClipboardFormatListener(hwnd);
                    let _ = DestroyWindow(hwnd);
                }
            }
            if let Some(mut c) = COMMANDS.with(|s| s.borrow_mut().take()) {
                c.hotkeys.clear();
            }
        });

        let thread_id = tid_rx.recv().unwrap_or(0);
        let (initial_errors, listener, in_tray) = status_rx.recv().unwrap_or_default();
        Self {
            thread_id,
            listener,
            in_tray,
            cmd_tx,
            initial_errors,
        }
    }

    fn post(&self, cmd: Cmd) -> Result<(), String> {
        self.cmd_tx
            .send(cmd)
            .map_err(|_| "The hotkey thread isn't running.".to_string())?;
        // SAFETY: Waking our own background thread with a custom WM_APP message, through its
        // window: an open tray menu passes window messages on but drops a thread's own.
        unsafe {
            if self.listener != 0 {
                let hwnd = HWND(self.listener as *mut _);
                let _ = PostMessageW(Some(hwnd), WM_INLINE_CMD, WPARAM(0), LPARAM(0));
            } else if self.thread_id != 0 {
                let _ = PostThreadMessageW(self.thread_id, WM_INLINE_CMD, WPARAM(0), LPARAM(0));
            }
        }
        Ok(())
    }

    /// Registers `spec` for `slot`, replacing what it had. `None` leaves the slot empty (the
    /// recorder pauses hotkeys this way). On an error the slot is left empty.
    pub fn set(&self, slot: HotkeySlot, spec: Option<String>) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.post(Cmd::Set(slot, spec, tx))?;
        rx.recv_timeout(std::time::Duration::from_secs(3))
            .map_err(|_| "The hotkey thread didn't answer.".to_string())?
    }

    /// Starts listening for a new clipboard image; `seq` is the clipboard's sequence number
    /// when the snip started, so the image already there doesn't count.
    pub fn snip_start(&self, seq: u32) {
        let _ = self.post(Cmd::SnipStart(seq));
    }

    pub fn snip_stop(&self) {
        let _ = self.post(Cmd::SnipStop);
    }

    /// Shows the icon that's chosen now (`app_icon`).
    pub fn show_icon(&self) {
        if self.in_tray {
            let _ = self.post(Cmd::Icon);
        }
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

#[derive(Debug)]
enum HotkeyRegError {
    AlreadyRegistered,
    Other(String),
}

trait HotkeyBackend {
    fn register(&mut self, hk: HotKey) -> Result<(), HotkeyRegError>;
    fn unregister(&mut self, hk: HotKey) -> Result<(), String>;
}

struct WinHotkeyBackend(GlobalHotKeyManager);

impl HotkeyBackend for WinHotkeyBackend {
    fn register(&mut self, hk: HotKey) -> Result<(), HotkeyRegError> {
        self.0.register(hk).map_err(|e| match e {
            global_hotkey::Error::AlreadyRegistered(_) => HotkeyRegError::AlreadyRegistered,
            other => HotkeyRegError::Other(other.to_string()),
        })
    }

    fn unregister(&mut self, hk: HotKey) -> Result<(), String> {
        self.0.unregister(hk).map_err(|e| e.to_string())
    }
}

/// The registered hotkeys, one per slot.
struct Hotkeys {
    manager: Option<Box<dyn HotkeyBackend>>,
    enabled: bool,
    error: Option<String>,
    active: [Option<HotKey>; SLOTS],
    /// The ids of `active`, for the handler Windows calls.
    ids: HotkeyIds,
}

type HotkeyIds = Arc<Mutex<[Option<u32>; SLOTS]>>;

fn slot_of(ids: &HotkeyIds, id: u32) -> Option<HotkeySlot> {
    let ids = ids
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    HotkeySlot::ALL
        .into_iter()
        .find(|s| ids[s.index()] == Some(id))
}

impl Hotkeys {
    fn new<F>(enabled: bool, make_backend: F) -> Self
    where
        F: FnOnce() -> Result<Box<dyn HotkeyBackend>, String>,
    {
        let (manager, error) = if enabled {
            match make_backend() {
                Ok(m) => (Some(m), None),
                Err(e) => (None, Some(e)),
            }
        } else {
            (None, None)
        };
        Self {
            manager,
            enabled,
            error,
            active: Default::default(),
            ids: HotkeyIds::default(),
        }
    }

    fn set(&mut self, slot: HotkeySlot, spec: Option<&str>) -> Result<(), String> {
        let done = self.register(slot, spec);
        *self
            .ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            self.active.map(|hk| hk.map(|h| h.id()));
        done
    }

    fn register(&mut self, slot: HotkeySlot, spec: Option<&str>) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        let Some(ref mut mgr) = self.manager else {
            return Err(self
                .error
                .clone()
                .unwrap_or_else(|| "Windows hotkeys aren't running.".into()));
        };
        if let Some(old) = self.active[slot.index()].take() {
            let _ = mgr.unregister(old);
        }
        let Some(spec) = spec else {
            return Ok(());
        };
        let hk = keys::parse(spec)?.to_global();
        match mgr.register(hk) {
            Ok(()) => {
                self.active[slot.index()] = Some(hk);
                Ok(())
            }
            Err(HotkeyRegError::AlreadyRegistered) => {
                Err(format!("{spec} is already taken by another app."))
            }
            Err(HotkeyRegError::Other(e)) => {
                Err(format!("Windows wouldn't register {spec} ({e})."))
            }
        }
    }

    fn clear(&mut self) {
        if let Some(ref mut mgr) = self.manager {
            for hk in self.active.iter_mut().filter_map(Option::take) {
                let _ = mgr.unregister(hk);
            }
        }
    }
}

struct TrayMenu {
    icon: tray_icon::TrayIcon,
}

impl TrayMenu {
    fn new(event_tx: &async_channel::Sender<AppEvent>) -> Option<Self> {
        let menu = Menu::new();
        let open = MenuItem::new("Open Inline", true, None);
        let capture = MenuItem::new("Quick capture", true, None);
        let note = MenuItem::new("Quick note", true, None);
        let settings = MenuItem::new("Settings", true, None);
        let quit = MenuItem::new("Quit", true, None);
        for item in [&open, &capture, &note, &settings, &quit] {
            let _ = menu.append(item);
        }
        let icon = TrayIconBuilder::new()
            .with_tooltip("Inline")
            .with_icon(make_tray_icon()?)
            .with_menu(Box::new(menu))
            // A left click opens Inline; the menu is on the right button.
            .with_menu_on_left_click(false)
            .build()
            .ok()?;
        let picks = [
            (open.id().clone(), AppEvent::TrayOpen),
            (capture.id().clone(), AppEvent::TrayCapture),
            (note.id().clone(), AppEvent::HotkeyPressed(HotkeySlot::Note)),
            (settings.id().clone(), AppEvent::TraySettings),
            (quit.id().clone(), AppEvent::TrayQuit),
        ];
        let tx = event_tx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |ev: MenuEvent| {
            if let Some((_, pick)) = picks.iter().find(|(id, _)| *id == ev.id) {
                let _ = tx.try_send(pick.clone());
            }
        })));
        let tx = event_tx.clone();
        TrayIconEvent::set_event_handler(Some(move |ev| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                let _ = tx.try_send(AppEvent::TrayOpen);
            }
        }));
        Some(Self { icon })
    }
}

/// Works through the commands waiting for this thread.
fn run_commands() {
    COMMANDS.with(|s| {
        // Busy: registering a hotkey let the next command in. The loop below takes it too.
        let Ok(mut s) = s.try_borrow_mut() else {
            return;
        };
        let Some(c) = s.as_mut() else { return };
        while let Ok(cmd) = c.rx.try_recv() {
            match cmd {
                Cmd::Set(slot, spec, reply) => {
                    let _ = reply.send(c.hotkeys.set(slot, spec.as_deref()));
                }
                Cmd::SnipStart(seq) => snip_listen(c.listener, Some(seq)),
                Cmd::SnipStop => snip_listen(c.listener, None),
                Cmd::Icon => {
                    if let Some(tray) = &c.tray {
                        let _ = tray.icon.set_icon(make_tray_icon());
                    }
                }
            }
        }
    });
}

/// A message-only window on this thread, so `AddClipboardFormatListener` has somewhere to send
/// `WM_CLIPBOARDUPDATE`.
fn create_listener_window() -> Option<HWND> {
    let class = w!("InlineSnipListener");
    // SAFETY: Registering a window class and creating a message-only window owned by this
    // thread; the class name is a static wide string and the procedure is `listener_proc`.
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        let instance = HINSTANCE(module.0);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(listener_proc),
            hInstance: instance,
            lpszClassName: class,
            ..Default::default()
        };
        // 0 means the class exists already (a second thread in tests), which is fine.
        let _ = RegisterClassW(&wc);
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance),
            None,
        )
        .ok()
    }
}

/// Starts (`Some(seq)`) or stops (`None`) listening for a new clipboard image.
fn snip_listen(listener: Option<HWND>, seq: Option<u32>) {
    let Some(hwnd) = listener else {
        return;
    };
    let was = SNIP.with(|s| {
        let mut s = s.borrow_mut();
        let slot = s.as_mut().map(|(_, st)| st);
        slot.and_then(|st| std::mem::replace(st, seq))
    });
    // SAFETY: Adding or removing our own message-only window as a clipboard listener.
    unsafe {
        match (was.is_some(), seq.is_some()) {
            (false, true) => {
                let _ = AddClipboardFormatListener(hwnd);
            }
            (true, false) => {
                let _ = RemoveClipboardFormatListener(hwnd);
            }
            _ => {}
        }
    }
}

// Unsafe because Windows calls it as the listener window's procedure with raw arguments; it
// only reads them and hands the rest to DefWindowProcW.
unsafe extern "system" fn listener_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_INLINE_CMD {
        run_commands();
        return LRESULT(0);
    }
    if msg == WM_CLIPBOARDUPDATE {
        let (seq, image) = (
            platform::clipboard_sequence(),
            platform::clipboard_has_image(),
        );
        let ready = SNIP.with(|s| {
            let mut s = s.borrow_mut();
            match s.as_mut() {
                Some((tx, st)) if image && seq != 0 => {
                    let start = st.filter(|start| *start != seq)?;
                    *st = None;
                    Some((tx.clone(), start))
                }
                _ => None,
            }
        });
        if let Some((tx, start)) = ready {
            // SAFETY: Removing our own listener window after the snip arrived.
            unsafe {
                let _ = RemoveClipboardFormatListener(hwnd);
            }
            let _ = tx.try_send(AppEvent::SnipReady { start });
        }
        return LRESULT(0);
    }
    // SAFETY: Default handling for every other message to our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Inline's own icon, at the size the tray shows.
fn make_tray_icon() -> Option<Icon> {
    // SAFETY: Reads a size.
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
    Icon::from_resource(crate::app_icon::resource(), Some((size, size))).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex};

    /// A combination nobody presses, used with a simulated registry so automated tests never
    /// register real Windows global hotkeys on the user's desktop.
    const RARE: &str = "Ctrl+Alt+Shift+F23";

    #[derive(Clone, Default)]
    struct SimulatedRegistry(Arc<Mutex<HashSet<u32>>>);

    impl SimulatedRegistry {
        fn register(&self, hk: HotKey) -> Result<(), HotkeyRegError> {
            let mut set = self.0.lock().unwrap();
            if set.insert(hk.id()) {
                Ok(())
            } else {
                Err(HotkeyRegError::AlreadyRegistered)
            }
        }

        fn unregister(&self, hk: HotKey) -> Result<(), String> {
            self.0.lock().unwrap().remove(&hk.id());
            Ok(())
        }
    }

    fn only_show() -> [Option<String>; SLOTS] {
        HotkeySlot::ALL.map(|s| (s == HotkeySlot::Show).then(|| RARE.into()))
    }

    impl HotkeyBackend for SimulatedRegistry {
        fn register(&mut self, hk: HotKey) -> Result<(), HotkeyRegError> {
            SimulatedRegistry::register(self, hk)
        }

        fn unregister(&mut self, hk: HotKey) -> Result<(), String> {
            SimulatedRegistry::unregister(self, hk)
        }
    }

    #[test]
    fn pausing_frees_the_key_and_a_taken_key_is_refused() {
        let registry = SimulatedRegistry::default();
        let backend = registry.clone();
        let (tx, _rx) = async_channel::unbounded();
        let handle = HotkeyTrayHandle::spawn_with_backend(
            only_show(),
            ThreadOptions {
                tray: false,
                hotkeys: true,
            },
            tx,
            move || Ok(Box::new(backend)),
        );
        assert!(handle.initial_errors.iter().all(Option::is_none));
        let rare = keys::parse(RARE).unwrap().to_global();
        assert!(registry.register(rare).is_err(), "Inline holds the key");

        // Paused while recording: someone else can have it.
        handle.set(HotkeySlot::Show, None).unwrap();
        registry.register(rare).unwrap();

        // Now it's taken, and Inline says so plainly.
        let err = handle.set(HotkeySlot::Show, Some(RARE.into())).unwrap_err();
        assert_eq!(err, format!("{RARE} is already taken by another app."));

        registry.unregister(rare).unwrap();
        handle.set(HotkeySlot::Show, Some(RARE.into())).unwrap();
        handle.set(HotkeySlot::Show, None).unwrap();
        handle.shutdown();
    }

    #[test]
    fn test_runs_never_register_hotkeys() {
        const RARE: &str = "Ctrl+Alt+Shift+F22";
        let registry = SimulatedRegistry::default();
        let backend = registry.clone();
        let (tx, _rx) = async_channel::unbounded();
        let handle = HotkeyTrayHandle::spawn_with_backend(
            only_show(),
            ThreadOptions {
                tray: false,
                hotkeys: false,
            },
            tx,
            move || Ok(Box::new(backend)),
        );
        let rare = keys::parse(RARE).unwrap().to_global();
        registry.register(rare).unwrap();
        assert_eq!(handle.set(HotkeySlot::Show, Some(RARE.into())), Ok(()));
        registry.unregister(rare).unwrap();
        handle.shutdown();
    }
}
