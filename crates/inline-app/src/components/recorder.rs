//! The Recorder: the screen it records, live and first; under it five keys
//! that say what they're set to and open their choices in place. And the small timer that
//! stands in the screen's corner while it records, which opens into a bar.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, Hsla, ImageSource, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, RenderImage, RenderOnce, SharedString, StatefulInteractiveElement,
    Styled, StyledImage, Window, div, img, prelude::FluentBuilder, svg,
};
use inline_core::{COUNTDOWNS, FRAME_RATES, PickedApp, RecordingChoices};
use inline_ui::{assets, brands};

use crate::components::{Button, ButtonKind, Segmented, keyboard_target, motion, raised};
use crate::theme::{self, Palette, TextStyled};

/// One of the five keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecorderPart {
    Screen,
    Rate,
    Countdown,
    Sound,
    Hidden,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecorderEvent {
    /// Opens a key's choices, or puts them away.
    Open(RecorderPart),
    Display(String),
    Rate(u32),
    Countdown(u32),
    Everything,
    SoundFrom(PickedApp),
    Microphone,
    Hide(PickedApp),
    /// Every program with a window, to pick from.
    MoreApps,
    /// Starts it, or calls off the countdown.
    Start,
    Stop,
    Pause,
    /// The bar's choices.
    Choices,
    PlayLast,
    CopyLast,
    ShowLast,
}

pub type RecorderHandler = Rc<dyn Fn(&RecorderEvent, &mut Window, &mut App)>;

/// What it's doing now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum RecorderNow {
    #[default]
    Ready,
    /// Seconds until it starts.
    Counting(u64),
    Starting,
    Recording {
        time: String,
        paused: bool,
    },
    Stopping,
    Saved,
}

impl RecorderNow {
    /// The timer's words.
    pub fn words(&self) -> String {
        match self {
            RecorderNow::Ready => String::new(),
            RecorderNow::Counting(n) => format!("Starts in {n}"),
            RecorderNow::Starting => "Starting".into(),
            RecorderNow::Recording { time, paused: true } => format!("{time} paused"),
            RecorderNow::Recording { time, .. } => time.clone(),
            RecorderNow::Stopping => "Saving".into(),
            RecorderNow::Saved => "Saved".into(),
        }
    }

    pub fn running(&self) -> bool {
        matches!(self, RecorderNow::Recording { .. })
    }
}

/// Everything the page and the bar show.
#[derive(Clone, Default)]
pub struct RecorderLook {
    pub choices: RecordingChoices,
    /// Every display: Windows' name for it, and its number.
    pub displays: Vec<(String, usize)>,
    /// The one that's recorded.
    pub display: String,
    /// Programs that play sound, and programs with a window, with the picked ones first.
    pub sounding: Vec<PickedApp>,
    pub on_screen: Vec<PickedApp>,
    pub open: Option<RecorderPart>,
    pub now: RecorderNow,
    /// The screen, and how big the picture is.
    pub picture: Option<(Arc<RenderImage>, (u32, u32))>,
    /// Why there's no picture.
    pub no_picture: Option<String>,
    pub hotkey: Option<String>,
    /// The last clip made: its name and how big it is.
    pub last: Option<(String, String)>,
    /// The bar: the mouse is on it, its choices are open, and every program is listed.
    pub pointed: bool,
    pub choosing: bool,
    pub more: bool,
}

type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type Does = Rc<dyn Fn(RecorderEvent) -> Click>;

fn doing(on: Option<RecorderHandler>) -> Does {
    Rc::new(move |e: RecorderEvent| {
        let on = on.clone();
        Box::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
            if let Some(on) = &on {
                on(&e, w, cx);
            }
        })
    })
}

/// One choice: a raised key when it's on, an outline when it's off.
#[derive(IntoElement)]
struct Chip {
    id: SharedString,
    label: SharedString,
    /// Shows its service's logo, if it has one.
    logo: bool,
    on: bool,
    click: Click,
    palette: Palette,
}

