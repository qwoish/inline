// A window app: no console opens with it. Output still reaches a pipe (the test kit).
#![cfg_attr(not(test), windows_subsystem = "windows")]
//! Inline's desktop app (editing, Review, Remove, Search, Capture, Tray, Settings,
//! live vault watching, single instance, start at login).

mod clipboard;
mod components;
mod design_rules;
mod first_party;
mod hotkey_tray;
mod keys;
mod markdown;
mod marks;
mod model;
mod needs;
mod note_editor;
mod notes_model;
mod platform;
mod plugin_ui;
mod settings;
mod tabs;
mod thumbs;
mod tier2;
mod views;
mod watcher;

pub(crate) use inline_ui::{assets, theme};
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowKind, WindowOptions,
};
use gpui_component::Root;
use inline_core::Vault;

use crate::clipboard::ClipboardTracker;
use crate::components::CaptureKind;
use crate::hotkey_tray::{AppEvent, HotkeySlot, HotkeyTrayHandle, ThreadOptions};
use crate::platform::SingleInstanceGuard;
use crate::settings::{AppSettings, Appearance};
use crate::views::capture_window::{CaptureInit, CaptureStart, CaptureWindow};
use crate::views::main_window::{LaunchOptions, MainWindow, MainWindowInit};
use crate::watcher::VaultWatcher;

struct CliArgs {
    vault: Option<PathBuf>,
    settings: Option<PathBuf>,
    hotkey_override: Option<String>,
    launch: LaunchOptions,
    window_size: Option<(f32, f32)>,
    allow_multiple: bool,
    no_tray: bool,
    no_clipboard: bool,
    /// Opens windows outside every monitor without focus (for screenshots while you work).
    offscreen: bool,
    minimized: bool,
    standalone_capture: bool,
    capture_init: CaptureInit,
}

