//! A Tier 1 plugin's tool screen: no card.
//! The thing being worked on comes first and big (the picture, the video with its trim
//! strip, the colour itself), then the choices as one line or one sentence, then the result.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Entity, Hsla, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ObjectFit, ParentElement, Pixels, Point, RenderOnce, SharedString,
    Styled, StyledImage, Window, canvas, div, prelude::FluentBuilder, relative,
};
use gpui_component::input::InputState;

use crate::components::{Button, ButtonKind, Link, LinkTone, Segmented, plain_input};
use crate::theme::{self, Palette, TextStyled};

/// What the screen shows first.
pub enum ToolMedia {
    None,
    /// A file field with nothing in it yet.
    Empty {
        what: String,
    },
    Picture(PathBuf),
    /// A video with a range over it: frames in order, and the part kept, as fractions.
    Video {
        frames: Vec<PathBuf>,
        from: f32,
        to: f32,
        strip: Rc<Cell<Option<Bounds<Pixels>>>>,
    },
    /// A file Inline can't show, by name, with why if there's a reason.
    Named {
        name: String,
        note: Option<String>,
    },
    /// A colour field: the colour fills the block and is typed on.
    Colour {
        input: Entity<InputState>,
    },
    /// The one thing to type, large, with how to write it underneath.
    Line {
        label: String,
        help: String,
        input: Entity<InputState>,
    },
    /// A long text field.
    LongText {
        label: String,
        input: Entity<InputState>,
    },
}

/// One piece of the line under the media.
pub enum ToolPart {
    Words(String),
    Choice {
        id: String,
        options: Vec<String>,
        selected: usize,
    },
    Input {
        label: String,
        input: Entity<InputState>,
    },
    /// A range shown as words, set on the strip.
    Range(String),
    /// A file field that isn't the media: its file name and a Choose button.
    File {
        id: String,
        name: Option<String>,
    },
}

pub enum ToolResult {
    None,
    /// Lines of text; a line of `Word value` reads as a row with Copy.
    Text(String),
    Picture {
        path: PathBuf,
        said: String,
    },
    File {
        path: PathBuf,
        said: String,
    },
    Error(String),
}

pub type ToolIndexHandler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;
pub type ToolStrHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;
pub type ToolChoiceHandler = Rc<dyn Fn(&(String, usize), &mut Window, &mut App)>;
pub type ToolPathHandler = Rc<dyn Fn(&PathBuf, &mut Window, &mut App)>;
pub type ToolPointHandler = Rc<dyn Fn(&Point<Pixels>, &mut Window, &mut App)>;
type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ToolPage {
    palette: Palette,
    actions: Vec<String>,
    action: usize,
    media: ToolMedia,
    /// The media's file name, under it.
    file_line: Option<String>,
    parts: Vec<ToolPart>,
    /// Whether the parts read as one sentence, in large type.
    sentence: bool,
    preview: Option<String>,
    button: Option<String>,
    running: bool,
    result: ToolResult,
    on_action: Option<ToolIndexHandler>,
    on_choice: Option<ToolChoiceHandler>,
    on_choose: Option<ToolStrHandler>,
    on_run: Option<Click>,
    on_copy: Option<ToolStrHandler>,
    on_reveal: Option<ToolPathHandler>,
    on_strip_down: Option<ToolPointHandler>,
}

