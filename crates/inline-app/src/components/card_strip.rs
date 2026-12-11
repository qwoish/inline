//! Profile card strip.
//!
//! Which card is active comes from the cursor's place in the strip, split into fixed equal
//! zones (one per slot), never from the card under the cursor, so cards moving under a still
//! mouse can't hand the hover to a neighbour and the gaps never snap the strip back. Inside
//! each card the lead and peek columns have fixed widths; the card only reveals or clips them.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ElementId, FontWeight, InteractiveElement, IntoElement, MouseMoveEvent,
    ParentElement, Pixels, RenderOnce, SharedString, StatefulInteractiveElement, Styled, TextRun,
    Window, canvas, div, font, linear_color_stop, linear_gradient, prelude::FluentBuilder,
};

use crate::components::{StrHandler, focus_ring, motion};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone)]
pub struct CardEntry {
    pub name: String,
    pub title: String,
    /// `UI / ` for a child profile.
    pub parent_prefix: Option<String>,
    pub when: String,
    /// The profile's first rules (up to three).
    pub peek: Vec<String>,
    /// Shown in the peek when the profile has no rules.
    pub empty_peek: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct SlotLook {
    weight: f32,
    peek: f32,
    tuck: f32,
    lift: f32,
}

fn target_look(slot: usize, active: Option<usize>) -> SlotLook {
    match active {
        None => SlotLook {
            weight: 1.0,
            peek: 0.0,
            tuck: 0.0,
            lift: 0.0,
        },
        Some(a) if a == slot => SlotLook {
            weight: theme::CARD_ACTIVE_SHARE,
            peek: 1.0,
            tuck: 0.0,
            lift: 1.0,
        },
        Some(_) => SlotLook {
            weight: theme::CARD_TUCKED_SHARE,
            peek: 0.0,
            tuck: 1.0,
            lift: 0.0,
        },
    }
}

/// Per-strip state that lives across frames.
struct StripState {
    hover_slot: Option<usize>,
    active: Option<usize>,
    from: Vec<SlotLook>,
    changed: Option<Instant>,
    leave_gen: u64,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl StripState {
    fn new(slots: usize) -> Self {
        Self {
            hover_slot: None,
            active: None,
            from: (0..slots).map(|i| target_look(i, None)).collect(),
            changed: None,
            leave_gen: 0,
            bounds: Rc::new(Cell::new(None)),
        }
    }

    fn look(&self, slot: usize, card: Duration) -> SlotLook {
        let to = target_look(slot, self.active);
        let (Some(changed), Some(from)) = (self.changed, self.from.get(slot).copied()) else {
            return to;
        };
        if card.is_zero() {
            return to;
        }
        let el = changed.elapsed().as_secs_f32();
        let e = theme::ease(el / card.as_secs_f32());
        // The peek waits a moment before fading in, and leaves quickly.
        let peek_t = if to.peek > from.peek {
            (el - theme::T_PEEK_DELAY_MS as f32 / 1000.0) / 0.2
        } else {
            el / 0.15
        };
        SlotLook {
            weight: theme::lerp(from.weight, to.weight, e),
            peek: theme::lerp(from.peek, to.peek, theme::ease(peek_t.max(0.0))),
            tuck: theme::lerp(from.tuck, to.tuck, e),
            lift: theme::lerp(from.lift, to.lift, e),
        }
    }

    fn running(&self, card: Duration) -> bool {
        self.changed
            .is_some_and(|c| !card.is_zero() && c.elapsed() < card.max(Duration::from_millis(320)))
    }

    fn retarget(&mut self, active: Option<usize>, slots: usize, card: Duration) {
        if self.from.len() != slots {
            *self = Self {
                bounds: self.bounds.clone(),
                ..Self::new(slots)
            };
        }
        if self.active == active {
            return;
        }
        self.from = (0..slots).map(|i| self.look(i, card)).collect();
        self.active = active;
        self.changed = Some(Instant::now());
    }
}

/// One row of profile cards. Rows with fewer cards than `slots` keep empty slots so every card
/// matches the rows above it.
#[derive(IntoElement)]
pub struct CardStrip {
    id: SharedString,
    palette: Palette,
    cards: Vec<CardEntry>,
    slots: usize,
    focused: Option<usize>,
    /// Widened without a focus ring (a launch flag for screenshots).
    pinned: Option<usize>,
    on_open: Option<StrHandler>,
}

impl CardStrip {
    pub fn new(
        id: impl Into<SharedString>,
        palette: Palette,
        cards: Vec<CardEntry>,
        slots: usize,
    ) -> Self {
        Self {
            id: id.into(),
            palette,
            cards,
            slots: slots.max(1),
            focused: None,
            pinned: None,
            on_open: None,
        }
    }

