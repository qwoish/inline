//! Setup's window, drawn with Inline's own parts so it looks like the app it installs:
//! a picture of Inline beside the words, and Inline opening by itself once it's installed. Light or dark follows Windows.

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, App, AppContext, Application, Bounds, Context, FocusHandle, Focusable,
    Image, ImageFormat, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, TitlebarOptions, Window, WindowAppearance,
    WindowBounds, WindowControlArea, WindowOptions, div, img, prelude::FluentBuilder, relative,
    svg,
};
use inline_core::install::{Payload, Target};
use inline_ui::assets::{self, InlineAssets};
use inline_ui::components::{Button, ButtonKind, motion};
use inline_ui::theme::{self, Palette, TextStyled};

use crate::Args;

const HOME_DAY: &[u8] = include_bytes!("../assets/home-day.jpg");
const HOME_NIGHT: &[u8] = include_bytes!("../assets/home-night.jpg");

/// What the window does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    Install,
    /// Inline asked for it (`--update`): a small window with no questions.
    Update,
    Uninstall,
}

enum Screen {
    Ask,
    Working,
    Failed(String),
    /// Uninstalled; true while something still running keeps its last files.
    Gone(bool),
}

struct Setup {
    job: Job,
    args: Args,
    target: Option<Target>,
    /// Setup's own program and the Inline it carries, for installing.
    carried: Option<Arc<(Vec<u8>, Payload)>>,
    before: Option<String>,
    /// For uninstalling: which AI tools it's taken out of.
    tools: Option<String>,
    screen: Screen,
    focus: FocusHandle,
    day: Arc<Image>,
    night: Arc<Image>,
}

pub fn run(args: Args) {
    Application::new()
        .with_assets(InlineAssets)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            let _ = assets::register_fonts(cx);
            let job = if args.uninstall {
                Job::Uninstall
            } else if args.update {
                Job::Update
            } else {
                Job::Install
            };
            let small = job == Job::Update;
            let wide = theme::setup_window_size(small);
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, wide, cx))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Inline Setup".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                is_resizable: false,
                focus: !args.offscreen,
                show: !args.offscreen,
                ..Default::default()
            };
            let opened = cx.open_window(opts, |window, cx| {
                if args.offscreen {
                    crate::system::show_offscreen(window, wide, cx);
                }
                theme::apply_ui_scale(window, 1.0);
                let setup = cx.new(|cx| {
                    let mut s = Setup::new(job, args.clone(), cx);
                    // Test runs, off-screen: `--screen` draws a screen as it would look and
                    // does nothing; without it, the job starts as if its button were pressed.
                    if args.offscreen {
                        s.screen = match args.screen.as_deref() {
                            Some("working") => Screen::Working,
                            Some("failed") => Screen::Failed(
                                "C:\\Users\\you\\AppData\\Local\\Programs\\Inline\\Inline.exe is in use. Quit Inline from the tray, then try again.".into(),
                            ),
                            Some("gone") => Screen::Gone(false),
                            Some(_) => Screen::Ask,
                            None => {
                                if matches!(s.screen, Screen::Ask) {
                                    s.start(window, cx);
                                }
                                return s;
                            }
                        };
                        return s;
                    }
                    window.focus(&s.focus);
                    window
                        .observe_window_appearance(|_, cx| cx.refresh_windows())
                        .detach();
                    // An update needs no answer: it starts straight away.
                    if job == Job::Update && matches!(s.screen, Screen::Ask) {
                        s.start(window, cx);
                    }
                    s
                });
                // Closed half way, some of Inline's files would be the old ones and some
                // not there at all, so it finishes first.
                let me = setup.downgrade();
                window.on_window_should_close(cx, move |_, cx| {
                    me.read_with(cx, |s, _| !matches!(s.screen, Screen::Working))
                        .unwrap_or(true)
                });
                setup
            });
            if opened.is_err() {
                // No window: do it quietly rather than not at all.
                cx.quit();
            }
            cx.on_window_closed(|cx| cx.quit()).detach();
        });
}

