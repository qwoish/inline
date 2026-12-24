// A window app: no console opens with it. Output still reaches a pipe (the test kit).
#![cfg_attr(not(test), windows_subsystem = "windows")]
//! Inline's desktop app (editing, Review, Remove, Search, Capture, Tray, Settings,
//! live vault watching, single instance, start at login).

mod app_icon;
mod clip_view;
mod clipboard;
mod components;
mod design_rules;
mod drag_out;
mod first_party;
mod hotkey_tray;
mod keys;
mod markdown;
mod marks;
mod model;
mod needs;
mod note_editor;
mod notes_model;
mod notices;
mod pictures;
mod platform;
mod player;
mod plugin_faces;
mod plugin_ui;
mod settings;
mod side;
mod snip;
mod start;
mod tabs;
mod thumbs;
mod tier2;
mod views;
mod watcher;
mod whats_new;
mod window_keys;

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
use crate::views::main_window::{Closing, LaunchOptions, MainWindow, MainWindowInit};
use crate::views::quick_note::{KeepCallback, QuickSlot};
use crate::watcher::VaultWatcher;

struct CliArgs {
    vault: Option<PathBuf>,
    settings: Option<PathBuf>,
    hotkey_override: Option<String>,
    launch: LaunchOptions,
    window_size: Option<(f32, f32)>,
    allow_multiple: bool,
    no_tray: bool,
    test_events: Option<PathBuf>,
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
    let mut test_events = None;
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
            "--test-events" => test_events = args.next().map(PathBuf::from),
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
        test_events,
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
            "{info}\nThread: {}\nPlaces: {}\n\n{}",
            thread.name().unwrap_or("unnamed"),
            platform::places_in_code(),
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
    if start::in_a_zip() {
        platform::say_problem(
            "Inline is still inside its zip. Unpack the zip first (right-click it, then Extract All), then start Inline from the folder that makes.",
            cli.offscreen,
        );
        return;
    }

    // Held until Inline ends: a second start that finds it hands over to this one.
    // Single-instance check. Bypassable with `--allow-multiple` for isolated tests.
    let _instance_guard = if cli.allow_multiple {
        None
    } else {
        match SingleInstanceGuard::acquire() {
            Some(g) => Some(g),
            None => return,
        }
    };

    inline_core::set_share_patience(std::time::Duration::from_millis(400));
    // Test runs (`--allow-multiple`) aren't marked: a second start must not find them.
    let marked = _instance_guard.is_some();

    if !cli.offscreen {
        let _ = clipboard::cleanup_legacy_temp_previews(&std::env::temp_dir());
        cli.launch.crash_log = inline_core::crash::take_unseen(&inline_core::cache_dir());
    }

    let settings_path = cli.settings.unwrap_or_else(AppSettings::default_path);
    settings::use_file(&settings_path);
    let (mut settings, settings_problem) = AppSettings::load_reporting(&settings_path);
    cli.launch.settings_problem = settings_problem;
    settings::apply_themes(&settings, &settings::themes_dir(&settings_path));
    if let Some(hk) = cli.hotkey_override {
        settings.hotkey = hk;
    }
    let named = cli.vault.is_some();
    let root = cli
        .vault
        .or_else(|| settings.vault.as_ref().map(PathBuf::from))
        .unwrap_or_else(Vault::default_root);

    let Some(vault) = start::open_vault(&root, &settings_path, named, cli.offscreen) else {
        std::process::exit(1);
    };
    let root = vault.root().to_path_buf();
    let vault = vault.with_agent("app");