    /// Keyboard focus, as an index into this row's cards.
    pub fn pinned(mut self, pinned: Option<usize>) -> Self {
        self.pinned = pinned;
        self
    }

    pub fn focused(mut self, focused: Option<usize>) -> Self {
        self.focused = focused;
        self
    }

    pub fn on_open(mut self, f: Option<StrHandler>) -> Self {
        self.on_open = f;
        self
    }
}

impl RenderOnce for CardStrip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let slots = self.slots;
        let card_dur = motion::duration(theme::T_CARD_MS, cx);
        let state = window.use_keyed_state(ElementId::Name(self.id.clone()), cx, |_, _| {
            StripState::new(slots)
        });

        // Hover wins over keyboard focus; an empty slot activates nothing.
        let hovered = state.read(cx).hover_slot;
        let wanted = hovered
            .or(self.focused)
            .or(self.pinned)
            .filter(|&s| s < self.cards.len());
        state.update(cx, |s, _| s.retarget(wanted, slots, card_dur));
        let st = state.read(cx);
        if st.running(card_dur) {
            window.request_animation_frame();
        }
        let looks: Vec<SlotLook> = (0..slots).map(|i| st.look(i, card_dur)).collect();
        let bounds_cell = st.bounds.clone();

        // Each card's current width, for the name fade.
        let strip_w = bounds_cell
            .get()
            .map(|b| f32::from(b.size.width))
            .unwrap_or(0.0);
        let gap = f32::from(theme::to_pixels(window, theme::card_gap_px()));
        let total_w: f32 = looks.iter().map(|l| l.weight).sum::<f32>().max(0.001);
        let free = (strip_w - gap * (slots.saturating_sub(1)) as f32).max(0.0);
        let pad = f32::from(theme::to_pixels(window, 20.0));
        let name_size = theme::to_pixels(window, theme::LARGE.size_px);

        let line = theme::hairline(window);
        let mut strip = div()
            .id(ElementId::Name(self.id.clone()))
            .relative()
            .w_full()
            .h(theme::card_strip_height())
            .flex()
            .gap(theme::card_gap());

