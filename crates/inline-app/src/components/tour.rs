//! The first-start tour's parts: marks that say where things are on screen,
//! the shade that dims everything but one part, and the card that explains it.

use std::cell::{Cell, RefCell};

use gpui::{
    AnyElement, App, Bounds, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder,
    svg,
};

use crate::assets;
use crate::theme::{self, Palette, TextStyled};

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static MARKS: RefCell<Vec<(&'static str, Bounds<Pixels>)>> = const { RefCell::new(Vec::new()) };
}

/// Whether the tour is showing, so marks measure only then.
pub fn set_running(on: bool) {
    ON.with(|c| c.set(on));
}

pub fn running() -> bool {
    ON.with(Cell::get)
}

/// Put inside a `relative` element: while the tour runs, it notes where that element is on
/// screen under `key`. Several marks with one key make one area.
pub fn mark(key: &'static str) -> AnyElement {
    if !running() {
        return div().absolute().into_any_element();
    }
    canvas(
        move |bounds, _, _| MARKS.with(|m| m.borrow_mut().push((key, bounds))),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// The area marked with `key` this frame, and every mark forgotten for the next one.
pub fn take(key: &str) -> Option<Bounds<Pixels>> {
    MARKS.with(|m| {
        let all = std::mem::take(&mut *m.borrow_mut());
        all.into_iter()
            .filter(|(k, _)| *k == key)
            .map(|(_, b)| b)
            .reduce(|a, b| a.union(&b))
    })
}

/// An area in design px: left, top, width, height.
pub type Area = (f32, f32, f32, f32);

/// Dims the whole window except `lit`, and takes every click so the app underneath waits.
pub fn shade(night: bool, lit: Option<Area>) -> AnyElement {
    let dark = gpui::black().opacity(if night {
        theme::TOUR_SHADE_NIGHT
    } else {
        theme::TOUR_SHADE_DAY
    });
    let base = div()
        .id("tour-shade")
        .absolute()
        .inset_0()
        .occlude()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
    let Some((x, y, w, h)) = lit else {
        return base.bg(dark).into_any_element();
    };
    let p = theme::TOUR_LIT_PAD_PX;
    let (x, y, w, h) = ((x - p).max(0.0), (y - p).max(0.0), w + 2.0 * p, h + 2.0 * p);
    let piece = || div().absolute().bg(dark);
    base.child(piece().left_0().right_0().top_0().h(theme::r(y)))
        .child(piece().left_0().right_0().top(theme::r(y + h)).bottom_0())
        .child(
            piece()
                .left_0()
                .w(theme::r(x))
                .top(theme::r(y))
                .h(theme::r(h)),
        )
        .child(
            piece()
                .left(theme::r(x + w))
                .right_0()
                .top(theme::r(y))
                .h(theme::r(h)),
        )
        .into_any_element()
}

/// The tour's card: which step, a title, a few lines, then whatever the step asks, then
/// its buttons.
#[derive(IntoElement)]
pub struct TourCard {
    palette: Palette,
    wide: bool,
    step: Option<SharedString>,
    title: SharedString,
    big_title: bool,
    lines: Vec<SharedString>,
    body: Vec<AnyElement>,
    note: Option<SharedString>,
    left: Vec<AnyElement>,
    right: Vec<AnyElement>,
}

impl TourCard {
    pub fn new(palette: Palette, title: impl Into<SharedString>) -> Self {
        Self {
            palette,
            wide: false,
            step: None,
            title: title.into(),
            big_title: false,
            lines: Vec::new(),
            body: Vec::new(),
            note: None,
            left: Vec::new(),
            right: Vec::new(),
        }
    }

    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }

    pub fn big_title(mut self) -> Self {
        self.big_title = true;
        self
    }

    pub fn step(mut self, n: usize, of: usize) -> Self {
        self.step = Some(format!("{n} of {of}").into());
        self
    }

    pub fn line(mut self, text: impl Into<SharedString>) -> Self {
        self.lines.push(text.into());
        self
    }

    pub fn body(mut self, el: impl IntoElement) -> Self {
        self.body.push(el.into_any_element());
        self
    }

    pub fn body_opt(mut self, el: Option<AnyElement>) -> Self {
        self.body.extend(el);
        self
    }

    /// A small grey line under the rest.
    pub fn note(mut self, text: impl Into<SharedString>) -> Self {
        self.note = Some(text.into());
        self
    }

    /// Buttons at the bottom left (Skip) and right (Back, Next).
    pub fn left(mut self, el: impl IntoElement) -> Self {
        self.left.push(el.into_any_element());
        self
    }

    pub fn right(mut self, el: impl IntoElement) -> Self {
        self.right.push(el.into_any_element());
        self
    }

    pub fn width_px(wide: bool) -> f32 {
        if wide {
            theme::TOUR_WIDE_PX
        } else {
            theme::TOUR_CARD_PX
        }
    }
}

impl RenderOnce for TourCard {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        div()
            .id("tour-card")
            .occlude()
            .w(theme::r(Self::width_px(self.wide)))
            .pt(theme::s20())
            .pb(theme::s16())
            .pl(theme::s24())
            .pr(theme::s24())
            .rounded(theme::r_card())
            .bg(pal.float)
            .border(theme::hairline(window))
            .border_color(pal.edge)
            .shadow(pal.shadow_float(window))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .when_some(self.step, |el, s| {
                el.child(
                    div()
                        .text_token(theme::SMALL_MEDIUM)
                        .text_color(pal.muted)
                        .child(s),
                )
            })
            .child(
                div()
                    .mt(theme::s4())
                    .text_token(if self.big_title {
                        theme::QUOTE
                    } else {
                        theme::LEAD_STRONG
                    })
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.text)
                    .child(self.title),
            )
            .children(self.lines.into_iter().map(|l| {
                div()
                    .mt(theme::s8())
                    .text_token(theme::BODY)
                    .text_color(pal.ink)
                    .child(l)
            }))
            .children(
                self.body
                    .into_iter()
                    .map(|b| div().mt(theme::s12()).child(b)),
            )
            .when_some(self.note, |el, n| {
                el.child(
                    div()
                        .mt(theme::s12())
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .child(n),
                )
            })
            .child(
                div()
                    .mt(theme::s20())
                    .flex()
                    .items_center()
                    .gap(theme::s8())
                    .children(self.left)
                    .child(div().flex_1())
                    .children(self.right),
            )
    }
}