impl Chip {
    fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        on: bool,
        click: Click,
        palette: Palette,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            logo: false,
            on,
            click,
            palette,
        }
    }
    fn logo(mut self) -> Self {
        self.logo = true;
        self
    }
}

impl RenderOnce for Chip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let (h, on_hover) = motion::hover(self.id.clone(), window, cx);
        let ink = if self.on {
            pal.text
        } else {
            theme::mix(pal.muted, pal.text, h)
        };
        let logo = self
            .logo
            .then(|| inline_core::service_of(&self.label, "").and_then(|s| brands::logo(s.id)))
            .flatten();
        let click = self.click;
        let el = keyboard_target(div().id(self.id), pal, window)
            .h(theme::r(34.0))
            .px(theme::ctl_pad_x())
            .flex()
            .flex_none()
            .items_center()
            .gap(theme::s8())
            .rounded(theme::r_ctl())
            .cursor_pointer()
            .whitespace_nowrap()
            .text_token(theme::SMALL_MEDIUM)
            .text_color(ink)
            .on_hover(on_hover)
            .on_click(move |e, w, cx| click(e, w, cx))
            .when_some(logo, |el, path| {
                el.child(
                    svg()
                        .flex_none()
                        .size(theme::r(16.0))
                        .path(SharedString::from(path))
                        .text_color(ink),
                )
            })
            .child(self.label);
        if self.on {
            raised(el, pal, window)
        } else {
            el.border_color(pal.line_strong)
        }
    }
}

/// The programs whose sound is recorded, and the microphone.
fn sound_chips(look: &RecorderLook, does: &Does, pal: Palette) -> Vec<Chip> {
    let c = &look.choices;
    let mut all = vec![Chip::new(
        "sound-everything",
        "Everything",
        c.everything,
        does(RecorderEvent::Everything),
        pal,
    )];
    all.extend(look.sounding.iter().map(|a| {
        Chip::new(
            format!("sound-{}", a.exe),
            a.name.clone(),
            c.sound_from.iter().any(|s| s.exe == a.exe),
            does(RecorderEvent::SoundFrom(a.clone())),
            pal,
        )
        .logo()
    }));
    all.push(Chip::new(
        "sound-microphone",
        "Microphone",
        c.microphone,
        does(RecorderEvent::Microphone),
        pal,
    ));
    all
}

/// The programs left out of the picture. `every`: also those that aren't.
fn hidden_chips(look: &RecorderLook, every: bool, does: &Does, pal: Palette) -> Vec<Chip> {
    look.on_screen
        .iter()
        .filter_map(|a| {
            let on = look.choices.hidden.iter().any(|h| h.exe == a.exe);
            (on || every).then(|| {
                Chip::new(
                    format!("hidden-{}", a.exe),
                    a.name.clone(),
                    on,
                    does(RecorderEvent::Hide(a.clone())),
                    pal,
                )
                .logo()
            })
        })
        .collect()
}

fn note(words: impl Into<SharedString>, ink: Hsla) -> AnyElement {
    div()
        .text_token(theme::SMALL)
        .text_color(ink)
        .child(words.into())
        .into_any_element()
}

#[derive(IntoElement)]
pub struct RecorderPage {
    palette: Palette,
    look: RecorderLook,
    on: Option<RecorderHandler>,
}

impl RecorderPage {
    pub fn new(palette: Palette, look: RecorderLook) -> Self {
        Self {
            palette,
            look,
            on: None,
        }
    }
    pub fn on_event(mut self, f: RecorderHandler) -> Self {
        self.on = Some(f);
        self
    }
}

/// Room for everything on the page that isn't the picture.
const AROUND: f32 = 384.0;

/// The picture's size on the page: as large as fits, whatever it's made of.
pub fn preview_size(picture: (u32, u32), room: (f32, f32)) -> (f32, f32) {
    let (w, h) = (picture.0.max(1) as f32, picture.1.max(1) as f32);
    let by = (room.0 / w).min(room.1 / h);
    (w * by, h * by)
}

