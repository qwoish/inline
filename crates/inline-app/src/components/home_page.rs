//! Home: the day, a box that keeps whatever you put in it, where you left
//! off, and your tools. Every thing keeps its own shape, so you pick it out without reading.

use gpui::{
    AnyElement, App, Entity, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window,
    div, prelude::FluentBuilder, svg,
};
use gpui_component::input::InputState;

use crate::assets;
use crate::components::things::grid;
use crate::theme::{self, Palette, TextStyled};

#[derive(IntoElement)]
pub struct HomePage {
    palette: Palette,
    day: SharedString,
    catch: Entity<InputState>,
    recent: Vec<AnyElement>,
    places: Vec<AnyElement>,
    tools: Vec<AnyElement>,
}

impl HomePage {
    pub fn new(palette: Palette, day: impl Into<SharedString>, catch: Entity<InputState>) -> Self {
        Self {
            palette,
            day: day.into(),
            catch,
            recent: Vec::new(),
            places: Vec::new(),
            tools: Vec::new(),
        }
    }

    /// The notes and saved things touched last, then the project and profile you were in.
    pub fn left_off(mut self, recent: Vec<AnyElement>, places: Vec<AnyElement>) -> Self {
        self.recent = recent;
        self.places = places;
        self
    }

    pub fn tools(mut self, tools: Vec<AnyElement>) -> Self {
        self.tools = tools;
        self
    }
}

impl RenderOnce for HomePage {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let width = (theme::layout_width(window) - 80.0).min(theme::HOME_MAX_PX);
        let gap = 16.0;
        let heading = |text: &'static str| {
            div()
                .pt(theme::s32())
                .pb(theme::s12())
                .text_token(theme::LEAD_STRONG)
                .text_color(pal.text)
                .child(text)
        };
        div()
            .w_full()
            .max_w(theme::r(theme::HOME_MAX_PX + 80.0))
            .mx_auto()
            .px(theme::r(40.0))
            .pt(theme::r(40.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .pb(theme::s20())
                    .text_token(theme::DISPLAY)
                    .text_color(pal.text)
                    .child(self.day),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(theme::go_input_height())
                    .px(theme::s16())
                    .flex()
                    .items_center()
                    .gap(theme::s12())
                    .rounded(theme::r_card())
                    .bg(pal.well)
                    .border(theme::hairline(window))
                    .border_color(pal.line_strong)
                    .child(
                        svg()
                            .path(assets::PLUS)
                            .size(theme::icon_size())
                            .text_color(pal.muted),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_token(theme::LEAD)
                            .text_color(pal.text)
                            .child(crate::components::plain_input(&self.catch, theme::LEAD)),
                    )
                    .child(crate::components::tour::mark("capture")),
            )
            .when(!self.recent.is_empty() || !self.places.is_empty(), |el| {
                el.child(heading("Where you left off"))
            })
            .when(!self.recent.is_empty(), |el| {
                el.child(grid(self.recent, 240.0, width, gap, true))
            })
            .when(!self.places.is_empty(), |el| {
                // As wide as the page: without it, a long line in a tile sized this box to
                // its words and squeezed every tile to a strip.
                el.child(div().w_full().pt(theme::r(gap)).child(grid(
                    self.places,
                    320.0,
                    width,
                    gap,
                    true,
                )))
            })
            .when(!self.tools.is_empty(), |el| {
                el.child(heading("Your plugins"))
                    .child(grid(self.tools, 200.0, width, gap, true))
            })
    }
}