fn parse_args() -> CliArgs {
    let mut args = std::env::args().skip(1);
    let mut vault = None;
    let mut settings = None;
    let mut hotkey_override = None;
    let mut launch = LaunchOptions::default();
    let mut window_size = None;
    let mut allow_multiple = false;
    let mut no_tray = false;
    let mut no_clipboard = false;
    let mut offscreen = false;
    let mut minimized = false;
    let mut standalone_capture = false;
    let mut capture_init = CaptureInit::default();

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--vault" => {
                if let Some(v) = args.next() {
                    vault = Some(PathBuf::from(v));
                }
            }
            "--settings-file" => {
                if let Some(s) = args.next() {
                    settings = Some(PathBuf::from(s));
                }
            }
            "--hotkey" => {
                if let Some(h) = args.next() {
                    hotkey_override = Some(h);
                }
            }
            "--profile" => {
                if let Some(p) = args.next() {
                    launch.profile = p.clone();
                    launch.start_home = false;
                    capture_init.initial_profile = Some(p);
                }
            }
            "--home" => launch.start_home = true,
            "--sample-plugins" => launch.sample_plugins = true,
            "--tour" => {
                launch.start_tour = Some(args.next().and_then(|n| n.parse().ok()).unwrap_or(0));
            }
            "--no-plugins" => launch.no_plugins = true,
            "--tool" => launch.start_tool = args.next(),
            "--tool-file" => launch.start_tool_file = args.next(),
            "--markup" => launch.start_markup = args.next(),
            "--plugin-tab" => {
                if let Some(id) = args.next() {
                    launch.start_plugin_tab = Some(id);
                    launch.sample_plugins = true;
                }
            }
            "--theme" => {
                if let Some(t) = args.next() {
                    let app = if t.eq_ignore_ascii_case("night") || t.eq_ignore_ascii_case("dark") {
                        Appearance::Night
                    } else if t.eq_ignore_ascii_case("follow") {
                        Appearance::FollowWindows
                    } else {
                        Appearance::Day
                    };
                    launch.appearance_override = Some(app);
                }
            }
            "--scale" => {
                if let Some(s) = args.next()
                    && let Ok(val) = s.trim_end_matches('%').parse::<f32>()
                {
                    launch.scale_override = Some(if val > 10.0 { val / 100.0 } else { val });
                }
            }
            "--open" => {
                if let Some(i) = args.next()
                    && let Ok(idx) = i.parse::<usize>()
                {
                    launch.open_index = Some(idx);
                }
            }
            "--edit" => {
                if let Some(i) = args.next()
                    && let Ok(idx) = i.parse::<usize>()
                {
                    launch.start_edit_index = Some(idx);
                }
            }
            "--size" => {
                if let Some(s) = args.next()
                    && let Some((w, h)) = s.split_once(['x', 'X'])
                    && let (Ok(w), Ok(h)) = (w.parse::<f32>(), h.parse::<f32>())
                {
                    window_size = Some((w, h));
                }
            }
            "--at" => launch.start_at = args.next(),
            "--agent-view" => launch.start_agent_view = true,
            "--search" => launch.start_search_open = true,
            "--search-query" => {
                if let Some(q) = args.next() {
                    launch.start_search_open = true;
                    launch.start_search_query = Some(q);
                }
            }
            "--settings" => launch.start_settings_open = true,
            "--project" => {
                if let Some(n) = args.next() {
                    launch.start_project = Some(n);
                }
            }
            "--project-folder" => {
                if let Some(folder) = args.next() {
                    launch.start_project_folders.push(PathBuf::from(folder));
                }
            }
            "--project-commit" => launch.start_project_commit = true,
            "--offscreen-keys" => launch.offscreen_keys = args.next(),
            "--project-agent" => launch.start_project_agent = true,
            "--saved" => launch.start_saved = true,
            "--saved-item" => launch.start_saved_item = args.next(),
            "--workflows" => launch.start_workflows = true,
            "--inbox" => launch.start_needs_expanded = true,
            "--notes" => launch.start_notes = Some(0),
            "--letters" => launch.start_notes = Some(1),
            "--note" => {
                if let Some(id) = args.next() {
                    launch.start_note = Some(id);
                }
            }
            "--letter-agents" => launch.start_letter_agents = true,
            "--note-add" => {
                if let Some(t) = args.next() {
                    launch.start_note_add = Some(t);
                }
            }
            "--note-draft" => {
                if let Some(t) = args.next() {
                    launch.start_note_draft = Some(t);
                }
            }
            "--note-edit" => {
                if let Some(i) = args.next()
                    && let Ok(i) = i.parse::<usize>()
                {
                    launch.start_note_edit = Some(i);
                }
            }
            "--note-edit-text" => {
                if let Some(t) = args.next() {
                    launch.start_note_edit_text = Some(t);
                }
            }
            "--note-edit-save-after" => {
                if let Some(ms) = args.next()
                    && let Ok(ms) = ms.parse::<u64>()
                {
                    launch.start_note_edit_save_after_ms = Some(ms);
                }
            }
            "--note-edit-reselect" => {
                launch.start_note_edit_reselect = args.next().and_then(|i| i.parse().ok());
            }
            "--note-menu" => launch.start_note_menu = true,
            "--note-link" => {
                if let Some(q) = args.next() {
                    launch.start_note_link = Some(q);
                }
            }
            "--gallery" => {
                launch.start_gallery = true;
                launch.start_home = false;
            }
            "--photo" => {
                if let Some(i) = args.next()
                    && let Ok(idx) = i.parse::<usize>()
                {
                    launch.start_gallery = true;
                    launch.start_photo = Some(idx);
                    launch.start_home = false;
                }
            }
            "--paste-photo" => {
                if let Some(p) = args.next() {
                    launch.start_paste_photo = Some(PathBuf::from(p));
                    launch.start_home = false;
                }
            }
            "--paste-words" => {
                if let Some(w) = args.next() {
                    launch.start_paste_words = Some(w);
                }
            }
            "--paste-liked" => launch.start_paste_liked = true,
            "--needs-expanded" => launch.start_needs_expanded = true,
            "--bench-gallery" => {
                launch.bench_gallery = true;
                launch.start_gallery = true;
                launch.start_home = false;
            }
            "--bench-4c" => {
                launch.bench_4c = true;
            }
            "--show-fix" => launch.start_show_fix = true,
            "--request" => {
                if let Some(id) = args.next() {
                    launch.start_request = Some(id);
                }
            }
            "--answer" => {
                launch.start_answer = match args.next().as_deref() {
                    Some("approve") => Some(inline_core::ReviewStatus::Approved),
                    Some("send-back") => Some(inline_core::ReviewStatus::SentBack),
                    _ => None,
                };
            }
            "--undo-after" => {
                if let Some(ms) = args.next()
                    && let Ok(ms) = ms.parse::<u64>()
                {
                    launch.undo_after_ms = Some(ms);
                }
            }
            "--review" => launch.start_review = true,
            "--record-hotkey" => {
                launch.start_settings_open = true;
                launch.start_recording = true;
            }
            "--press-hotkey" => {
                if let Some(k) = args.next() {
                    launch.start_settings_open = true;
                    launch.start_recording = true;
                    launch.press_hotkey = Some(k);
                }
            }
            "--snip" => capture_init.start_snip = true,
            "--no-screenclip" => capture_init.launch_screenclip = false,
            "--allow-multiple" => allow_multiple = true,
            "--no-tray" => no_tray = true,
            "--no-clipboard" => no_clipboard = true,
            "--offscreen" => {
                offscreen = true;
                no_clipboard = true;
            }
            "--minimized" => minimized = true,
            "--capture" => {
                standalone_capture = true;
                capture_init.standalone = true;
                allow_multiple = true;
                no_tray = true;
            }
            "--capture-title" => {
                if let Some(t) = args.next() {
                    capture_init.initial_title = Some(t);
                }
            }
            "--capture-why" => {
                if let Some(w) = args.next() {
                    capture_init.initial_why = Some(w);
                }
            }
            "--capture-kind" => {
                capture_init.start.kind = match args.next().as_deref() {
                    Some("dislike") => Some(CaptureKind::Dislike),
                    Some("like") => Some(CaptureKind::Like),
                    Some("never") => Some(CaptureKind::Never),
                    Some("always") => Some(CaptureKind::Always),
                    Some("memory") => Some(CaptureKind::Memory),
                    Some("reference") => Some(CaptureKind::Reference),
                    Some("note") => Some(CaptureKind::Note),
                    Some("letter") => Some(CaptureKind::Letter),
                    Some("add") => Some(CaptureKind::AddToNote),
                    Some("website") => Some(CaptureKind::Website),
                    Some("picture") => Some(CaptureKind::SavedPicture),
                    _ => None,
                };
            }
            "--capture-menu" => capture_init.start_menu = Some(false),
            "--capture-menu2" => capture_init.start_menu = Some(true),
            "--capture-save" => capture_init.start_save = true,
            "--capture-image" => {
                if let Some(p) = args.next() {
                    capture_init.initial_image =
                        ClipboardTracker::from_file(std::path::Path::new(&p));
                }
            }
            _ => {}
        }
    }

    if !offscreen {
        launch.start_note_edit_reselect = None;
    }
    CliArgs {
        vault,
        settings,
        hotkey_override,
        launch,
        window_size,
        allow_multiple,
        no_tray,
        no_clipboard,
        offscreen,
        minimized,
        standalone_capture,
        capture_init,
    }
}