/// One AI tool to tick in the connect step.
pub struct ToolChoice {
    pub name: SharedString,
    pub note: SharedString,
    pub on: bool,
}

type ToggleHandler = std::rc::Rc<dyn Fn(&usize, &mut Window, &mut App)>;

/// The connect step's list: each row a raised key when ticked, spaced apart inside a well.
#[derive(IntoElement)]
pub struct ToolChoices {
    palette: Palette,
    rows: Vec<ToolChoice>,
    on_toggle: Option<ToggleHandler>,
}

impl ToolChoices {
    pub fn new(palette: Palette, rows: Vec<ToolChoice>) -> Self {
        Self {
            palette,
            rows,
            on_toggle: None,
        }
    }

    pub fn on_toggle(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(std::rc::Rc::new(f));
        self
    }
}

impl RenderOnce for ToolChoices {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let mut list = div()
            .p(theme::r(5.0))
            .flex()
            .flex_col()
            .gap(theme::r(5.0))
            .rounded(theme::r_card())
            .bg(pal.well)
            .border(theme::hairline(window))
            .border_color(pal.line);
        for (i, row) in self.rows.into_iter().enumerate() {
            let (h, on_hover) =
                crate::components::motion::hover(("tour-tool-hover", i), window, cx);
            let tick = div()
                .flex_shrink_0()
                .size(theme::r(18.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .when(row.on, |el| el.bg(pal.text))
                .when(!row.on, |el| {
                    el.border(theme::hairline(window) * 1.5)
                        .border_color(pal.muted)
                })
                .when(row.on, |el| {
                    el.child(
                        svg()
                            .path(assets::CHECK)
                            .size(theme::r(12.0))
                            .text_color(pal.shell),
                    )
                });
            let toggle = self.on_toggle.clone();
            let el = div()
                .id(("tour-tool", i))
                .h(theme::ctl_height())
                .pl(theme::s12())
                .pr(theme::s12())
                .flex()
                .items_center()
                .gap(theme::s12())
                .rounded(theme::r_ctl())
                .border(theme::hairline(window))
                .border_color(pal.edge.opacity(0.0))
                .cursor_pointer()
                .on_hover(on_hover)
                .when(!row.on, |el| {
                    el.bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
                })
                .child(tick)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_token(theme::BODY_MEDIUM)
                        .text_color(pal.text)
                        .child(row.name),
                )
                .child(
                    div()
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .child(row.note),
                )
                .when_some(toggle, |el, f| {
                    el.on_click(move |_, window, cx| f(&i, window, cx))
                });
            let el = if row.on {
                crate::components::raised(el, pal, window)
            } else {
                el
            };
            list = list.child(el);
        }
        list
    }
}