    app_icon::choose(settings.dark_icon);
    let (event_tx, event_rx) = async_channel::unbounded::<AppEvent>();
    // The thread always runs, because the snip listens on it. Test runs (`--no-tray`) get no
    // tray icon and never register global hotkeys.
    let hotkey_handle = Some(Rc::new(HotkeyTrayHandle::spawn(
        HotkeySlot::ALL.map(|s| settings.hotkey_for(s)),
        ThreadOptions {
            tray: !cli.no_tray,
            hotkeys: !cli.no_tray,
        },
        event_tx.clone(),
    )));
    if let Some(ref path) = cli.test_events {
        follow_test_events(path.clone(), event_tx.clone());
    }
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
                // Its small copy is made now, so the page never waits for it.
                if let Ok(c) = keep.keep_clip(&img.to_vec()) {
                    thumbs::ThumbCache::default().tiles().ensure_all(&[c.path]);
                }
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
                        if let AppEvent::SnipReady { start } = ev {
                            let _ = cx.update(|cx| {
                                with_capture(cap_h, cx, |c, window, cx| {
                                    c.finish_snip(start, window, cx)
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
            focus: false,
            window_min_size: Some(theme::min_window_size()),
            // Shown further down, once its place is known.
            show: false,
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
        let open_tx = event_tx.clone();
        let event_tx_quick = event_tx.clone();

        let hk_for_capture = hotkey_handle.clone();
        let launch_screenclip = cli.capture_init.launch_screenclip;
        let no_clipboard = cli.no_clipboard;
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
                                clipboard_allowed: !no_clipboard,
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

        // The Quick note takes a snip while it's up, and is made the first time it's opened.
        let quick = QuickSlot::default();
        let quick_for_snip = quick.clone();
        if let Some(cap_h) = capture_window {
            with_capture(cap_h, cx, |c, _, _| {
                c.set_on_snip(Rc::new(move |image, cx| {
                    quick_for_snip.take_snip(image, cx)
                }));
            });
        }
        let keep_quick: KeepCallback = {
            let main = Rc::clone(&main_entity_slot);
            Rc::new(move |keep, cx| {
                let slot = main.borrow().clone();
                if let Some((main, _)) = slot {
                    main.update(cx, |m, _| m.keep_quick(keep));
                }
            })
        };

        let quick_for_theme = quick.clone();
        let cap_for_theme = capture_window;
        let on_appearance_changed = Rc::new(move |mode, scale, cx: &mut App| {
            quick_for_theme.set_look(mode, scale, cx);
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

        // Only a run with its icon in the tray may put something on your screen by itself.
        if let Some(events) = &cli.test_events {
            cx.set_global(notices::Teller::File(events.with_extension("notices")));
        } else if hotkey_handle.as_ref().is_some_and(|h| h.in_tray) && !cli.offscreen {
            cx.set_global(notices::Teller::Windows(notices::Windows::start(
                event_tx.clone(),
            )));
        }

        let main_hwnd_slot: Rc<std::cell::Cell<Option<isize>>> =
            Rc::new(std::cell::Cell::new(None));
        let main_hwnd_writer = Rc::clone(&main_hwnd_slot);
        let main_slot_writer = Rc::clone(&main_entity_slot);
        let hk_for_main = hotkey_handle.clone();

        let offscreen = cli.offscreen;
        let closing = Closing {
            to_tray: hotkey_handle.as_ref().is_some_and(|h| h.in_tray) || cli.test_events.is_some(),
            keep_place: !offscreen,
        };
        let kept_place = settings.place;
        let main_window = match cx.open_window(main_opts, move |window, cx| {
            let hwnd = platform::hwnd_of(window);
            main_hwnd_writer.set(hwnd);
            if let Some(hwnd) = hwnd {
                app_icon::start(hwnd);
                platform::watch_window(hwnd, marked.then(|| event_tx.clone()));
            }
            if offscreen {
                show_window_offscreen(window, initial_size, cx);
            }
            let view = cx.new(|cx| {
                MainWindow::new(
                    vault,
                    MainWindowInit {
                        closing,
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
        let place = MainPlace {
            hwnd: main_hwnd_slot.get(),
            kept: kept_place.filter(|_| cli.window_size.is_none()),
            size: (
                f32::from(initial_size.width),
                f32::from(initial_size.height),
            ),
            shown: std::cell::Cell::new(offscreen),
        };
        let (ending, quick_ending) = (cx.to_async(), quick.clone());
        if let Some(hwnd) = place.hwnd {
            platform::on_session_end(hwnd, move |now| {
                let mut cx = ending.clone();
                let _ = cx.update(|cx| quick_ending.ready_to_quit(cx));
                on_main(main_window, &mut cx, |m, window, cx| {
                    m.session_ends(now, window, cx)
                });
            });
        }
        let show_now = !cli.minimized && !cli.offscreen;
        cx.spawn(async move |cx| {
            if show_now {
                place.show();
            }
            while let Ok(ev) = event_rx.recv().await {
                match ev {
                    // The window is shown, hidden and moved outside GPUI's updates, so GPUI
                    // hears what Windows says about it.
                    AppEvent::HotkeyPressed(HotkeySlot::Show) => {
                        if place.in_front() {
                            on_main(main_window, cx, |m, _, cx| m.keep_for_next_time(cx));
                            place.hide();
                        } else {
                            place.show();
                        }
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
                    AppEvent::HotkeyPressed(HotkeySlot::Record) => {
                        let _ = cx.update(first_party::recorder::hotkey);
                    }
                    AppEvent::HotkeyPressed(HotkeySlot::Note) => {
                        let init = |cx: &mut gpui::AsyncApp| {
                            on_main(main_window, cx, |m, _, _| m.quick_init())
                        };
                        quick.toggle(init, keep_quick.clone(), cx);
                    }
                    AppEvent::HotkeyPressed(HotkeySlot::Pause) => {
                        let _ = cx.update(first_party::recorder::pause_hotkey);
                    }
                    AppEvent::HotkeyPressed(HotkeySlot::Colour) => {
                        let _ = cx.update(first_party::colours::hotkey);
                    }
                    AppEvent::HotkeyPressed(HotkeySlot::Ghost) => {
                        // With nothing to show yet, its page is where that starts.
                        if cx.update(first_party::ghost::hotkey).is_ok_and(|has| !has) {
                            place.show();
                            on_main(main_window, cx, |m, window, cx| {
                                m.hotkey_page(HotkeySlot::Ghost, window, cx)
                            });
                        }
                    }
                    AppEvent::SnipReady { start } => {
                        if let Some(cap_h) = capture_window {
                            let _ = cx.update(|cx| {
                                with_capture(cap_h, cx, |c, window, cx| {
                                    c.finish_snip(start, window, cx)
                                })
                            });
                        }
                    }
                    AppEvent::KeyRecorded { vk, mods } => {
                        on_main(main_window, cx, |m, _, cx| m.on_key_recorded(vk, mods, cx));
                    }
                    AppEvent::TrayCapture | AppEvent::HotkeyPressed(HotkeySlot::Capture) => {
                        if let Some(cap_h) = capture_window {
                            let _ = cx.update(|cx| {
                                with_capture(cap_h, cx, |c, window, cx| {
                                    c.show_capture(CaptureStart::default(), window, cx)
                                })
                            });
                        }
                    }
                    AppEvent::HotkeyPressed(slot) => {
                        place.show();
                        on_main(main_window, cx, |m, window, cx| {
                            m.hotkey_page(slot, window, cx)
                        });
                    }
                    AppEvent::TrayOpen => place.show(),
                    AppEvent::TraySettings => {
                        place.show();
                        on_main(main_window, cx, |m, _, cx| m.open_settings(cx));
                    }
                    AppEvent::VaultChanged => {
                        on_main(main_window, cx, |m, _, cx| m.reload_from_vault(cx));
                    }
                    AppEvent::NoticeAnswered(said) => {
                        let answer = notices::Answer::read(&said);
                        if matches!(
                            answer,
                            notices::Answer::Look
                                | notices::Answer::Open(_)
                                | notices::Answer::Go(_)
                        ) {
                            place.show();
                        }
                        on_main(main_window, cx, |m, window, cx| {
                            m.notice_answered(answer, window, cx)
                        });
                    }
                    AppEvent::ActivityChanged => {
                        on_main(main_window, cx, |m, _, cx| m.activity_changed(cx));
                    }
                    AppEvent::TrayQuit | AppEvent::QuitAnyway => {
                        // Writing that can't be kept is shown with its reason first.
                        if cx
                            .update(|cx| quick.ready_to_quit(cx))
                            .is_ok_and(|ready| !ready)
                            && matches!(ev, AppEvent::TrayQuit)
                        {
                            let _ =
                                event_tx_quick.try_send(AppEvent::HotkeyPressed(HotkeySlot::Note));
                            continue;
                        }
                        if matches!(ev, AppEvent::TrayQuit)
                            && on_main(main_window, cx, |m, window, cx| m.ready_to_quit(window, cx))
                                == Some(false)
                        {
                            place.show();
                            continue;
                        }
                        let _ = cx.update(|cx| {
                            if let Some(t) = cx.try_global::<notices::Teller>() {
                                t.close();
                            }
                        });
                        // Half a video is no use.
                        let _ = cx.update(player::stop_saving);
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
    });
}

/// Runs `f` on the main view inside its window. None if the window is gone.
fn on_main<T>(
    main: gpui::WindowHandle<Root>,
    cx: &mut gpui::AsyncApp,
    f: impl FnOnce(&mut MainWindow, &mut gpui::Window, &mut gpui::Context<MainWindow>) -> T,
) -> Option<T> {
    main.update(cx, |root, window, cx| {
        let view = root.view().clone().downcast::<MainWindow>().ok()?;
        Some(view.update(cx, |m, cx| f(m, window, cx)))
    })
    .ok()
    .flatten()
}

/// The main window's place on the screen: it's made hidden, and first shown where it was
/// last time.
struct MainPlace {
    hwnd: Option<isize>,
    kept: Option<settings::KeptPlace>,
    size: (f32, f32),
    shown: std::cell::Cell<bool>,
}

impl MainPlace {
    fn show(&self) {
        let Some(hwnd) = self.hwnd else { return };
        if self.shown.replace(true) {
            platform::show_and_focus_window(hwnd);
        } else {
            platform::open_window_at(hwnd, self.kept, self.size);
        }
    }

    fn in_front(&self) -> bool {
        self.hwnd.is_some_and(platform::in_front)
    }

    fn hide(&self) {
        if let Some(hwnd) = self.hwnd {
            platform::hide_window(hwnd);
        }
    }
}

/// `--test-events <file>`: a test run's stand-in for the tray and the hotkeys. Every word
/// added to the file is done once: show, open, capture, snip, record, note, settings, quit, crash.
fn follow_test_events(path: PathBuf, tx: async_channel::Sender<AppEvent>) {
    std::thread::spawn(move || {
        let mut done = 0;
        while !tx.is_closed() {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            for word in text.split_whitespace().skip(done) {
                done += 1;
                let ev = match word {
                    "show" => AppEvent::HotkeyPressed(HotkeySlot::Show),
                    "snip" => AppEvent::HotkeyPressed(HotkeySlot::Snip),
                    "record" => AppEvent::HotkeyPressed(HotkeySlot::Record),
                    "note" => AppEvent::HotkeyPressed(HotkeySlot::Note),
                    "pause" => AppEvent::HotkeyPressed(HotkeySlot::Pause),
                    "find" => AppEvent::HotkeyPressed(HotkeySlot::Find),
                    "knock" => AppEvent::HotkeyPressed(HotkeySlot::Knock),
                    "inbox" => AppEvent::HotkeyPressed(HotkeySlot::Inbox),
                    "clipboard" => AppEvent::HotkeyPressed(HotkeySlot::Clipboard),
                    "colour" => AppEvent::HotkeyPressed(HotkeySlot::Colour),
                    "ghost" => AppEvent::HotkeyPressed(HotkeySlot::Ghost),
                    "open" => AppEvent::TrayOpen,
                    "capture" => AppEvent::TrayCapture,
                    "settings" => AppEvent::TraySettings,
                    "quit" => AppEvent::TrayQuit,
                    said if said.starts_with("notice:") => {
                        AppEvent::NoticeAnswered(said["notice:".len()..].replace('+', " "))
                    }
                    "crash" => panic!("a test run asked for this"),
                    _ => continue,
                };
                let _ = tx.try_send(ev);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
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