impl Setup {
    fn new(job: Job, args: Args, cx: &mut Context<Self>) -> Self {
        let mut screen = Screen::Ask;
        let target = match Target::for_this_user() {
            Ok(t) => Some(t),
            Err(e) => {
                screen = Screen::Failed(e.to_string());
                None
            }
        };
        let mut carried = None;
        if job != Job::Uninstall && target.is_some() {
            match crate::read_payload() {
                Ok(c) => carried = Some(Arc::new(c)),
                Err(e) => screen = Screen::Failed(e),
            }
        }
        let tools = target
            .as_ref()
            .filter(|_| job == Job::Uninstall)
            .map(crate::connected)
            .filter(|t| !t.is_empty())
            .map(|t| {
                let names: Vec<&str> = t.iter().map(|t| t.name()).collect();
                let names = match names.split_last() {
                    Some((last, rest)) if !rest.is_empty() => {
                        format!("{} and {last}", rest.join(", "))
                    }
                    _ => names.concat(),
                };
                let are = if t.len() == 1 { "is" } else { "are" };
                format!("{names} {are} disconnected too.")
            });
        let before = target.as_ref().and_then(|t| t.installed_version());
        Setup {
            job,
            args,
            target,
            carried,
            before,
            tools,
            screen,
            focus: cx.focus_handle(),
            day: Arc::new(Image::from_bytes(ImageFormat::Jpeg, HOME_DAY.to_vec())),
            night: Arc::new(Image::from_bytes(ImageFormat::Jpeg, HOME_NIGHT.to_vec())),
        }
    }

    fn version(&self) -> Option<&str> {
        self.carried.as_ref().map(|c| c.1.version.as_str())
    }