/// A key under the picture: what it's for, and what it's set to.
#[derive(IntoElement)]
struct Key {
    label: &'static str,
    value: String,
    open: bool,
    click: Click,
    palette: Palette,
}

impl RenderOnce for Key {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let id = SharedString::from(format!("recorder-key-{}", self.label));
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let click = self.click;
        let look = div()
            .id(id)
            .min_w(theme::r(138.0))
            .py(theme::r(9.0))
            .px(theme::r(15.0))
            .rounded(theme::r(11.0))
            .flex()
            .flex_col()
            .cursor_pointer()
            .border(theme::hairline(window));
        let look = if self.open {
            look.bg(pal.well).border_color(pal.line_strong)
        } else {
            look.bg(theme::mix(pal.raised_big(), pal.control, h))
                .border_color(pal.edge.opacity(0.0))
                .shadow(pal.shadow_raised(window))
        };
        look.on_hover(on_hover)
            .on_click(move |e, w, cx| click(e, w, cx))
            .child(note(self.label, pal.muted))
            .child(
                div()
                    .max_w(theme::r(230.0))
                    .truncate()
                    .text_token(theme::BODY_MEDIUM)
                    .text_color(pal.text)
                    .child(SharedString::from(self.value)),
            )
    }
}

/// The page's one main button, with a dot for the recording it starts or stops.
fn main_button(
    words: String,
    dot: Hsla,
    click: Click,
    pal: Palette,
    window: &Window,
) -> AnyElement {
    keyboard_target(div().id("recorder-start"), pal, window)
        .h(theme::r(42.0))
        .px(theme::s20())
        .rounded(theme::r(11.0))
        .bg(pal.accent)
        .hover(|s| s.bg(pal.accent.opacity(0.88)))
        .flex()
        .items_center()
        .gap(theme::r(10.0))
        .cursor_pointer()
        .text_token(theme::BODY_MEDIUM)
        .text_color(pal.on_accent)
        .on_click(move |e, w, cx| click(e, w, cx))
        .child(
            div()
                .flex_none()
                .size(theme::r(10.0))
                .rounded_full()
                .bg(dot),
        )
        .child(SharedString::from(words))
        .into_any_element()
}

impl RenderOnce for RecorderPage {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let look = self.look;
        let does = doing(self.on);
        let across = theme::layout_width(window) - 2.0 * theme::PAGE_EDGE_PX;
        // The keys stand in two rows there.
        let more = if across < 760.0 { 76.0 } else { 0.0 };
        let high = (theme::window_height(window) - AROUND - more).clamp(180.0, 900.0);
        let size = look.picture.as_ref().map_or((16, 9), |(_, s)| *s);
        let (w, h) = preview_size(size, (across, high));

        let preview = div()
            .w(theme::r(w))
            .h(theme::r(h))
            .flex_none()
            .rounded(theme::r_panel())
            .bg(pal.well)
            .border(theme::hairline(window))
            .border_color(pal.line)
            .flex()
            .items_center()
            .justify_center()
            .map(|el| match (&look.no_picture, &look.picture) {
                (Some(why), _) => el.child(note(why.clone(), pal.muted)),
                (None, Some((picture, _))) => el.child(
                    img(ImageSource::Render(picture.clone()))
                        .size_full()
                        .rounded(theme::r_panel())
                        .object_fit(ObjectFit::Fill),
                ),
                _ => el,
            });

        let c = &look.choices;
        let number = look
            .displays
            .iter()
            .find(|(id, _)| *id == look.display)
            .map_or(1, |(_, n)| *n);
        let keys = [
            (RecorderPart::Screen, "Screen", format!("Display {number}")),
            (RecorderPart::Rate, "Frames a second", c.fps.to_string()),
            (RecorderPart::Countdown, "Timer", c.countdown_words()),
            (RecorderPart::Sound, "Sound", c.sound_words()),
            (RecorderPart::Hidden, "Hidden", c.hidden_words()),
        ]
        .map(|(part, label, value)| Key {
            label,
            value,
            open: look.open == Some(part),
            click: does(RecorderEvent::Open(part)),
            palette: pal,
        });