impl ToolPage {
    pub fn new(palette: Palette, media: ToolMedia, parts: Vec<ToolPart>) -> Self {
        Self {
            palette,
            actions: Vec::new(),
            action: 0,
            media,
            file_line: None,
            parts,
            sentence: false,
            preview: None,
            button: None,
            running: false,
            result: ToolResult::None,
            on_action: None,
            on_choice: None,
            on_choose: None,
            on_run: None,
            on_copy: None,
            on_reveal: None,
            on_strip_down: None,
        }
    }
    pub fn actions(mut self, labels: Vec<String>, selected: usize) -> Self {
        self.actions = labels;
        self.action = selected;
        self
    }
    pub fn file_line(mut self, line: Option<String>) -> Self {
        self.file_line = line;
        self
    }
    pub fn sentence(mut self, sentence: bool) -> Self {
        self.sentence = sentence;
        self
    }
    pub fn preview(mut self, preview: Option<String>) -> Self {
        self.preview = preview;
        self
    }
    /// The main button; `None` for an action that runs by itself.
    pub fn button(mut self, label: Option<String>, running: bool) -> Self {
        self.button = label;
        self.running = running;
        self
    }
    pub fn result(mut self, result: ToolResult) -> Self {
        self.result = result;
        self
    }
    pub fn on_action(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_action = Some(Rc::new(f));
        self
    }
    pub fn on_choice(
        mut self,
        f: impl Fn(&(String, usize), &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_choice = Some(Rc::new(f));
        self
    }
    /// Choose a file for the field with this id (`""` for the media).
    pub fn on_choose(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_choose = Some(Rc::new(f));
        self
    }
    pub fn on_run(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_run = Some(Rc::new(f));
        self
    }
    pub fn on_copy(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_copy = Some(Rc::new(f));
        self
    }
    pub fn on_reveal(mut self, f: impl Fn(&PathBuf, &mut Window, &mut App) + 'static) -> Self {
        self.on_reveal = Some(Rc::new(f));
        self
    }
    /// A press on the trim strip, at a window position.
    pub fn on_strip_down(
        mut self,
        f: impl Fn(&Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_strip_down = Some(Rc::new(f));
        self
    }
}

/// The big frame's height: pictures and videos fit inside it.
fn media_height() -> gpui::Rems {
    theme::r(520.0)
}

fn strip_height() -> gpui::Rems {
    theme::r(48.0)
}

fn swatch_height() -> gpui::Rems {
    theme::r(300.0)
}

/// `#3b4fd8`, `#38f`, `rgb(59, 79, 216)` as a colour to fill the swatch with.
pub fn read_colour(text: &str) -> Option<Hsla> {
    let t = text.trim().to_ascii_lowercase();
    // The slices below cut by byte, so anything else can't be a colour here.
    if !t.is_ascii() {
        return None;
    }
    if let Some(hex) = t.strip_prefix('#') {
        let full: String = match hex.len() {
            3 | 4 => hex.chars().take(3).flat_map(|c| [c, c]).collect(),
            6 | 8 => hex[..6].to_string(),
            _ => return None,
        };
        return u32::from_str_radix(&full, 16)
            .ok()
            .map(|n| gpui::rgb(n).into());
    }
    let inner = t
        .strip_prefix("rgba(")
        .or_else(|| t.strip_prefix("rgb("))?
        .trim_end_matches(')');
    let n: Vec<u32> = inner
        .split([',', ' ', '/'])
        .filter(|s| !s.is_empty())
        .take(3)
        .filter_map(|s| s.trim().parse::<f32>().ok())
        .map(|v| v.clamp(0.0, 255.0).round() as u32)
        .collect();
    (n.len() == 3).then(|| gpui::rgb((n[0] << 16) | (n[1] << 8) | n[2]).into())
}

/// A result this short is the answer itself, so it shows large.
const SHORT_RESULT: usize = 40;

/// A result's lines as rows of a name and its value (`Hex #3b4fd8`), when that's what they
/// are. One line on its own is only a row when its name is a code, such as `SHA-256`;
/// otherwise it's a sentence, such as `5 ft = 152.4 cm`.
fn result_rows<'a>(lines: &[&'a str]) -> Option<Vec<(&'a str, &'a str)>> {
    let code = |k: &str| {
        k.len() > 1
            && k.starts_with(|c: char| c.is_ascii_uppercase())
            && k.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-')
    };
    lines
        .iter()
        .map(|l| l.trim().split_once(char::is_whitespace))
        .map(|p| p.filter(|(k, _)| k.chars().count() <= 12 && (lines.len() > 1 || code(k))))
        .collect()
}

fn ink_on(colour: Hsla) -> Hsla {
    if colour.l > 0.62 {
        gpui::black()
    } else {
        gpui::white()
    }
}

impl RenderOnce for ToolPage {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let mut page = div().w_full().flex().flex_col();

        if self.actions.len() > 1 {
            let mut seg = Segmented::new(
                "tool-actions",
                self.actions
                    .iter()
                    .map(|a| SharedString::from(a.clone()))
                    .collect(),
                self.action,
                pal,
            );
            if let Some(f) = self.on_action.clone() {
                seg = seg.on_select(move |i, w, cx| f(i, w, cx));
            }
            page = page.child(div().mb(theme::s16()).flex().child(seg));
        }