    /// Installs, updates or uninstalls off the window's thread.
    fn start(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.target.clone() else {
            return;
        };
        self.screen = Screen::Working;
        cx.notify();
        let job = self.job;
        let args = self.args.clone();
        let carried = self.carried.clone();
        cx.spawn(async move |this, cx| {
            // Its own thread: making the Start menu shortcut wants a COM apartment of its own.
            let worker = std::thread::spawn(move || -> Result<Option<bool>, String> {
                if job == Job::Uninstall {
                    return crate::uninstall_now(&target).map(Some);
                }
                let Some(c) = carried else {
                    return Err("Setup has nothing to install.".into());
                };
                if let Some(pid) = args.wait {
                    crate::system::wait_for(pid, Duration::from_secs(60));
                }
                crate::install_now(&target, &c.0, &c.1, args.allow_older, job == Job::Update)?;
                if !args.no_launch {
                    crate::launch(&target);
                }
                Ok(None)
            });
            let done = cx
                .background_executor()
                .spawn(async move {
                    worker
                        .join()
                        .unwrap_or_else(|_| Err("Setup stopped unexpectedly.".into()))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match done {
                    Ok(Some(running)) => this.screen = Screen::Gone(running),
                    // Installed: Inline opens itself, so Setup has nothing more to say.
                    Ok(None) => cx.quit(),
                    Err(e) => this.screen = Screen::Failed(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        cx.quit();
    }

    fn words(&self) -> (Option<String>, String, Vec<String>) {
        let v = self.version().unwrap_or_default().to_string();
        let vault = inline_core::default_vault().display().to_string();
        let failed_title = match self.job {
            Job::Install => "Inline didn't install",
            Job::Update => "Inline didn't update",
            Job::Uninstall => "Inline wasn't uninstalled",
        };
        match (&self.screen, self.job) {
            (Screen::Failed(e), _) => (self.line_above(), failed_title.into(), vec![e.clone()]),
            (Screen::Gone(running), _) => {
                let mut l = vec![format!("Your vault is still in {vault}.")];
                if *running {
                    l.push("Its last files go once Inline or an AI tool using it closes.".into());
                }
                (None, "Inline is gone".into(), l)
            }
            (Screen::Working, Job::Uninstall) => {
                (self.line_above(), "Uninstalling Inline".into(), vec![])
            }
            (Screen::Working, Job::Update) => (
                None,
                format!("Updating Inline to {v}"),
                vec!["Inline opens again when it's done.".into()],
            ),
            (Screen::Working, Job::Install) => {
                let title = match self.before.as_deref() {
                    Some(b) if b != v => "Updating Inline",
                    _ => "Installing Inline",
                };
                let l = if self.args.no_launch {
                    vec![]
                } else {
                    vec!["Inline opens when it's done.".into()]
                };
                (Some(format!("Version {v}")), title.into(), l)
            }
            (Screen::Ask, Job::Uninstall) => (
                self.line_above(),
                "Uninstall Inline".into(),
                std::iter::once(format!(
                    "Your vault stays in {vault}, with its copies and your settings."
                ))
                .chain(self.tools.clone())
                .collect(),
            ),
            (Screen::Ask, _) => match self.before.as_deref() {
                None => (
                    Some(format!("Version {v}")),
                    "Install Inline".into(),
                    vec!["For you only, so no admin rights are needed.".into()],
                ),
                Some(b) if b == v => (
                    Some(format!("Version {v} is installed")),
                    "Install Inline again".into(),
                    vec!["Your vault and settings stay as they are.".into()],
                ),
                Some(b) => (
                    Some(format!("{b} is installed")),
                    format!("Update to {v}"),
                    vec!["Your vault and settings stay as they are.".into()],
                ),
            },
        }
    }

    fn line_above(&self) -> Option<String> {
        match self.job {
            Job::Uninstall => self.before.as_ref().map(|b| format!("Version {b}")),
            _ => self.version().map(|v| format!("Version {v}")),
        }
    }

    fn buttons(&self, pal: Palette, cx: &mut Context<Self>) -> Vec<Button> {
        let quiet = |id: &'static str, label: &'static str, cx: &mut Context<Self>| {
            Button::new(id, label, pal)
                .kind(ButtonKind::Quiet)
                .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
        };
        let go = |id: &'static str, label: String, kind: ButtonKind, cx: &mut Context<Self>| {
            Button::new(id, label, pal)
                .kind(kind)
                .on_click(cx.listener(|this, _, window, cx| this.start(window, cx)))
        };
        match (&self.screen, self.job) {
            (Screen::Working, _) => vec![],
            (Screen::Gone(_), _) => vec![
                Button::new("close", "Close", pal)
                    .kind(ButtonKind::Main)
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            ],
            (Screen::Failed(_), _)
                if self.target.is_none()
                    || self.carried.is_none() && self.job != Job::Uninstall =>
            {
                vec![quiet("close", "Close", cx)]
            }
            (Screen::Failed(_), _) => vec![
                quiet("close", "Close", cx),
                go("again", "Try again".into(), ButtonKind::Main, cx),
            ],
            (Screen::Ask, Job::Uninstall) => vec![
                quiet("keep", "Keep it", cx),
                go("go", "Uninstall".into(), ButtonKind::Destructive, cx),
            ],
            (Screen::Ask, _) => {
                let v = self.version().unwrap_or_default();
                let label = match self.before.as_deref() {
                    None => "Install",
                    Some(b) if b == v => "Install again",
                    Some(_) => "Update",
                };
                vec![
                    quiet("cancel", "Cancel", cx),
                    go("go", label.into(), ButtonKind::Main, cx),
                ]
            }
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "escape" if !matches!(self.screen, Screen::Working) => self.close(window, cx),
            "enter" => match self.screen {
                Screen::Ask => self.start(window, cx),
                Screen::Gone(_) => self.close(window, cx),
                _ => {}
            },
            _ => {}
        }
    }
}

impl Focusable for Setup {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Setup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = self.args.night.unwrap_or_else(|| {
            matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            )
        });
        let pal = if dark {
            Palette::night()
        } else {
            Palette::day()
        };
        let small = self.job == Job::Update;
        let (above, title, lines) = self.words();
        let path = (matches!(self.screen, Screen::Ask)
            && self.job == Job::Install
            && self.before.is_none())
        .then(|| self.target.as_ref().map(|t| t.dir.display().to_string()))
        .flatten();
        let working = matches!(self.screen, Screen::Working);
        let buttons = self.buttons(pal, cx);
        let picture = if dark {
            self.night.clone()
        } else {
            self.day.clone()
        };
        let (h, on_hover) = motion::hover("setup-close", window, cx);

        let bar = div()
            .relative()
            .h(theme::title_bar_height())
            .flex_shrink_0()
            .bg(pal.bar)
            .flex()
            .items_center()
            .pl(theme::s16())
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .top(theme::s4())
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(div().text_token(theme::SMALL_STRONG).child("Inline"))
            .child(div().flex_1())
            .when(!small || !working, |el| {
                el.child(
                    div()
                        .id("setup-close")
                        .occlude()
                        .w(theme::caption_btn_width())
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .window_control_area(WindowControlArea::Close)
                        .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
                        .on_hover(on_hover)
                        .child(
                            svg()
                                .path(assets::CAPTION_CLOSE)
                                .size(theme::caption_icon_size())
                                .text_color(theme::mix(pal.muted, pal.text, h)),
                        ),
                )
            });

        let content = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .pt(theme::r(28.0))
            .pl(theme::s32())
            .pr(theme::s32())
            .pb(theme::s24())
            .when_some(above, |el, a| {
                el.child(
                    div()
                        .text_token(theme::SMALL_MEDIUM)
                        .text_color(pal.muted)
                        .child(a),
                )
            })
            .child(
                div()
                    .mt(theme::r(2.0))
                    .text_token(theme::TITLE)
                    .child(SharedString::from(title)),
            )
            .when(working, |el| {
                el.child(
                    div()
                        .mt(theme::s20())
                        .flex_shrink_0()
                        .h(theme::r(4.0))
                        .w_full()
                        .rounded(theme::r(2.0))
                        .bg(pal.well)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .rounded(theme::r(2.0))
                                .bg(pal.accent)
                                .with_animation(
                                    "setup-progress",
                                    Animation::new(motion::duration(4000, cx))
                                        .with_easing(gpui::ease_out_quint()),
                                    |el, t| el.w(relative(0.04 + 0.86 * t)),
                                ),
                        ),
                )
            })
            .children(lines.into_iter().map(|l| {
                div()
                    .mt(if working { theme::s12() } else { theme::r(6.0) })
                    .text_token(theme::SMALL)
                    .text_color(if working { pal.muted } else { pal.ink })
                    .child(l)
            }))
            .when_some(path, |el, p| {
                el.child(
                    div()
                        .mt(theme::s16())
                        .rounded(theme::r_ctl())
                        .bg(pal.well)
                        .pl(theme::s12())
                        .pr(theme::s12())
                        .py(theme::r(9.0))
                        .text_token(theme::CODE)
                        .text_color(pal.ink)
                        .child(p),
                )
            })
            .child(
                div()
                    .mt_auto()
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap(theme::s8())
                    .children(buttons),
            );

        div()
            .id("setup")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev, window, cx| this.on_key(ev, window, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(pal.shell)
            .text_color(pal.text)
            .font_family(theme::SMALL.font)
            .child(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .when(!small, |el| {
                        el.child(
                            div()
                                .w(theme::r(200.0))
                                .flex_shrink_0()
                                .h_full()
                                .relative()
                                .overflow_hidden()
                                .bg(pal.bar)
                                .child(
                                    img(picture)
                                        .absolute()
                                        .left(theme::s20())
                                        .top(theme::r(22.0))
                                        .w(theme::r(620.0))
                                        .h(theme::r(388.0))
                                        .rounded(theme::r(8.0))
                                        .border(theme::hairline(window))
                                        .border_color(pal.line),
                                ),
                        )
                    })
                    .child(content),
            )
    }
}