        let chips: Option<Vec<Chip>> = look.open.map(|part| match part {
            RecorderPart::Screen => look
                .displays
                .iter()
                .map(|(id, n)| {
                    Chip::new(
                        format!("screen-{n}"),
                        format!("Display {n}"),
                        *id == look.display,
                        does(RecorderEvent::Display(id.clone())),
                        pal,
                    )
                })
                .collect(),
            RecorderPart::Rate => FRAME_RATES
                .iter()
                .map(|n| {
                    Chip::new(
                        format!("rate-{n}"),
                        n.to_string(),
                        *n == c.fps,
                        does(RecorderEvent::Rate(*n)),
                        pal,
                    )
                })
                .collect(),
            RecorderPart::Countdown => COUNTDOWNS
                .iter()
                .map(|n| {
                    let named = RecordingChoices {
                        countdown: *n,
                        ..Default::default()
                    };
                    Chip::new(
                        format!("countdown-{n}"),
                        named.countdown_words(),
                        *n == c.countdown,
                        does(RecorderEvent::Countdown(*n)),
                        pal,
                    )
                })
                .collect(),
            RecorderPart::Sound => sound_chips(&look, &does, pal),
            RecorderPart::Hidden => hidden_chips(&look, true, &does, pal),
        });

        let start = div()
            .min_h(theme::r(42.0))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(theme::s16());
        let start = match &look.now {
            RecorderNow::Ready | RecorderNow::Saved => start
                .child(main_button(
                    "Start recording".into(),
                    pal.badge,
                    does(RecorderEvent::Start),
                    pal,
                    window,
                ))
                .when_some(look.hotkey.clone(), |el, key| {
                    el.child(note(format!("or {key}, from anywhere"), pal.muted))
                }),
            RecorderNow::Counting(n) => start.child(main_button(
                format!("Starts in {n}. Cancel"),
                pal.badge,
                does(RecorderEvent::Start),
                pal,
                window,
            )),
            RecorderNow::Starting | RecorderNow::Stopping => {
                start.child(note(look.now.words(), pal.muted))
            }
            RecorderNow::Recording { time, paused } => start
                .child(main_button(
                    "Stop recording".into(),
                    if *paused { pal.muted } else { pal.badge },
                    does(RecorderEvent::Stop),
                    pal,
                    window,
                ))
                .child(
                    Button::new(
                        "recorder-pause",
                        if *paused { "Carry on" } else { "Pause" },
                        pal,
                    )
                    .keyboard()
                    .on_click(does(RecorderEvent::Pause)),
                )
                .child(
                    div()
                        .min_w(theme::r(44.0))
                        .text_token(theme::BODY_MEDIUM)
                        .text_color(pal.text)
                        .child(SharedString::from(time.clone())),
                ),
        };
        let last = look
            .last
            .filter(|_| matches!(look.now, RecorderNow::Ready | RecorderNow::Saved));

        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(theme::s20())
            .child(preview)
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(theme::s12())
                    .children(keys),
            )
            .when_some(chips, |el, chips| {
                let none = chips.is_empty();
                el.child(
                    div()
                        .w_full()
                        .max_w(theme::r(860.0))
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap(theme::s8())
                        .children(chips)
                        .when(none, |el| {
                            el.child(note("No other program has a window open.", pal.muted))
                        }),
                )
            })
            .child(start)
            .when_some(last, |el, (name, size)| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_center()
                        .gap(theme::s4())
                        .child(
                            div()
                                .pr(theme::s8())
                                .child(note(format!("{name}, {size}"), pal.muted)),
                        )
                        .children(
                            [
                                ("Play", RecorderEvent::PlayLast),
                                ("Copy", RecorderEvent::CopyLast),
                                ("Show in folder", RecorderEvent::ShowLast),
                            ]
                            .map(|(label, event)| {
                                Button::new(
                                    ElementId::Name(format!("recorder-last-{label}").into()),
                                    label,
                                    pal,
                                )
                                .kind(ButtonKind::Quiet)
                                .on_click(does(event))
                            }),
                        ),
                )
            })
    }
}