/// Writes what happened to the crash log when Inline panics, then lets the usual report run.
/// A plugin's contained panic is logged without "Inline stopped" at the next start.
fn record_crashes() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let thread = std::thread::current();
        let what = format!(
            "{info}\nThread: {}\n\n{}",
            thread.name().unwrap_or("unnamed"),
            std::backtrace::Backtrace::force_capture()
        );
        inline_core::crash::record(
            &inline_core::cache_dir(),
            env!("CARGO_PKG_VERSION"),
            &what,
            now,
            !inline_ui::plugin::containing(),
        );
        usual(info);
    }));
}

fn main() {
    record_crashes();
    let mut cli = parse_args();

    // Single-instance check. Bypassable with `--allow-multiple` for isolated tests.
    let _instance_guard = if cli.allow_multiple {
        None
    } else {
        match SingleInstanceGuard::acquire() {
            Some(g) => Some(g),
            None => return,
        }
    };

    if !cli.offscreen {
        let _ = clipboard::cleanup_legacy_temp_previews(&std::env::temp_dir());
        cli.launch.crash_log = inline_core::crash::take_unseen(&inline_core::cache_dir());
    }

    let settings_path = cli.settings.unwrap_or_else(AppSettings::default_path);
    let (mut settings, settings_problem) = AppSettings::load_reporting(&settings_path);
    cli.launch.settings_problem = settings_problem;
    settings::apply_themes(&settings, &settings::themes_dir(&settings_path));
    if let Some(hk) = cli.hotkey_override {
        settings.hotkey = hk;
    }
    let root = cli
        .vault
        .or_else(|| settings.vault.as_ref().map(PathBuf::from))
        .unwrap_or_else(Vault::default_root);

    let vault = match Vault::open(&root) {
        Ok(v) => v.with_agent("app"),
        Err(e) => {
            platform::say_problem(
                &format!("Inline couldn't open the vault: {e}"),
                cli.offscreen,
            );
            std::process::exit(1);
        }
    };

    let (event_tx, event_rx) = async_channel::unbounded::<AppEvent>();
    // The thread always runs, because the snip listens on it. Test runs (`--no-tray`) get no
    // tray icon and never register global hotkeys.
    let hotkey_handle = Some(Rc::new(HotkeyTrayHandle::spawn(
        settings.hotkey.clone(),
        settings.snip_hotkey.clone(),
        ThreadOptions {
            tray: !cli.no_tray,
            hotkeys: !cli.no_tray,
        },
        event_tx.clone(),
    )));
    let _watcher = if cli.standalone_capture {
        None
    } else {
        Some(VaultWatcher::spawn(root.clone(), event_tx.clone()))
    };
    let clipboard = if cli.standalone_capture || cli.no_clipboard {
        ClipboardTracker::default()
    } else {
        // Every picture copied is kept for the Clipboard view while that plugin is on.
        let keep = vault.clone();
        ClipboardTracker::start(Some(Box::new(move |img: &clipboard::CapturedImage| {
            if first_party::clipboard_view::keeping() {
                let _ = keep.keep_clip(&img.to_vec());
            }
        })))
    };
    let clipboard_for_shutdown = clipboard.clone();

    let app = Application::new().with_assets(assets::InlineAssets);
    app.run(move |cx: &mut App| {
        gpui_component::init(cx);
        if let Err(e) = assets::register_fonts(cx) {
            eprintln!("Warning: failed to register embedded Geist fonts: {e}");
        }

        // Standalone Capture window mode (used for deterministic screenshot capture & testing).
        if cli.standalone_capture {
            let appearance = cli
                .launch
                .appearance_override
                .unwrap_or(settings.appearance);
            let mode = appearance.resolve(platform::windows_prefers_dark());
            let scale = cli.launch.scale_override.unwrap_or(settings.ui_scale);
            let has_img = cli.capture_init.initial_image.is_some();
            let sz = theme::capture_window_size(scale, has_img);
            let bounds = Bounds::centered(None, sz, cx);
            let offscreen = cli.offscreen;
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                focus: !offscreen,
                show: !offscreen,
                kind: WindowKind::PopUp,
                titlebar: Some(TitlebarOptions {
                    title: Some("Inline Capture".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                ..Default::default()
            };
            let mut cap_init = cli.capture_init;
            cap_init.theme_mode = mode;
            cap_init.ui_scale = scale;
            cap_init.offscreen = offscreen;
            cap_init.hotkeys = hotkey_handle.clone();
            let cap = cx.open_window(opts, move |window, cx| {
                if offscreen {
                    show_window_offscreen(window, sz, cx);
                }
                let view =
                    cx.new(|cx| CaptureWindow::new(vault, clipboard, cap_init, None, window, cx));
                cx.new(|cx| Root::new(view, window, cx))
            });
            // The snip listener's answer reaches the standalone window too.
            if let Ok(cap_h) = cap {
                cx.spawn(async move |cx| {
                    while let Ok(ev) = event_rx.recv().await {
                        if let AppEvent::SnipReady { start, sequence } = ev {
                            let _ = cx.update(|cx| {
                                with_capture(cap_h, cx, |c, window, cx| {
                                    c.finish_snip(start, sequence, window, cx)
                                })
                            });
                        }
                    }
                })
                .detach();
            }
            if !cli.offscreen {
                cx.activate(true);
            }
            return;
        }

        let initial_size = match cli.window_size {
            Some((w, h)) => theme::window_size(w, h),
            None => theme::default_window_size(),
        };
        let main_bounds = Bounds::centered(None, initial_size, cx);
        let main_opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(main_bounds)),
            focus: !cli.offscreen,
            window_min_size: Some(theme::min_window_size()),
            show: !cli.minimized && !cli.offscreen,
            titlebar: Some(TitlebarOptions {
                title: Some("Inline".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            ..Default::default()
        };

        // Pre-warm hidden Capture PopUp window (starts hidden via `show: false`, ~2 ms reveal).
        let init_appearance = cli
            .launch
            .appearance_override
            .unwrap_or(settings.appearance);
        let init_mode = init_appearance.resolve(platform::windows_prefers_dark());
        let init_scale = cli.launch.scale_override.unwrap_or(settings.ui_scale);
        let cap_bounds = Bounds::centered(None, theme::capture_window_size(init_scale, true), cx);
        let cap_opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(cap_bounds)),
            kind: WindowKind::PopUp,
            show: false,
            titlebar: Some(TitlebarOptions {
                title: Some("Inline Capture".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            ..Default::default()
        };

        type MainSlot = Option<(gpui::Entity<MainWindow>, gpui::AnyWindowHandle)>;
        let main_entity_slot: Rc<std::cell::RefCell<MainSlot>> =
            Rc::new(std::cell::RefCell::new(None));
        let main_for_cap = Rc::clone(&main_entity_slot);
        let main_for_markup = Rc::clone(&main_entity_slot);
        let open_tx = event_tx.clone();

        let hk_for_capture = hotkey_handle.clone();
        let launch_screenclip = cli.capture_init.launch_screenclip;
        let capture_window = cx
            .open_window(cap_opts, {
                let vault = vault.clone();
                let clipboard = clipboard.clone();
                move |window, cx| {
                    let on_saved = Rc::new(move |saved, cx: &mut App| {
                        let slot = main_for_cap.borrow().clone();
                        if let Some((main_ent, handle)) = slot {
                            let _ = handle.update(cx, |_, window, cx| {
                                main_ent.update(cx, |m, cx| m.on_capture_saved(saved, window, cx))
                            });
                        }
                    });
                    let on_mark_up: views::capture_window::MarkUpCallback =
                        Rc::new(move |rel: String, cx: &mut App| {
                            first_party::open_in_markup(&rel, cx);
                            if let Some((_, handle)) = main_for_markup.borrow().clone() {
                                let _ = handle.update(cx, |_, window, _| window.activate_window());
                            }
                            let _ = open_tx.try_send(AppEvent::TrayOpen);
                        });
                    let cap_view = cx.new(|cx| {
                        let mut c = CaptureWindow::new(
                            vault,
                            clipboard,
                            CaptureInit {
                                theme_mode: init_mode,
                                ui_scale: init_scale,
                                hotkeys: hk_for_capture,
                                launch_screenclip,
                                ..Default::default()
                            },
                            Some(on_saved),
                            window,
                            cx,
                        );
                        c.set_on_mark_up(on_mark_up);
                        c
                    });
                    cx.new(|cx| Root::new(cap_view, window, cx))
                }
            })
            .ok();

        let cap_for_theme = capture_window;
        let on_appearance_changed = Rc::new(move |mode, scale, cx: &mut App| {
            if let Some(cap_h) = cap_for_theme {
                let _ = cap_h.update(cx, |root, window, cx| {
                    if let Ok(cap_ent) = root.view().clone().downcast::<CaptureWindow>() {
                        cap_ent.update(cx, |c, cx| c.set_appearance(mode, scale, window, cx));
                    }
                });
            }
        });

        let cap_for_ctrl_n = capture_window;
        let on_open_capture = Rc::new(move |start: CaptureStart, cx: &mut App| {
            if let Some(cap_h) = cap_for_ctrl_n {
                let _ = cap_h.update(cx, |root, window, cx| {
                    if let Ok(cap_ent) = root.view().clone().downcast::<CaptureWindow>() {
                        cap_ent.update(cx, |c, cx| c.show_capture(start, window, cx));
                    }
                });
            }
        });

        let main_hwnd_slot: Rc<std::cell::Cell<Option<isize>>> =
            Rc::new(std::cell::Cell::new(None));
        let main_hwnd_writer = Rc::clone(&main_hwnd_slot);
        let main_slot_writer = Rc::clone(&main_entity_slot);
        let hk_for_main = hotkey_handle.clone();

        let offscreen = cli.offscreen;
        let main_window = match cx.open_window(main_opts, move |window, cx| {
            main_hwnd_writer.set(platform::hwnd_of(window));
            if offscreen {
                show_window_offscreen(window, initial_size, cx);
            }
            let view = cx.new(|cx| {
                MainWindow::new(
                    vault,
                    MainWindowInit {
                        settings,
                        settings_path,
                        hotkey_handle: hk_for_main,
                        clipboard_allowed: !cli.no_clipboard,
                        file_picker_allowed: !cli.offscreen,
                        event_tx: event_tx.clone(),
                        launch: cli.launch,
                        on_appearance_changed: Some(on_appearance_changed),
                        on_open_capture: Some(on_open_capture),
                    },
                    window,
                    cx,
                )
            });
            *main_slot_writer.borrow_mut() = Some((view.clone(), window.window_handle()));
            cx.new(|cx| Root::new(view, window, cx))
        }) {
            Ok(h) => h,
            Err(e) => {
                platform::say_problem(&format!("Inline couldn't open the window: {e}"), offscreen);
                cx.quit();
                return;
            }
        };

        // Background event dispatcher: hotkey, tray menu, and live vault watcher.
        let hk_for_shutdown = hotkey_handle.clone();
        cx.spawn(async move |cx| {
            while let Ok(ev) = event_rx.recv().await {
                match ev {
                    AppEvent::HotkeyPressed(HotkeySlot::Show) => {
                        let _ = cx.update(|cx| {
                            if let Some(hwnd) = main_hwnd_slot.get() {
                                let shown = platform::toggle_main_window(hwnd);
                                if shown {
                                    let _ = main_window.update(cx, |_, window, _| {
                                        window.activate_window();
                                    });
                                }
                            }
                        });
                    }
                    AppEvent::HotkeyPressed(HotkeySlot::Snip) => {
                        if let Some(cap_h) = capture_window {
                            let _ = cx.update(|cx| {
                                with_capture(cap_h, cx, |c, window, cx| {
                                    c.start_snip(false, window, cx)
                                })
                            });
                        }
                    }
                    AppEvent::SnipReady { start, sequence } => {
                        if let Some(cap_h) = capture_window {
                            let _ = cx.update(|cx| {
                                with_capture(cap_h, cx, |c, window, cx| {
                                    c.finish_snip(start, sequence, window, cx)
                                })
                            });
                        }
                    }
                    AppEvent::KeyRecorded { vk, mods } => {
                        let _ = cx.update(|cx| {
                            let _ = main_window.update(cx, |root, _window, cx| {
                                if let Ok(main_ent) = root.view().clone().downcast::<MainWindow>() {
                                    main_ent.update(cx, |m, cx| m.on_key_recorded(vk, mods, cx));
                                }
                            });
                        });
                    }
                    AppEvent::TrayCapture => {
                        if let Some(cap_h) = capture_window {
                            let _ = cx.update(|cx| {
                                let _ = cap_h.update(cx, |root, window, cx| {
                                    if let Ok(cap_ent) =
                                        root.view().clone().downcast::<CaptureWindow>()
                                    {
                                        cap_ent.update(cx, |c, cx| {
                                            c.show_capture(CaptureStart::default(), window, cx);
                                        });
                                    }
                                });
                            });
                        }
                    }
                    AppEvent::TrayOpen => {
                        let _ = cx.update(|cx| {
                            if let Some(hwnd) = main_hwnd_slot.get() {
                                platform::show_and_focus_window(hwnd);
                            }
                            let _ = main_window.update(cx, |_, window, _| {
                                window.activate_window();
                            });
                        });
                    }
                    AppEvent::TraySettings => {
                        let _ = cx.update(|cx| {
                            if let Some(hwnd) = main_hwnd_slot.get() {
                                platform::show_and_focus_window(hwnd);
                            }
                            let _ = main_window.update(cx, |root, window, cx| {
                                window.activate_window();
                                if let Ok(main_ent) = root.view().clone().downcast::<MainWindow>() {
                                    main_ent.update(cx, |m, cx| m.open_settings(cx));
                                }
                            });
                        });
                    }
                    AppEvent::VaultChanged => {
                        let _ = cx.update(|cx| {
                            let _ = main_window.update(cx, |root, _window, cx| {
                                if let Ok(main_ent) = root.view().clone().downcast::<MainWindow>() {
                                    main_ent.update(cx, |m, cx| m.reload_from_vault(cx));
                                }
                            });
                        });
                    }
                    AppEvent::ActivityChanged => {
                        let _ = cx.update(|cx| {
                            let _ = main_window.update(cx, |root, _window, cx| {
                                if let Ok(main_ent) = root.view().clone().downcast::<MainWindow>() {
                                    main_ent.update(cx, |m, cx| m.activity_changed(cx));
                                }
                            });
                        });
                    }
                    AppEvent::TrayQuit => {
                        clipboard_for_shutdown.shutdown();
                        if !cli.offscreen {
                            let _ = clipboard::cleanup_legacy_temp_previews(&std::env::temp_dir());
                        }
                        if let Some(ref hk) = hk_for_shutdown {
                            hk.shutdown();
                        }
                        let _ = cx.update(|cx| cx.quit());
                        break;
                    }
                }
            }
        })
        .detach();

        if !cli.minimized && !cli.offscreen {
            cx.activate(true);
        }
    });
}

/// Runs `f` on the Quick capture view inside its window.
fn with_capture(
    cap_h: gpui::WindowHandle<Root>,
    cx: &mut App,
    f: impl FnOnce(&mut CaptureWindow, &mut gpui::Window, &mut gpui::Context<CaptureWindow>),
) {
    let _ = cap_h.update(cx, |root, window, cx| {
        if let Ok(cap_ent) = root.view().clone().downcast::<CaptureWindow>() {
            cap_ent.update(cx, |c, cx| f(c, window, cx));
        }
    });
}

/// `--offscreen`: shows a window that was created hidden, cloaked off-screen so it never
/// appears on the user's screen. Runs on the executor, outside GPUI's message handling, so
/// GPUI sees the resize (as its own `Window::resize` does), and keeps asking for paints
/// because Windows sends none to a window with no part on a monitor.
fn show_window_offscreen(window: &gpui::Window, size: gpui::Size<gpui::Pixels>, cx: &mut App) {
    let Some(hwnd) = platform::hwnd_of(window) else {
        return;
    };
    let scale = window.scale_factor();
    let w = (f32::from(size.width) * scale).round() as i32;
    let h = (f32::from(size.height) * scale).round() as i32;
    cx.spawn(async move |cx| {
        platform::show_cloaked(hwnd, w, h);
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(16))
                .await;
            platform::force_paint(hwnd);
        }
    })
    .detach();
}
