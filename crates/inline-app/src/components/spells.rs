//! The Spellbook's lines: a word, and beside it what it does. A click copies the word.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Entity, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};
use gpui_component::input::InputState;

use crate::assets;
use crate::components::saved::{saved_compact, saved_row};
use crate::components::{Button, icon_button, motion};
use crate::theme::{self, Palette, TextStyled};

/// The word's column, in design px.
const WORD_PX: f32 = 236.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpellEvent {
    Copy(String),
    Edit(String),
}

pub type SpellHandler = Rc<dyn Fn(&SpellEvent, &mut Window, &mut App)>;
pub type SpellMenu = Rc<dyn Fn(&str, &MouseDownEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct SpellLine {
    pub palette: Palette,
    pub id: String,
    pub word: String,
    pub means: String,
    /// It stacks what it does under the word when there's no room beside it.
    pub narrow: bool,
    pub on: SpellHandler,
    pub on_menu: SpellMenu,
}

impl RenderOnce for SpellLine {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let id = SharedString::from(format!("spell-{}", self.id));
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let (on, edit) = (self.on.clone(), self.on);
        let copied = SpellEvent::Copy(self.id.clone());
        let edits = SpellEvent::Edit(self.id.clone());
        let (menu, menu_id) = (self.on_menu, self.id.clone());
        let pen = icon_button(
            SharedString::from(format!("spell-edit-{}", self.id)),
            assets::RENAME,
            pal,
            window,
            cx,
        )
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            edit(&edits, w, cx)
        });
        div()
            .id(id)
            .w_full()
            .min_h(theme::r(44.0))
            .px(theme::s12())
            .py(theme::s8())
            .flex()
            .items_center()
            .gap(theme::s16())
            .rounded(theme::r_row())
            .cursor_pointer()
            .on_hover(on_hover)
            .bg(theme::mix(pal.control.opacity(0.0), pal.control, h))
            .on_click(move |_, w, cx| on(&copied, w, cx))
            .on_mouse_down(MouseButton::Right, move |ev, w, cx| {
                cx.stop_propagation();
                menu(&menu_id, ev, w, cx)
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .when(self.narrow, |el| el.flex_col())
                    .when(!self.narrow, |el| el.items_baseline().gap(theme::s16()))
                    .child(
                        div()
                            .when(!self.narrow, |el| el.w(theme::r(WORD_PX)).flex_shrink_0())
                            .text_token(theme::LEAD_STRONG)
                            .text_color(pal.text)
                            .child(SharedString::from(self.word)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_token(theme::BODY)
                            .text_color(pal.muted)
                            .child(SharedString::from(self.means)),
                    ),
            )
            // Its room is always there, so nothing moves under the mouse.
            .child(div().flex_shrink_0().opacity(h).child(pen))
    }
}

/// The two fields a word is typed in, and their button.
pub fn spell_fields(
    word: &Entity<InputState>,
    means: &Entity<InputState>,
    buttons: Vec<Button>,
    pal: Palette,
) -> AnyElement {
    saved_row(
        vec![
            saved_compact(word, false, pal),
            saved_compact(means, false, pal),
        ],
        buttons.into_iter().map(|b| b.into_any_element()).collect(),
    )
}

/// The lines, one under another.
pub fn spell_lines(lines: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme::r(2.0))
        .children(lines)
        .into_any_element()
}

/// What an empty Spellbook says, with a way to fill it.
pub fn spells_empty(says: &'static str, start: Option<Button>, pal: Palette) -> AnyElement {
    div()
        .w_full()
        .py(theme::s24())
        .flex()
        .flex_col()
        .items_start()
        .gap(theme::s16())
        .text_token(theme::BODY)
        .text_color(pal.muted)
        .child(says)
        .children(start)
        .into_any_element()
}
