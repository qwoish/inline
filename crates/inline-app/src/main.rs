//! Inline desktop app (Stage 2A: read-only screens).

mod assets;
mod components;
mod model;
mod theme;
mod views;

use std::path::PathBuf;

use gpui::{App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use gpui_component::Root;
use inline_core::Vault;

use crate::theme::ThemeMode;
use crate::views::main_window::{LaunchOptions, MainWindow};

struct CliArgs {
    vault: Option<PathBuf>,
    launch: LaunchOptions,
    window_size: Option<(f32, f32)>,
}

fn parse_args() -> CliArgs {
    let mut args = std::env::args().skip(1);
    let mut vault = None;
    let mut launch = LaunchOptions::default();
    let mut window_size = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--vault" => {
                if let Some(v) = args.next() {
                    vault = Some(PathBuf::from(v));
                }
            }
            "--profile" => {
                if let Some(p) = args.next() {
                    launch.profile = p;
                }
            }
            "--theme" => {
                if let Some(t) = args.next() {
                    launch.theme_mode =
                        if t.eq_ignore_ascii_case("night") || t.eq_ignore_ascii_case("dark") {
                            ThemeMode::Night
                        } else {
                            ThemeMode::Day
                        };
                }
            }
            "--scale" => {
                if let Some(s) = args.next()
                    && let Ok(val) = s.trim_end_matches('%').parse::<f32>()
                {
                    launch.ui_scale = if val > 10.0 { val / 100.0 } else { val };
                }
            }
            "--open" => {
                if let Some(i) = args.next()
                    && let Ok(idx) = i.parse::<usize>()
                {
                    launch.open_index = Some(idx);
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
            "--menu" => {
                launch.start_menu_open = true;
            }
            "--agent-view" => {
                launch.start_agent_view = true;
            }
            _ => {}
        }
    }

    CliArgs {
        vault,
        launch,
        window_size,
    }
}

fn main() {
    let cli = parse_args();
    let root = cli.vault.unwrap_or_else(Vault::default_root);
    let vault = match Vault::open(root) {
        Ok(v) => v.with_agent("app"),
        Err(e) => {
            eprintln!("Inline couldn't open the vault: {e}");
            std::process::exit(1);
        }
    };

    let app = Application::new().with_assets(assets::InlineAssets);
    app.run(move |cx: &mut App| {
        gpui_component::init(cx);
        if let Err(e) = assets::register_fonts(cx) {
            eprintln!("Warning: failed to register embedded IBM Plex fonts: {e}");
        }

        let initial_size = match cli.window_size {
            Some((w, h)) => theme::window_size(w, h),
            None => theme::default_window_size(),
        };
        let bounds = Bounds::centered(None, initial_size, cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(theme::min_window_size()),
            titlebar: Some(TitlebarOptions {
                title: Some("Inline".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            ..Default::default()
        };

        let launch = cli.launch;
        if let Err(e) = cx.open_window(opts, move |window, cx| {
            let view = cx.new(|cx| MainWindow::new(vault, launch, window, cx));
            cx.new(|cx| Root::new(view, window, cx))
        }) {
            eprintln!("Inline couldn't open the window: {e}");
            cx.quit();
        }
        cx.activate(true);
    });
}