/// The timer's height, and what's between it and its choices.
const BAR: f32 = 36.0;
const BAR_GAP: f32 = 8.0;
const BAR_PAD: f32 = 13.0;
const BAR_DOT: f32 = 10.0;
const BAR_BETWEEN: f32 = 9.0;
const BAR_AFTER: f32 = 3.0;
const BAR_KEY: f32 = 30.0;
/// The choices' width, and the most height they get; the window is this high while open.
const CHOICES: (f32, f32) = (330.0, 520.0);

/// Pointed at while it records, it has its buttons.
fn opens(look: &RecorderLook) -> bool {
    look.pointed && look.now.running()
}

fn bar_width(look: &RecorderLook, window: &Window) -> f32 {
    let words = theme::text_width(&look.now.words(), theme::SMALL_MEDIUM, window).ceil() + 1.0;
    // What follows the words: the keys, or the same room as before the dot. And the edges.
    let after = if opens(look) {
        BAR_BETWEEN + 3.0 * BAR_KEY + BAR_AFTER
    } else {
        BAR_PAD
    };
    BAR_PAD + BAR_DOT + BAR_BETWEEN + words + after + 2.0
}

/// How big the bar's window is, in design px: only what it shows, so nothing under it is
/// kept from the mouse.
pub fn bar_size(look: &RecorderLook, window: &Window) -> (f32, f32) {
    let bar = bar_width(look, window);
    if look.choosing && opens(look) {
        (CHOICES.0.max(bar), BAR + BAR_GAP + CHOICES.1)
    } else {
        (bar, BAR)
    }
}

/// The timer in the corner of the screen, on a window of its own that recordings don't see.
#[derive(IntoElement)]
pub struct RecorderBar {
    palette: Palette,
    look: RecorderLook,
    on: Option<RecorderHandler>,
}

impl RecorderBar {
    pub fn new(palette: Palette, look: RecorderLook) -> Self {
        Self {
            palette,
            look,
            on: None,
        }
    }
    pub fn on_event(mut self, f: RecorderHandler) -> Self {
        self.on = Some(f);
        self
    }
}

fn bar_key(
    id: &'static str,
    icon: &'static str,
    on: bool,
    click: Click,
    pal: Palette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (h, on_hover) = motion::hover(id, window, cx);
    let h = if on { 1.0 } else { h };
    div()
        .id(id)
        .size(theme::r(BAR_KEY))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::r_ctl())
        .cursor_pointer()
        .bg(theme::mix(pal.control.opacity(0.0), pal.control, h))
        .on_hover(on_hover)
        .on_click(move |e, w, cx| click(e, w, cx))
        .child(svg().path(icon).size(theme::r(18.0)).text_color(pal.text))
        .into_any_element()
}

