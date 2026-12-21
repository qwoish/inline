//! An agent's preview opened over the page: the picture large, with marks you draw on it; its versions and
//! what you and the agent said in the panel beside it; and comparing two versions with a
//! line you drag across.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, Bounds, Context, EventEmitter, FocusHandle, Hsla, InteractiveElement,
    IntoElement, MouseButton, ObjectFit, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, Window, canvas, div, img,
    prelude::FluentBuilder, px, svg,
};
use gpui_component::input::{Input, InputState};
use inline_core::{MARK_RED, Mark, MarkKind, Message, Preview, Vault, YOU};

use crate::assets;
use crate::components::markup_stage::MarkupStage;
use crate::components::{Button, ButtonKind, float_panel};
use crate::theme::{self, Palette, TextStyled};

/// What the preview asks the window to do.
#[derive(Debug, Clone)]
pub enum PreviewEvent {
    Close,
    /// Something to say in a toast.
    Said(String),
    /// Something was written: the inbox and the board read again.
    Changed,
}

type Area = Rc<Cell<Option<Bounds<Pixels>>>>;

const TOOLS: [(MarkKind, &str, &str); 3] = [
    (MarkKind::Box, "Box", assets::TOOL_BOX),
    (MarkKind::Circle, "Circle", assets::TOOL_CIRCLE),
    (MarkKind::Arrow, "Arrow", assets::TOOL_ARROW),
];

pub struct PreviewView {
    vault: Vault,
    pal: Palette,
    preview: Preview,
    said: Vec<Message>,
    listening: bool,
    project_title: String,
    /// The version showing.
    version: u32,
    /// Comparing: the left version and the right one.
    compare: Option<(u32, u32)>,
    /// Where the line is while comparing, from 0 at the left to 1.
    split: f32,
    sliding: bool,
    /// Your marks on each version, not sent yet.
    marks: HashMap<u32, Vec<Mark>>,
    draft: Option<Mark>,
    tool: usize,
    input: gpui::Entity<InputState>,
    sizes: HashMap<u32, (u32, u32)>,
    /// Where the picture may go, from the last frame.
    room: Area,
    /// Where the picture is drawn, for marks.
    stage: Area,
    /// Where the two compared versions are drawn.
    pair: Area,
    focus: FocusHandle,
    busy: bool,
    /// The conversation opens at its newest message.
    talk_scroll: gpui::ScrollHandle,
    said_count: usize,
}

impl EventEmitter<PreviewEvent> for PreviewView {}

