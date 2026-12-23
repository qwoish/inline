//! When a note comes back to you: two quick ones, a month to pick a day from, and a time.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Div, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};
use gpui_component::input::InputState;

use crate::components::{
    Button, ButtonKind, float_panel, icon_button, motion, plain_input, raised,
};
use crate::notes_model::Month;
use crate::theme::{self, Palette, TextStyled};

/// What was pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemindPick {
    /// One of the quick ones: a day and a time.
    At(String),
    /// The month before, or the one after.
    Month(i32),
    Day(String),
    /// The day and time shown.
    Set,
}

type Handler = Rc<dyn Fn(&RemindPick, &mut Window, &mut App) + 'static>;

/// Design px. The panel, and one day's height.
const WIDE_PX: f32 = 300.0;
const DAY_PX: f32 = 34.0;

#[derive(IntoElement)]
pub struct RemindPanel {
    pub palette: Palette,
    pub month: Month,
    /// `YYYY-MM-DD`: today, and the day picked.
    pub today: String,
    pub picked: String,
    /// What the quick ones say, and the day and time each is.
    pub quick: Vec<(String, String)>,
    pub time: Entity<InputState>,
    pub on_pick: Handler,
}

impl RemindPanel {
    fn day(&self, day: u32, window: &mut Window, cx: &mut App) -> AnyElement {
        let pal = self.palette;
        let date = self.month.date(day);
        let past = date < self.today;
        let on = date == self.picked;
        let id = ElementId::Name(format!("remind-day-{day}").into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let pick = self.on_pick.clone();
        let cell = cell()
            .id(id)
            .relative()
            .rounded(theme::r_ctl())
            .child(SharedString::from(day.to_string()));
        if past {
            return cell.text_color(pal.muted.opacity(0.55)).into_any_element();
        }
        let cell = cell
            .cursor_pointer()
            .text_color(pal.text)
            .on_hover(on_hover)
            .on_click(move |_, w, cx| pick(&RemindPick::Day(date.clone()), w, cx));
        if on {
            raised(cell, pal, window).into_any_element()
        } else {
            cell.bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
                .into_any_element()
        }
    }
}

fn cell() -> Div {
    div()
        .flex_1()
        .h(theme::r(DAY_PX))
        .flex()
        .items_center()
        .justify_center()
        .text_token(theme::SMALL)
}

impl RenderOnce for RemindPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let quick: Vec<AnyElement> = self
            .quick
            .iter()
            .enumerate()
            .map(|(i, (says, at))| {
                let id = ElementId::Name(format!("remind-quick-{i}").into());
                let (h, on_hover) = motion::hover(id.clone(), window, cx);
                let (pick, at) = (self.on_pick.clone(), at.clone());
                div()
                    .id(id)
                    .h(theme::menu_row_height())
                    .px(theme::s8())
                    .rounded(theme::r_ctl())
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
                    .text_token(theme::SMALL)
                    .text_color(pal.text)
                    .on_hover(on_hover)
                    .on_click(move |_, w, cx| pick(&RemindPick::At(at.clone()), w, cx))
                    .child(SharedString::from(says.clone()))
                    .into_any_element()
            })
            .collect();
        let step = |id: &'static str, icon: &'static str, by: i32, w: &mut Window, cx: &mut App| {
            let pick = self.on_pick.clone();
            icon_button(id, icon, pal, w, cx)
                .on_click(move |_, w, cx| pick(&RemindPick::Month(by), w, cx))
        };
        // Nothing before this month can be picked, so there's no way back past it.
        let before = (self.month.date(1) > self.today)
            .then(|| step("remind-before", crate::assets::CHEVRON_LEFT, -1, window, cx));
        let after = step("remind-after", crate::assets::CHEVRON_RIGHT, 1, window, cx);
        let head = div()
            .h(theme::menu_row_height())
            .pl(theme::s8())
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_token(theme::SMALL_MEDIUM)
                    .text_color(pal.text)
                    .child(SharedString::from(self.month.name())),
            )
            .child(div().flex().items_center().children(before).child(after));
        let names = div().flex().children(
            ["M", "T", "W", "T", "F", "S", "S"].map(|d| cell().text_color(pal.muted).child(d)),
        );
        let cells: Vec<Option<u32>> = std::iter::repeat_n(None, self.month.lead())
            .chain((1..=self.month.days()).map(Some))
            .collect();
        let weeks: Vec<Div> = cells
            .chunks(7)
            .map(|week| {
                div()
                    .flex()
                    .children((0..7).map(|i| match week.get(i).copied().flatten() {
                        Some(d) => self.day(d, window, cx),
                        None => cell().into_any_element(),
                    }))
            })
            .collect();
        let set = self.on_pick.clone();
        let foot = div()
            .mt(theme::s8())
            .flex()
            .items_center()
            .gap(theme::s8())
            .child(
                div()
                    .flex_1()
                    .px(theme::ctl_pad_x())
                    .py(theme::input_pad_y())
                    .rounded(theme::r_ctl())
                    .bg(pal.well)
                    .border(theme::hairline(window))
                    .border_color(pal.line_strong)
                    .child(plain_input(&self.time, theme::SMALL)),
            )
            .child(
                Button::new("remind-set", "Remind me", pal)
                    .kind(ButtonKind::Main)
                    .on_click(move |_, w, cx| set(&RemindPick::Set, w, cx)),
            );
        float_panel(pal, window)
            .id("remind-panel")
            .w(theme::r(WIDE_PX))
            .p(theme::s12())
            .flex()
            .flex_col()
            .on_click(|_, _, cx| cx.stop_propagation())
            .when(!quick.is_empty(), |el| {
                el.children(quick).child(
                    div()
                        .flex_shrink_0()
                        .my(theme::s4())
                        .h(theme::hairline(window))
                        .bg(pal.line),
                )
            })
            .child(head)
            .child(names)
            .children(weeks)
            .child(foot)
    }
}