        let choose = self.on_choose.clone();
        let media: Option<AnyElement> = match self.media {
            ToolMedia::None => None,
            ToolMedia::Empty { what } => Some(
                div()
                    .id("tool-drop")
                    .w_full()
                    .h(theme::r(240.0))
                    .rounded(theme::r_card())
                    .border(line)
                    .border_color(pal.line_strong)
                    .border_dashed()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(theme::s12())
                    .text_token(theme::BODY)
                    .text_color(pal.muted)
                    .child(SharedString::from(format!("Drop a {what} here")))
                    .child(
                        Button::new("tool-choose-media", "Choose…", pal)
                            .when_some(choose.clone(), |b, f| {
                                b.on_click(move |_, w, cx| f("", w, cx))
                            }),
                    )
                    .into_any_element(),
            ),
            ToolMedia::Picture(path) => Some(
                div()
                    .w_full()
                    .h(media_height())
                    .flex()
                    .items_center()
                    .justify_start()
                    .child(
                        crate::pictures::show(path)
                            .max_w_full()
                            .max_h_full()
                            .rounded(theme::r_card())
                            .object_fit(ObjectFit::Contain),
                    )
                    .into_any_element(),
            ),
            ToolMedia::Video {
                frames,
                from,
                to,
                strip,
            } => {
                // The big frame is the one where the kept part starts.
                let n = frames.len().max(1);
                let at = ((from * n as f32) as usize).min(n - 1);
                let big = frames.get(at).cloned();
                let mut row = div().size_full().flex().flex_row();
                for f in frames {
                    row = row.child(
                        div().flex_1().h_full().overflow_hidden().child(
                            crate::pictures::show(f)
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        ),
                    );
                }
                let on_down = self.on_strip_down.clone();
                let strip_el = div()
                    .id("tool-strip")
                    .relative()
                    .w_full()
                    .h(strip_height())
                    .mt(theme::s12())
                    .rounded(theme::r_ctl())
                    .overflow_hidden()
                    .cursor_pointer()
                    .child(row.opacity(0.55))
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(relative(from.clamp(0.0, 1.0)))
                            .w(relative((to - from).clamp(0.0, 1.0)))
                            .rounded(theme::r_ctl())
                            .border_2()
                            .border_color(pal.accent)
                            .bg(pal.accent.opacity(0.12)),
                    )
                    .child(
                        canvas(move |b, _, _| strip.set(Some(b)), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .when_some(on_down, |el, f| {
                        el.on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, w, cx| {
                            f(&ev.position, w, cx)
                        })
                    });
                Some(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .w_full()
                                .h(media_height())
                                .flex()
                                .items_center()
                                .when_some(big, |el, p| {
                                    el.child(
                                        crate::pictures::show(p)
                                            .size_full()
                                            .object_fit(ObjectFit::Contain),
                                    )
                                }),
                        )
                        .child(strip_el)
                        .into_any_element(),
                )
            }
            ToolMedia::Named { name, note } => Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::s4())
                    .child(
                        div()
                            .text_token(theme::SAID)
                            .text_color(pal.text)
                            .child(SharedString::from(name)),
                    )
                    .when_some(note, |el, n| {
                        el.child(
                            div()
                                .text_token(theme::BODY)
                                .text_color(pal.muted)
                                .child(SharedString::from(n)),
                        )
                    })
                    .into_any_element(),
            ),
            ToolMedia::Colour { input } => {
                let text = input.read(_cx).value().to_string();
                let fill = read_colour(&text);
                let ink = fill.map_or(pal.text, ink_on);
                Some(
                    div()
                        .relative()
                        .w_full()
                        .h(swatch_height())
                        .rounded(theme::r_card())
                        .border(line)
                        .border_color(pal.line_strong)
                        .bg(fill.unwrap_or(pal.surface_hi))
                        .child(
                            div()
                                .absolute()
                                .left(theme::s24())
                                .top(theme::s20())
                                .text_token(theme::SMALL)
                                .text_color(ink.opacity(0.7))
                                .child("Type or paste a colour"),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(theme::s24())
                                .right(theme::s24())
                                .bottom(theme::s20())
                                .text_color(ink)
                                .child(
                                    plain_input(&input, theme::DISPLAY).font_family(theme::MONO),
                                ),
                        )
                        .into_any_element(),
                )
            }
            ToolMedia::Line { label, help, input } => Some(
                div()
                    .w_full()
                    .px(theme::s24())
                    .py(theme::s20())
                    .flex()
                    .flex_col()
                    .gap(theme::s12())
                    .rounded(theme::r_card())
                    .bg(pal.well)
                    .border(line)
                    .border_color(pal.line_strong)
                    .child(
                        div()
                            .text_token(theme::SMALL_MEDIUM)
                            .text_color(pal.muted)
                            .child(SharedString::from(label)),
                    )
                    .child(
                        div()
                            .text_color(pal.text)
                            .child(plain_input(&input, theme::DISPLAY)),
                    )
                    .when(!help.is_empty(), |el| {
                        el.child(
                            div()
                                .text_token(theme::BODY)
                                .text_color(pal.muted)
                                .child(SharedString::from(help)),
                        )
                    })
                    .into_any_element(),
            ),
            ToolMedia::LongText { label, input } => Some(
                div()
                    .w_full()
                    .px(theme::s24())
                    .py(theme::s20())
                    .flex()
                    .flex_col()
                    .gap(theme::s12())
                    .rounded(theme::r_card())
                    .bg(pal.well)
                    .border(line)
                    .border_color(pal.line_strong)
                    .text_color(pal.text)
                    .child(
                        div()
                            .text_token(theme::SMALL_MEDIUM)
                            .text_color(pal.muted)
                            .child(SharedString::from(label)),
                    )
                    .child(plain_input(&input, theme::LEAD).h(theme::r(168.0)))
                    .into_any_element(),
            ),
        };
        if let Some(m) = media {
            page = page.child(m);
        }

        // The line under the media: the choices, as one sentence or one row.
        let words = if self.sentence {
            theme::SAID
        } else {
            theme::BODY
        };
        let mut row = div()
            .w_full()
            .mt(theme::s16())
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(theme::s12());
        let mut controls = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(theme::s12())
            .text_token(words)
            .text_color(pal.text);
        for (i, part) in self.parts.into_iter().enumerate() {
            let el: AnyElement = match part {
                ToolPart::Words(w) => div().child(SharedString::from(w)).into_any_element(),
                ToolPart::Range(w) => div()
                    .text_color(pal.text)
                    .child(SharedString::from(w))
                    .into_any_element(),
                ToolPart::Choice {
                    id,
                    options,
                    selected,
                } => {
                    let mut seg = Segmented::new(
                        SharedString::from(format!("tool-choice-{i}")),
                        options.into_iter().map(SharedString::from).collect(),
                        selected,
                        pal,
                    );
                    if let Some(f) = self.on_choice.clone() {
                        seg = seg.on_select(move |k, w, cx| f(&(id.clone(), *k), w, cx));
                    }
                    seg.into_any_element()
                }
                ToolPart::Input { label, input } => div()
                    .flex()
                    .items_center()
                    .gap(theme::s8())
                    .when(!self.sentence, |el| {
                        el.child(
                            div()
                                .text_token(theme::SMALL_MEDIUM)
                                .text_color(pal.muted)
                                .child(SharedString::from(label)),
                        )
                    })
                    .child(
                        div()
                            .w(theme::r(160.0))
                            .px(theme::ctl_pad_x())
                            .py(theme::input_pad_y())
                            .rounded(theme::r_ctl())
                            .bg(pal.well)
                            .border(line)
                            .border_color(pal.line_strong)
                            .text_token(theme::BODY)
                            .child(plain_input(&input, theme::BODY)),
                    )
                    .into_any_element(),
                ToolPart::File { id, name } => {
                    let f = choose.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s8())
                        .child(SharedString::from(
                            name.unwrap_or_else(|| "No file yet".into()),
                        ))
                        .child(
                            Button::new(
                                SharedString::from(format!("tool-file-{i}")),
                                "Choose…",
                                pal,
                            )
                            .when_some(f, |b, f| b.on_click(move |_, w, cx| f(&id, w, cx))),
                        )
                        .into_any_element()
                }
            };
            controls = controls.child(el);
        }
        row = row.child(controls);
        if let Some(p) = self.preview {
            row = row.child(
                div()
                    .text_token(theme::SAID)
                    .text_color(pal.text)
                    .child(SharedString::from(p)),
            );
        }
        let mut end = div().ml_auto().flex().items_center().gap(theme::s8());
        if let Some(label) = self.button {
            let label = if self.running {
                "Working…".to_string()
            } else {
                label
            };
            let mut b = Button::new("tool-run", label, pal).kind(ButtonKind::Main);
            if let (Some(f), false) = (self.on_run.clone(), self.running) {
                b = b.on_click(move |ev, w, cx| f(ev, w, cx));
            }
            end = end.child(b);
        }
        row = row.child(end);
        page = page.child(row);

        if let Some(line_text) = self.file_line {
            page = page.child(
                div()
                    .mt(theme::s8())
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(SharedString::from(line_text)),
            );
        }

        // The result.
        let copy = self.on_copy.clone();
        let reveal = self.on_reveal.clone();
        let said = |text: String, path: PathBuf| {
            div()
                .mt(theme::s12())
                .flex()
                .items_center()
                .gap(theme::s12())
                .text_token(theme::BODY)
                .text_color(pal.text)
                .child(SharedString::from(text))
                .child(
                    Link::new("tool-reveal", "Show in folder", LinkTone::Muted, pal)
                        .when_some(reveal.clone(), |l, f| {
                            l.on_click(move |_, w, cx| f(&path, w, cx))
                        }),
                )
        };
        match self.result {
            ToolResult::None => {}
            ToolResult::Error(e) => {
                page = page.child(
                    div()
                        .mt(theme::s16())
                        .text_token(theme::BODY)
                        .text_color(pal.danger)
                        .child(SharedString::from(e)),
                );
            }
            ToolResult::Text(text) => {
                let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
                let pairs = result_rows(&lines);
                let mut list = div().mt(theme::s16()).w_full().flex().flex_col();
                match pairs {
                    Some(pairs) if !pairs.is_empty() => {
                        for (i, (k, v)) in pairs.into_iter().enumerate() {
                            let value = v.trim().to_string();
                            let f = copy.clone();
                            list = list.child(
                                div()
                                    .w_full()
                                    .py(theme::s8())
                                    .when(i > 0, |el| el.border_t(line).border_color(pal.line))
                                    .flex()
                                    .items_center()
                                    .gap(theme::s16())
                                    .child(
                                        div()
                                            .w(theme::r(72.0))
                                            .text_token(theme::BODY_MEDIUM)
                                            .text_color(pal.muted)
                                            .child(SharedString::from(k.to_string())),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_token(theme::BODY)
                                            .font_family(theme::MONO)
                                            .text_color(pal.text)
                                            .child(SharedString::from(value.clone())),
                                    )
                                    .child(
                                        Button::new(
                                            SharedString::from(format!("tool-copy-{i}")),
                                            "Copy",
                                            pal,
                                        )
                                        .kind(ButtonKind::Quiet)
                                        .when_some(f, |b, f| {
                                            b.on_click(move |_, w, cx| f(&value, w, cx))
                                        }),
                                    ),
                            );
                        }
                    }
                    _ => {
                        let all = text.trim().to_string();
                        list = list
                            .child(
                                div()
                                    .w_full()
                                    .text_token(if all.chars().count() <= SHORT_RESULT {
                                        theme::DISPLAY
                                    } else {
                                        theme::BODY
                                    })
                                    .text_color(pal.text)
                                    .child(SharedString::from(all.clone())),
                            )
                            .child(
                                div().mt(theme::s8()).flex().child(
                                    Button::new("tool-copy-all", "Copy", pal)
                                        .kind(ButtonKind::Quiet)
                                        .when_some(copy.clone(), |b, f| {
                                            b.on_click(move |_, w, cx| f(&all, w, cx))
                                        }),
                                ),
                            );
                    }
                }
                page = page.child(list);
            }
            ToolResult::Picture { path, said: text } => {
                page = page
                    .child(
                        div()
                            .mt(theme::s16())
                            .w_full()
                            .h(theme::r(320.0))
                            .flex()
                            .items_center()
                            .child(
                                crate::pictures::show(path.clone())
                                    .max_w_full()
                                    .max_h_full()
                                    .rounded(theme::r_card())
                                    .object_fit(ObjectFit::Contain),
                            ),
                    )
                    .child(said(text, path));
            }
            ToolResult::File { path, said: text } => {
                page = page.child(said(text, path));
            }
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_is_rows_or_a_sentence() {
        assert_eq!(result_rows(&["5 ft = 152.4 cm"]), None);
        assert_eq!(result_rows(&["Hello world"]), None);
        assert_eq!(
            result_rows(&["SHA-256 ab12"]),
            Some(vec![("SHA-256", "ab12")])
        );
        assert_eq!(
            result_rows(&["Hex #fff", "RGB 255, 255, 255"]),
            Some(vec![("Hex", "#fff"), ("RGB", "255, 255, 255")])
        );
    }

    #[test]
    fn colours_read_from_hex_and_rgb() {
        let blue: Hsla = gpui::rgb(0x3b4fd8).into();
        assert_eq!(read_colour("#3b4fd8"), Some(blue));
        assert_eq!(read_colour(" #3B4FD8 "), Some(blue));
        assert_eq!(read_colour("rgb(59, 79, 216)"), Some(blue));
        assert_eq!(read_colour("#fff"), Some(gpui::rgb(0xffffff).into()));
        assert_eq!(read_colour("blue"), None);
        assert_eq!(read_colour("#12345"), None);
        assert_eq!(read_colour("#12345€"), None);
    }
}