/// The choices under the bar.
fn bar_choices(look: &RecorderLook, does: &Does, pal: Palette, window: &Window) -> AnyElement {
    let group = |words: &'static str| {
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(theme::r(6.0))
            .child(note(words, pal.muted))
    };
    let wrap = || div().w_full().flex().flex_wrap().gap(theme::r(7.0));
    let rate = FRAME_RATES
        .iter()
        .position(|n| *n == look.choices.fps)
        .unwrap_or(1);
    let screen = look
        .displays
        .iter()
        .position(|(id, _)| *id == look.display)
        .unwrap_or(0);
    let ids: Vec<String> = look.displays.iter().map(|(id, _)| id.clone()).collect();
    let add = (!look.more).then(|| {
        Chip::new(
            "hidden-add",
            "Add an app",
            false,
            does(RecorderEvent::MoreApps),
            pal,
        )
    });
    let (does_screen, does_rate) = (does.clone(), does.clone());
    div()
        .id("bar-choices-panel")
        .w(theme::r(CHOICES.0))
        .max_h(theme::r(CHOICES.1))
        .overflow_y_scroll()
        .rounded(theme::r_panel())
        .bg(pal.float)
        .border(theme::hairline(window))
        .border_color(pal.line_strong)
        .p(theme::s16())
        .flex()
        .flex_col()
        .gap(theme::s12())
        .when(look.displays.len() > 1, |el| {
            let numbers = look
                .displays
                .iter()
                .map(|(_, n)| n.to_string().into())
                .collect();
            el.child(group("Screen").child(
                Segmented::new("bar-screen", numbers, screen, pal).on_select(move |i, w, cx| {
                    if let Some(id) = ids.get(*i) {
                        does_screen(RecorderEvent::Display(id.clone()))(
                            &ClickEvent::default(),
                            w,
                            cx,
                        );
                    }
                }),
            ))
        })
        .child(
            group("Frames a second").child(
                Segmented::new(
                    "bar-rate",
                    FRAME_RATES.iter().map(|n| n.to_string().into()).collect(),
                    rate,
                    pal,
                )
                .on_select(move |i, w, cx| {
                    if let Some(n) = FRAME_RATES.get(*i) {
                        does_rate(RecorderEvent::Rate(*n))(&ClickEvent::default(), w, cx);
                    }
                }),
            ),
        )
        .child(group("Sound from").child(wrap().children(sound_chips(look, does, pal))))
        .child(
            group("Hidden").child(
                wrap()
                    .children(hidden_chips(look, look.more, does, pal))
                    .children(add),
            ),
        )
        .into_any_element()
}

impl RenderOnce for RecorderBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let look = self.look;
        let does = doing(self.on);
        let open = opens(&look);
        let paused = matches!(look.now, RecorderNow::Recording { paused: true, .. });
        let quiet = paused || look.now == RecorderNow::Saved;
        let bar = div()
            .w(theme::r(bar_width(&look, window)))
            .h(theme::r(BAR))
            .flex_none()
            .rounded(theme::r(10.0))
            .bg(pal.float)
            .border(theme::hairline(window))
            .border_color(pal.line_strong)
            .pl(theme::r(BAR_PAD))
            .flex()
            .items_center()
            .gap(theme::r(BAR_BETWEEN))
            .overflow_hidden()
            .child(
                div()
                    .flex_none()
                    .size(theme::r(BAR_DOT))
                    .rounded_full()
                    .bg(if quiet { pal.muted } else { pal.badge }),
            )
            .child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .text_token(theme::SMALL_MEDIUM)
                    .text_color(pal.text)
                    .child(SharedString::from(look.now.words())),
            );
        let bar = if open {
            let pause = if paused { assets::PLAY } else { assets::PAUSE };
            let keys = [
                ("bar-pause", pause, false, RecorderEvent::Pause),
                ("bar-stop", assets::STOP, false, RecorderEvent::Stop),
                (
                    "bar-choices",
                    assets::CHOICES,
                    look.choosing,
                    RecorderEvent::Choices,
                ),
            ]
            .map(|(id, icon, on, e)| bar_key(id, icon, on, does(e), pal, window, cx));
            bar.child(div().flex().flex_none().children(keys))
        } else {
            bar
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_end()
            .gap(theme::r(BAR_GAP))
            .child(bar)
            .when(look.choosing && open, |el| {
                el.child(bar_choices(&look, &does, pal, window))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_fills_the_room_it_has() {
        assert_eq!(preview_size((960, 540), (1920.0, 1080.0)), (1920.0, 1080.0));
        assert_eq!(preview_size((540, 960), (1000.0, 480.0)), (270.0, 480.0));
    }

    #[test]
    fn the_timer_says_what_it_does() {
        let at = |paused| RecorderNow::Recording {
            time: "0:42".into(),
            paused,
        };
        assert_eq!(at(false).words(), "0:42");
        assert_eq!(at(true).words(), "0:42 paused");
        assert_eq!(RecorderNow::Counting(3).words(), "Starts in 3");
    }
}