impl PreviewView {
    pub fn new(
        vault: Vault,
        preview: Preview,
        pal: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let version = preview.latest().map_or(1, |v| v.n);
        let placeholder = format!("Tell {} what to change", preview.from);
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .multi_line(true)
                .auto_grow(3, 10)
                .placeholder(placeholder)
        });
        let mut me = PreviewView {
            vault,
            pal,
            preview,
            said: Vec::new(),
            listening: false,
            project_title: String::new(),
            version,
            compare: None,
            split: 0.5,
            sliding: false,
            marks: HashMap::new(),
            draft: None,
            tool: 1,
            input,
            sizes: HashMap::new(),
            room: Rc::new(Cell::new(None)),
            stage: Rc::new(Cell::new(None)),
            pair: Rc::new(Cell::new(None)),
            focus: cx.focus_handle(),
            busy: false,
            talk_scroll: gpui::ScrollHandle::new(),
            said_count: 0,
        };
        me.read_again();
        me
    }

    pub fn set_palette(&mut self, pal: Palette, cx: &mut Context<Self>) {
        if self.pal.mode != pal.mode {
            self.pal = pal;
            cx.notify();
        }
    }

    /// Reads the preview, its conversation and whether its agent listens, again.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.read_again();
        cx.notify();
    }

    fn read_again(&mut self) {
        if let Ok(p) = self.vault.preview(&self.preview.id) {
            // A new version arrived: show it, unless you're comparing.
            let was_latest = self.preview.latest().map(|v| v.n) == Some(self.version);
            self.preview = p;
            if was_latest && self.compare.is_none() {
                self.version = self.preview.latest().map_or(1, |v| v.n);
            }
        }
        self.said = self
            .vault
            .conversation(&self.preview.id)
            .map(|c| c.messages)
            .unwrap_or_default();
        // Something new was said: the conversation shows its end.
        if self.said.len() != self.said_count {
            self.said_count = self.said.len();
            self.talk_scroll.scroll_to_bottom();
        }
        let from = self.preview.from.clone();
        self.listening = self
            .vault
            .listening()
            .iter()
            .any(|l| l.agent.eq_ignore_ascii_case(&from));
        self.project_title = self
            .preview
            .project
            .as_deref()
            .and_then(|p| self.vault.project(p).ok())
            .map(|p| p.title())
            .unwrap_or_default();
        for v in &self.preview.versions {
            if !self.sizes.contains_key(&v.n)
                && let Ok(size) = inline_core::image_size(&v.path)
            {
                self.sizes.insert(v.n, size);
            }
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    fn path_of(&self, n: u32) -> Option<PathBuf> {
        self.preview.version(n).map(|v| v.path.clone())
    }

    // ---- marks ---------------------------------------------------------------------------

    fn new_mark(&self, p: (f32, f32)) -> Option<Mark> {
        let size = self.sizes.get(&self.version)?;
        let base = size.0.max(size.1) as f32;
        Some(Mark {
            kind: TOOLS[self.tool].0,
            x1: p.0,
            y1: p.1,
            x2: p.0,
            y2: p.1,
            colour: MARK_RED.to_string(),
            width: (base / 320.0).clamp(3.0, 16.0),
            text: None,
        })
    }

    fn down(&mut self, p: (f32, f32), cx: &mut Context<Self>) {
        self.draft = self.new_mark(p);
        cx.notify();
    }

    fn drag(&mut self, p: (f32, f32), cx: &mut Context<Self>) {
        if let Some(d) = self.draft.as_mut() {
            d.x2 = p.0;
            d.y2 = p.1;
            cx.notify();
        }
    }

    fn up(&mut self, p: (f32, f32), cx: &mut Context<Self>) {
        let Some(mut d) = self.draft.take() else {
            return;
        };
        d.x2 = p.0;
        d.y2 = p.1;
        if (d.x2 - d.x1).abs() + (d.y2 - d.y1).abs() >= 4.0 {
            self.marks.entry(self.version).or_default().push(d);
        }
        cx.notify();
    }

    fn marks_words(&self) -> Option<String> {
        let marks = self.marks.get(&self.version).filter(|m| !m.is_empty())?;
        let what = if marks.len() == 1 {
            match marks[0].kind {
                MarkKind::Circle => "the circle".to_string(),
                MarkKind::Arrow => "the arrow".to_string(),
                _ => "the box".to_string(),
            }
        } else {
            format!("the {} marks", marks.len())
        };
        Some(format!("With {what} you drew on version {}.", self.version))
    }

    // ---- what you say ----------------------------------------------------------------------

    fn send(&mut self, finish: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let text = self.input.read(cx).value().trim().to_string();
        let marks = self.marks.get(&self.version).cloned().unwrap_or_default();
        let id = self.preview.id.clone();
        let from = self.preview.from.clone();
        self.busy = true;
        let mut said = Vec::new();
        let mut failed = None;
        if !text.is_empty() || !marks.is_empty() {
            match self
                .vault
                .preview_feedback(&id, Some(self.version), &text, &marks)
            {
                Ok(_) => {
                    self.marks.remove(&self.version);
                    self.input.update(cx, |i, cx| i.set_value("", window, cx));
                    said.push(if self.listening {
                        format!("Sent to {from}. It's listening, so it has it now.")
                    } else {
                        format!("Sent to {from}. It reads it at its next start.")
                    });
                }
                Err(e) => failed = Some(e.to_string()),
            }
        } else if !finish {
            failed = Some("Write something, or draw on it, first.".into());
        }
        if finish && failed.is_none() {
            // The version on screen is the one that looks right.
            match self.vault.finish_preview(&id, Some(self.version)) {
                Ok(_) => said = vec![format!("Finished. {from} is told it looks right.")],
                Err(e) => failed = Some(e.to_string()),
            }
        }
        self.busy = false;
        self.read_again();
        if let Some(e) = failed {
            cx.emit(PreviewEvent::Said(e));
        } else if let Some(s) = said.pop() {
            cx.emit(PreviewEvent::Said(s));
        }
        cx.emit(PreviewEvent::Changed);
        cx.notify();
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        match self
            .vault
            .keep_preview(&self.preview.id, Some(self.version))
        {
            Ok(_) => {
                let place = if self.project_title.is_empty() {
                    "Saved".to_string()
                } else {
                    format!("Saved, as a picture of {}", self.project_title)
                };
                cx.emit(PreviewEvent::Said(format!(
                    "Version {} is kept in {place}.",
                    self.version
                )));
            }
            Err(e) => cx.emit(PreviewEvent::Said(e.to_string())),
        }
        self.read_again();
        cx.emit(PreviewEvent::Changed);
        cx.notify();
    }

    fn pick(&mut self, n: u32, cx: &mut Context<Self>) {
        self.draft = None;
        match self.compare {
            Some((l, r)) if n != l && n != r => {
                self.compare = Some(if n < r { (n, r) } else { (l, n) });
            }
            Some(_) => {}
            None => self.version = n,
        }
        cx.notify();
    }

    fn toggle_compare(&mut self, cx: &mut Context<Self>) {
        self.draft = None;
        self.compare = match self.compare {
            Some(_) => None,
            None => {
                let ns: Vec<u32> = self.preview.versions.iter().map(|v| v.n).collect();
                let at = ns.iter().position(|n| *n == self.version).unwrap_or(0);
                let (l, r) = if at > 0 {
                    (ns[at - 1], ns[at])
                } else {
                    (ns[0], ns.get(1).copied().unwrap_or(ns[0]))
                };
                self.split = 0.5;
                Some((l, r))
            }
        };
        cx.notify();
    }

    fn slide_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if let Some(b) = self.pair.get() {
            let w = f32::from(b.size.width).max(1.0);
            self.split = (f32::from(x - b.origin.x) / w).clamp(0.0, 1.0);
            cx.notify();
        }
    }

    // ---- drawing -----------------------------------------------------------------------

    /// The width the picture gets so all of it fits in the room beside the panel.
    fn fit_width(&self, n: u32) -> f32 {
        let (iw, ih) = self.sizes.get(&n).copied().unwrap_or((4, 3));
        let (rw, rh) = self.room.get().map_or((900.0, 600.0), |b| {
            (f32::from(b.size.width), f32::from(b.size.height))
        });
        // Room for the tools under it.
        let rh = (rh - 64.0).max(80.0);
        rw.min(rh * iw.max(1) as f32 / ih.max(1) as f32)
            .min(iw as f32 * 4.0)
            .max(40.0)
    }

    fn render_stage(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(path) = self.path_of(self.version) else {
            return div().into_any_element();
        };
        let size = self.sizes.get(&self.version).copied().unwrap_or((4, 3));
        let mut shown = self.marks.get(&self.version).cloned().unwrap_or_default();
        if let Some(d) = &self.draft {
            shown.push(d.clone());
        }
        let stage = MarkupStage::new(self.pal, path, size, shown, self.stage.clone())
            .on_down(cx.listener(|this, p: &(f32, f32), _, cx| this.down(*p, cx)))
            .on_drag(cx.listener(|this, p: &(f32, f32), _, cx| this.drag(*p, cx)))
            .on_up(cx.listener(|this, p: &(f32, f32), _, cx| this.up(*p, cx)));
        div()
            .w(px(self.fit_width(self.version)))
            .child(stage)
            .into_any_element()
    }

    fn render_pair(&self, l: u32, r: u32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (Some(left), Some(right)) = (self.path_of(l), self.path_of(r)) else {
            return div().into_any_element();
        };
        let pal = self.pal;
        let (iw, ih) = self.sizes.get(&r).copied().unwrap_or((4, 3));
        let w = self.fit_width(r);
        let h = w * ih.max(1) as f32 / iw.max(1) as f32;
        let at = w * self.split;
        let cell = self.pair.clone();
        let tag = |text: String, left_side: bool| {
            float_panel(pal, window)
                .absolute()
                .top(px(12.0))
                .when(left_side, |el| el.left(px(12.0)))
                .when(!left_side, |el| el.right(px(12.0)))
                .px(theme::s8())
                .py(px(3.0))
                .text_token(theme::SMALL_MEDIUM)
                .text_color(pal.text)
                .child(text)
        };
        div()
            .id("preview-pair")
            .relative()
            .w(px(w))
            .h(px(h))
            .rounded(theme::r_card())
            .overflow_hidden()
            .cursor_ew_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.sliding = true;
                    this.slide_to(ev.position.x, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                if this.sliding && ev.dragging() {
                    this.slide_to(ev.position.x, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.sliding = false;
                    cx.notify();
                }),
            )
            .child(
                img(right)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .object_fit(ObjectFit::Fill),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    .w(px(at))
                    .overflow_hidden()
                    .child(
                        img(left)
                            .absolute()
                            .top_0()
                            .left_0()
                            .w(px(w))
                            .h(px(h))
                            .object_fit(ObjectFit::Fill),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(at - 1.0))
                    .w(px(2.0))
                    .h_full()
                    .bg(gpui::white()),
            )
            .child(
                div()
                    .absolute()
                    .top(px(h / 2.0 - 16.0))
                    .left(px(at - 16.0))
                    .size(px(32.0))
                    .rounded_full()
                    .bg(gpui::white())
                    .shadow(vec![gpui::BoxShadow {
                        color: Hsla::black().opacity(0.35),
                        offset: gpui::point(px(0.0), px(2.0)),
                        blur_radius: px(8.0),
                        spread_radius: px(0.0),
                    }])
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path(assets::CHEVRON_LEFT)
                            .size(px(12.0))
                            .text_color(gpui::black()),
                    )
                    .child(
                        svg()
                            .path(assets::CHEVRON_RIGHT)
                            .size(px(12.0))
                            .text_color(gpui::black()),
                    ),
            )
            .child(tag(format!("Version {l}"), true))
            .child(tag(format!("Version {r}"), false))
            .child(
                canvas(
                    move |b, _, _| {
                        cell.set(Some(b));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .into_any_element()
    }

    fn render_tools(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        let has_marks = self.marks.get(&self.version).is_some_and(|m| !m.is_empty());
        float_panel(pal, window)
            .id("preview-tools")
            .occlude()
            .p(theme::r(5.0))
            .flex()
            .items_center()
            .gap(theme::r(3.0))
            .children(TOOLS.iter().enumerate().map(|(i, (_, name, icon))| {
                let on = self.tool == i;
                let name = *name;
                div()
                    .id(SharedString::from(format!("preview-tool-{name}")))
                    .size(theme::ctl_height())
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme::r_ctl())
                    .cursor_pointer()
                    .bg(if on {
                        pal.accent.opacity(0.18)
                    } else {
                        pal.surface_hi.opacity(0.0)
                    })
                    .hover(|s| s.bg(pal.surface_hi))
                    .child(
                        svg()
                            .path(*icon)
                            .size(theme::icon_small())
                            .text_color(if on { pal.text } else { pal.muted }),
                    )
                    .tooltip(move |_, cx| crate::components::tooltip_view(name, None, pal, cx))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tool = i;
                        cx.notify();
                    }))
            }))
            .child(
                div()
                    .w(theme::hairline(window))
                    .h(theme::r(20.0))
                    .mx(theme::r(5.0))
                    .bg(pal.line_strong),
            )
            .child(
                Button::new("preview-undo", "Undo", pal)
                    .kind(ButtonKind::Quiet)
                    .on_click_opt(has_marks.then(|| -> crate::components::ClickHandler {
                        Box::new(cx.listener(|this, _, _, cx| {
                            if let Some(m) = this.marks.get_mut(&this.version) {
                                m.pop();
                            }
                            cx.notify();
                        }))
                    })),
            )
            .into_any_element()
    }

    fn who_said(&self, m: &Message) -> String {
        let who = if m.from == YOU {
            "You".to_string()
        } else {
            m.from.clone()
        };
        match (m.version, m.from == YOU) {
            (Some(v), true) => format!("{who}, on version {v}"),
            (Some(v), false) if self.said_version_first(m, v) => format!("{who}, with version {v}"),
            _ => who,
        }
    }

    /// This message brought version `v`, rather than talking about it later.
    fn said_version_first(&self, m: &Message, v: u32) -> bool {
        self.preview.version(v).is_some_and(|x| x.message == m.id)
    }

    fn render_panel(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        let p = &self.preview;
        let place = if self.project_title.is_empty() {
            String::new()
        } else {
            format!(" for {}", self.project_title)
        };
        let hears = if self.listening {
            "It's listening, so it hears you now."
        } else {
            "It isn't listening now; it reads what you send at its next start."
        };
        let finished = p.finished.is_some_and(|f| f >= self.version);
        let mut versions = div().flex().flex_wrap().gap(theme::s8());
        for v in &p.versions {
            let n = v.n;
            let on = match self.compare {
                Some((l, r)) => n == l || n == r,
                None => n == self.version,
            };
            versions = versions.child(
                div()
                    .id(SharedString::from(format!("preview-version-{n}")))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(theme::s4())
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.pick(n, cx)))
                    .child(
                        div()
                            .w(theme::r(78.0))
                            .h(theme::r(52.0))
                            .rounded(theme::r_row())
                            .overflow_hidden()
                            .when(on, |el| el.border_2().border_color(pal.text))
                            .when(!on, |el| el.opacity(0.75))
                            .child(img(v.path.clone()).size_full().object_fit(ObjectFit::Cover)),
                    )
                    .child(
                        div()
                            .text_token(theme::SMALL)
                            .text_color(if on { pal.text } else { pal.muted })
                            .child(n.to_string()),
                    ),
            );
        }
        let compare_label = match self.compare {
            Some(_) => "Stop comparing".to_string(),
            None => {
                let ns: Vec<u32> = p.versions.iter().map(|v| v.n).collect();
                let at = ns.iter().position(|n| *n == self.version).unwrap_or(0);
                if at > 0 {
                    format!("Compare {} and {}", ns[at - 1], ns[at])
                } else {
                    format!(
                        "Compare {} and {}",
                        ns[0],
                        ns.get(1).copied().unwrap_or(ns[0])
                    )
                }
            }
        };
        let mut actions = div().flex().items_center().gap(theme::s8());
        if p.versions.len() > 1 {
            actions = actions.child(
                Button::new("preview-compare", compare_label, pal)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_compare(cx))),
            );
        }
        actions = actions.child(match &p.kept {
            Some(_) => div()
                .text_token(theme::SMALL)
                .text_color(pal.muted)
                .child("Kept in Saved")
                .into_any_element(),
            None => Button::new("preview-keep", "Keep as reference", pal)
                .kind(ButtonKind::Quiet)
                .tooltip("Make this version a saved picture of the project", None)
                .on_click(cx.listener(|this, _, _, cx| this.keep(cx)))
                .into_any_element(),
        });

        let mut talk = div().flex().flex_col().gap(theme::s12());
        for m in &self.said {
            talk = talk.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_token(theme::SMALL)
                            .text_color(pal.muted)
                            .child(self.who_said(m)),
                    )
                    .child(
                        div()
                            .text_token(theme::BODY)
                            .text_color(pal.text)
                            .child(SharedString::from(m.text.clone())),
                    ),
            );
        }

        let mut foot = div().flex().flex_col().gap(theme::s8()).child(
            div()
                .rounded(theme::r_row())
                .bg(pal.well)
                .border(theme::hairline(window))
                .border_color(pal.line)
                .px(theme::r(11.0))
                .py(theme::r(9.0))
                .min_h(theme::r(76.0))
                .child(
                    Input::new(&self.input)
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .p_0()
                        .text_token(theme::BODY),
                ),
        );
        if let Some(words) = self.marks_words() {
            foot = foot.child(
                div()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(words),
            );
        }
        let mut buttons = div().flex().items_center().gap(theme::s8()).child(
            Button::new("preview-send", "Send", pal)
                .kind(ButtonKind::Main)
                .on_click(cx.listener(|this, _, window, cx| this.send(false, window, cx))),
        );
        buttons = buttons.child(if finished {
            div()
                .text_token(theme::SMALL)
                .text_color(pal.muted)
                .child("Finished")
                .into_any_element()
        } else {
            Button::new("preview-right", "Looks right", pal)
                .tooltip("Mark it finished and tell the agent", None)
                .on_click(cx.listener(|this, _, window, cx| this.send(true, window, cx)))
                .into_any_element()
        });
        foot = foot.child(buttons);

        div()
            .id("preview-panel")
            .w(theme::r(theme::VIEWER_PANEL_PX))
            .flex_shrink_0()
            .h_full()
            .py(theme::s16())
            .mr(theme::s16())
            .child(
                div()
                    .id("preview-panel-inner")
                    .size_full()
                    .rounded(theme::r_card())
                    .bg(pal.surface)
                    .border(theme::hairline(window))
                    .border_color(pal.line)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .p(theme::s20())
                    .flex()
                    .flex_col()
                    .gap(theme::r(14.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(theme::s4())
                            .child(
                                div()
                                    .text_token(theme::LEAD_STRONG)
                                    .text_color(pal.text)
                                    .child(SharedString::from(p.title.clone())),
                            )
                            .child(
                                div()
                                    .text_token(theme::BODY)
                                    .text_color(pal.muted)
                                    .child(format!("{} made this{place}. {hears}", p.from)),
                            ),
                    )
                    .child(versions)
                    .child(actions)
                    .child(div().h(theme::hairline(window)).bg(pal.line))
                    .child(
                        div()
                            .id("preview-talk")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.talk_scroll)
                            .child(talk),
                    )
                    .child(foot),
            )
            .into_any_element()
    }
}