/// Keys drawn as keys: Ctrl, Alt, Space.
pub fn keys(pal: Palette, names: &[&str], window: &Window) -> AnyElement {
    div()
        .flex()
        .gap(theme::s8())
        .children(names.iter().map(|k| {
            crate::components::raised(
                div()
                    .h(theme::ctl_height())
                    .min_w(theme::ctl_height())
                    .pl(theme::s12())
                    .pr(theme::s12())
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme::r_ctl())
                    .text_token(theme::SMALL_MEDIUM)
                    .text_color(pal.text)
                    .child(k.to_string()),
                pal,
                window,
            )
        }))
        .into_any_element()
}

/// A labelled row in the files step: a name, a grey line, then what it holds.
pub fn row(
    pal: Palette,
    first: bool,
    label: &str,
    desc: &str,
    holds: Vec<AnyElement>,
    window: &Window,
) -> AnyElement {
    div()
        .pt(if first { theme::s4() } else { theme::s12() })
        .pb(theme::s12())
        .when(!first, |el| {
            el.border_t(theme::hairline(window)).border_color(pal.line)
        })
        .child(
            div()
                .text_token(theme::BODY_MEDIUM)
                .text_color(pal.text)
                .child(label.to_string()),
        )
        .child(
            div()
                .text_token(theme::SMALL)
                .text_color(pal.muted)
                .child(desc.to_string()),
        )
        .child(
            div()
                .mt(theme::s8())
                .flex()
                .items_center()
                .gap(theme::s12())
                .children(holds),
        )
        .into_any_element()
}

/// A control with what belongs to it in a line under it.
pub fn under(control: AnyElement, line: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_start()
        .gap(theme::s8())
        .child(control)
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(theme::s12())
                .children(line),
        )
        .into_any_element()
}

/// A path as the files step shows it.
pub fn path(pal: Palette, text: String) -> AnyElement {
    div()
        .min_w_0()
        .flex_1()
        .text_token(theme::CODE)
        .text_color(pal.ink)
        .child(text)
        .into_any_element()
}

/// The end: what's on now (a tick) and what was left (a dash, greyer).
pub fn done_list(pal: Palette, items: Vec<(bool, String)>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(theme::s4())
        .children(items.into_iter().map(|(on, text)| {
            div()
                .flex()
                .gap(theme::s12())
                .child(
                    div()
                        .w(theme::r(14.0))
                        .flex_shrink_0()
                        .text_token(theme::BODY_STRONG)
                        .text_color(if on { pal.text } else { pal.muted })
                        .child(if on { "✓" } else { "–" }),
                )
                .child(
                    div()
                        .flex_1()
                        .text_token(theme::BODY)
                        .text_color(if on { pal.ink } else { pal.muted })
                        .child(text),
                )
        }))
        .into_any_element()
}

/// The change Inline will make, to read before saying yes.
pub fn change_text(pal: Palette, text: String, window: &Window) -> AnyElement {
    div()
        .id("tour-change")
        .max_h(theme::r(180.0))
        .overflow_y_scroll()
        .p(theme::s12())
        .rounded(theme::r_ctl())
        .bg(pal.well)
        .border(theme::hairline(window))
        .border_color(pal.line)
        .text_token(theme::CODE)
        .text_color(pal.ink)
        .child(text)
        .into_any_element()
}

/// What went wrong, under the list.
pub fn problem(pal: Palette, text: String) -> AnyElement {
    div()
        .text_token(theme::SMALL)
        .text_color(pal.danger)
        .child(text)
        .into_any_element()
}
