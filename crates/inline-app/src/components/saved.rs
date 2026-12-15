use gpui::{
    AnyElement, App, ClickEvent, Entity, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, StyledImage, Window, div, img,
};
use gpui_component::input::{Input, InputState};
use std::path::PathBuf;

use crate::components::{Button, ButtonKind, ClickHandler, plain_input};
use crate::theme::{self, Palette, TextStyled};

pub fn saved_input(label: &str, input: &Entity<InputState>, pal: Palette) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(theme::s4())
        .child(
            div()
                .text_token(theme::SMALL)
                .text_color(pal.muted)
                .child(SharedString::from(label.to_string())),
        )
        .child(
            div()
                .w_full()
                .px(theme::ctl_pad_x())
                .py(theme::s8())
                .rounded(theme::r_ctl())
                .bg(pal.control)
                .child(plain_input(input, theme::BODY)),
        )
        .into_any_element()
}

pub fn saved_multiline(label: &str, input: &Entity<InputState>, pal: Palette) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(theme::s4())
        .child(
            div()
                .text_token(theme::SMALL)
                .text_color(pal.muted)
                .child(SharedString::from(label.to_string())),
        )
        .child(
            div()
                .w_full()
                .px(theme::ctl_pad_x())
                .py(theme::s8())
                .rounded(theme::r_ctl())
                .bg(pal.control)
                .child(
                    Input::new(input)
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .p_0()
                        .text_token(theme::BODY),
                ),
        )
        .into_any_element()
}

pub fn saved_surface(pal: Palette, controls: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(theme::s12())
        .p(theme::s16())
        .rounded(theme::r_card())
        .bg(pal.surface)
        .children(controls)
        .into_any_element()
}

pub fn project_folder_row(path: String, remove: Button, pal: Palette) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(theme::s8())
        .w_full()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_token(theme::BODY)
                .text_color(pal.text)
                .child(SharedString::from(path)),
        )
        .child(remove)
        .into_any_element()
}

pub fn saved_actions(actions: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(theme::s8())
        .children(actions)
        .into_any_element()
}

pub fn saved_text(text: String, pal: Palette) -> AnyElement {
    div()
        .text_token(theme::BODY)
        .text_color(pal.text)
        .child(SharedString::from(text))
        .into_any_element()
}

pub fn saved_heading(label: &'static str, pal: Palette) -> AnyElement {
    super::needs_you::block_heading(label, pal)
}

pub fn saved_group(label: &'static str, children: Vec<AnyElement>, pal: Palette) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(theme::s8())
        .child(saved_heading(label, pal))
        .children(children)
        .into_any_element()
}

pub fn workflow_step(line: &str, pal: Palette) -> AnyElement {
    let text = line.trim();
    let approval = text
        .to_ascii_lowercase()
        .contains("wait for the user's approval")
        || text.contains("[approval]");
    div()
        .text_token(theme::BODY)
        .text_color(if approval { pal.accent } else { pal.text })
        .child(SharedString::from(text.replace("[approval] ", "")))
        .into_any_element()
}

pub fn saved_picture(path: PathBuf, pal: Palette) -> AnyElement {
    div()
        .relative()
        .w_full()
        .h(theme::screenshot_max_height())
        .flex_shrink_0()
        .bg(pal.shell)
        .rounded(theme::r_ctl())
        .overflow_hidden()
        .child(
            img(path)
                .absolute()
                .inset_0()
                .size_full()
                .max_h(theme::screenshot_max_height())
                .object_fit(ObjectFit::Contain),
        )
        .into_any_element()
}

#[derive(IntoElement)]
pub struct SavedDetails {
    pub palette: Palette,
    pub children: Vec<AnyElement>,
    pub on_close: ClickHandler,
    pub wide: bool,
}

impl RenderOnce for SavedDetails {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let palette = self.palette;
        let close = Button::new("close-saved-detail", "Back", palette)
            .keyboard()
            .kind(ButtonKind::Quiet)
            .on_click_opt(Some(self.on_close));
        let content = div()
            .flex()
            .flex_col()
            .p(theme::s16())
            .gap(theme::s12())
            .child(saved_actions(vec![close.into_any_element()]))
            .children(self.children);
        if self.wide {
            div()
                .id("saved-detail")
                .w(theme::gallery_panel_width())
                .h_full()
                .flex_shrink_0()
                .overflow_y_scroll()
                .bg(palette.surface)
                .border_l(theme::hairline(window))
                .border_color(palette.line)
                .child(content)
        } else {
            div()
                .id("saved-detail")
                .w_full()
                .rounded(theme::r_card())
                .bg(palette.surface)
                .child(content)
        }
    }
}

pub fn saved_button(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    palette: Palette,
    f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    Button::new(id, label, palette)
        .keyboard()
        .on_click(f)
        .into_any_element()
}