impl Render for PreviewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = self.pal;
        let room = self.room.clone();
        let picture = match self.compare {
            Some((l, r)) => self.render_pair(l, r, window, cx),
            None => self.render_stage(cx),
        };
        let tools = self
            .compare
            .is_none()
            .then(|| self.render_tools(window, cx));
        div()
            .id("preview-view")
            .track_focus(&self.focus)
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .bg(pal.shell.opacity(0.96))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.sliding {
                        this.sliding = false;
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .p(theme::s32())
                    .child(
                        div()
                            .size_full()
                            .relative()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(theme::s16())
                            .child(
                                canvas(
                                    move |b, window, _| {
                                        if room.get().map(|o| o.size) != Some(b.size) {
                                            window.on_next_frame(|w, _| w.refresh());
                                        }
                                        room.set(Some(b));
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .size_full(),
                            )
                            .child(picture)
                            .children(tools),
                    )
                    .child(
                        div().absolute().top(theme::s16()).left(theme::s16()).child(
                            Button::new("preview-close", "Close", pal)
                                .kind(ButtonKind::Quiet)
                                .icon(assets::CLOSE)
                                .tooltip("Close", Some("Esc"))
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Close))),
                        ),
                    ),
            )
            .child(self.render_panel(window, cx))
    }
}