        for (slot, &look) in looks.iter().enumerate().take(slots) {
            let Some(card) = self.cards.get(slot) else {
                let mut spacer = div().h_full().min_w_0().flex_basis(gpui::relative(0.));
                spacer.style().flex_grow = Some(look.weight);
                strip = strip.child(spacer);
                continue;
            };

            let card_w = free * look.weight / total_w;
            let full_name = match &card.parent_prefix {
                Some(p) => format!("{p}{}", card.title),
                None => card.title.clone(),
            };
            let name_w = f32::from(
                window
                    .text_system()
                    .shape_line(
                        SharedString::from(full_name),
                        name_size,
                        &[TextRun {
                            len: card.parent_prefix.as_ref().map_or(0, |p| p.len())
                                + card.title.len(),
                            font: gpui::Font {
                                weight: FontWeight::SEMIBOLD,
                                ..font(theme::SANS)
                            },
                            color: pal.text,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        None,
                    )
                    .width,
            );
            // The name fades at the card edge only when it doesn't fit.
            let overflow = name_w - (card_w - 2.0 * pad);
            let fade = if strip_w <= 0.0 {
                0.0
            } else {
                (overflow / 16.0 + 0.5).clamp(0.0, 1.0)
            };

            let bg = theme::mix(pal.surface, pal.lift, look.lift);
            let is_focused = self.focused == Some(slot);
            let target = card.name.clone();
            let on_open = self.on_open.clone();

            let name = div()
                .whitespace_nowrap()
                .text_token(theme::LARGE)
                .text_color(pal.text)
                .flex()
                .when_some(card.parent_prefix.clone(), |el, p| {
                    el.child(div().text_color(pal.muted).child(p))
                })
                .child(SharedString::from(card.title.clone()));

            let lead = div()
                .w(theme::card_lead_width())
                .flex_shrink_0()
                .h_full()
                .flex()
                .flex_col()
                .justify_between()
                .child(name)
                .child(
                    div()
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .line_clamp(3)
                        .opacity(1.0 - look.tuck)
                        .child(SharedString::from(card.when.clone())),
                );

            let mut peek = div()
                .w(theme::card_peek_width())
                .flex_shrink_0()
                .h_full()
                .flex()
                .flex_col()
                .justify_end()
                .opacity(look.peek);
            if card.peek.is_empty() {
                peek = peek.child(
                    div()
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .child(SharedString::from(card.empty_peek.clone())),
                );
            } else {
                for (i, rule) in card.peek.iter().enumerate() {
                    peek = peek.child(
                        div()
                            .py(theme::card_peek_item_pad())
                            .when(i > 0, |el| el.border_t(line).border_color(pal.line))
                            .text_token(theme::SMALL)
                            .text_color(pal.text)
                            .child(SharedString::from(clamp_lines(
                                window,
                                rule,
                                theme::card_peek_width(),
                                2,
                            ))),
                    );
                }
            }

            let fade_el = div()
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .w(theme::card_fade_width())
                .rounded_r(theme::r_card())
                .bg(linear_gradient(
                    90.0,
                    linear_color_stop(bg.opacity(0.0), 0.0),
                    linear_color_stop(bg, 1.0),
                ))
                .opacity(fade);

            let card_el = div()
                .id(ElementId::NamedInteger(
                    SharedString::from(format!("{}-card", self.id)),
                    slot as u64,
                ))
                .relative()
                .size_full()
                .p(theme::card_pad())
                .rounded(theme::r_card())
                .bg(bg)
                .border(line)
                .border_color(pal.edge)
                .shadow(pal.shadow_lift(window, look.lift))
                .overflow_hidden()
                .flex()
                .flex_row()
                .gap(theme::card_col_gap())
                .cursor_pointer()
                .when_some(on_open, |el, cb| {
                    el.on_click(move |_, window, cx| cb(&target, window, cx))
                })
                .child(lead)
                .child(peek)
                .child(fade_el);
            // The ring sits outside the card, so the card's own clipping can't cut it.
            let mut wrapped = div()
                .relative()
                .h_full()
                .min_w_0()
                .flex_basis(gpui::relative(0.))
                .child(card_el)
                .when(is_focused, |el| el.child(focus_ring(pal, theme::r_card())));
            wrapped.style().flex_grow = Some(look.weight);
            strip = strip.child(wrapped);
        }

        // Records the strip's bounds so mouse positions map to zones.
        let recorder = {
            let cell = bounds_cell.clone();
            canvas(move |b, _, _| cell.set(Some(b)), |_, _, _, _| {})
                .absolute()
                .inset_0()
        };

        let move_state = state.clone();
        let move_bounds = bounds_cell.clone();
        let hover_state = state.clone();
        strip
            .child(recorder)
            .on_mouse_move(move |ev: &MouseMoveEvent, _, cx| {
                let Some(b) = move_bounds.get() else {
                    return;
                };
                let w = f32::from(b.size.width).max(1.0);
                let x = f32::from(ev.position.x - b.origin.x);
                let zone = ((x / w) * slots as f32)
                    .floor()
                    .clamp(0.0, (slots - 1) as f32) as usize;
                move_state.update(cx, |s, cx| {
                    s.leave_gen += 1;
                    if s.hover_slot != Some(zone) {
                        s.hover_slot = Some(zone);
                        cx.notify();
                    }
                });
            })
            .on_hover(move |hovered, _, cx| {
                if *hovered {
                    return;
                }
                let st = hover_state.clone();
                let gen_now = st.update(cx, |s, _| {
                    s.leave_gen += 1;
                    s.leave_gen
                });
                cx.spawn(async move |cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(theme::CARD_LEAVE_MS))
                        .await;
                    let _ = st.update(cx, |s, cx| {
                        if s.leave_gen == gen_now && s.hover_slot.is_some() {
                            s.hover_slot = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
            })
    }
}

/// Cuts `text` at a word so it fits `max_lines` lines of `small` text at `width`, ending in
/// an ellipsis. (gpui's own line clamp clips the last line without one.)
fn clamp_lines(window: &Window, text: &str, width: gpui::Rems, max_lines: usize) -> String {
    let size = theme::SMALL.size().to_pixels(window.rem_size());
    let wrap = width.to_pixels(window.rem_size());
    let rows = |t: &str| -> usize {
        let run = TextRun {
            len: t.len(),
            font: font(theme::SANS),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_text(
                SharedString::from(t.to_string()),
                size,
                &[run],
                Some(wrap),
                None,
            )
            .map(|lines| lines.iter().map(|l| l.wrap_boundaries().len() + 1).sum())
            .unwrap_or(1)
    };
    if rows(text) <= max_lines {
        return text.to_string();
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let (mut lo, mut hi) = (0usize, words.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate = format!("{}\u{2026}", words[..mid].join(" "));
        if rows(&candidate) <= max_lines {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    format!("{}\u{2026}", words[..lo].join(" "))
}
