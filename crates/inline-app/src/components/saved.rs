use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, Entity, Image, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Window, div, prelude::FluentBuilder,
};
use gpui_component::input::{Input, InputState};

use crate::assets;
use crate::components::gallery::IconButton;
use crate::components::{
    Button, ButtonKind, ClickHandler, Link, LinkTone, motion, plain_input, tooltip_view,
};
use crate::theme::{self, Palette, TextStyled};

#[derive(IntoElement)]
struct SavedField {
    /// Shown over the field; a compact field has none, and says what it's for inside.
    label: Option<SharedString>,
    input: Entity<InputState>,
    multiline: bool,
    pal: Palette,
}

impl RenderOnce for SavedField {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.pal;
        let control = if self.multiline {
            Input::new(&self.input)
                .appearance(false)
                .bordered(false)
                .focus_bordered(false)
                .p_0()
                .text_token(theme::BODY)
                .into_any_element()
        } else {
            plain_input(&self.input, theme::BODY).into_any_element()
        };
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(theme::s4())
            .when_some(self.label, |el, label| {
                el.child(
                    div()
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .child(label),
                )
            })
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .px(theme::ctl_pad_x())
                    .py(theme::s8())
                    .rounded(theme::r_ctl())
                    .bg(pal.well)
                    .border(theme::hairline(window))
                    .border_color(pal.line_strong)
                    .child(control),
            )
    }
}

pub fn saved_input(label: &str, input: &Entity<InputState>, pal: Palette) -> AnyElement {
    SavedField {
        label: Some(SharedString::from(label.to_string())),
        input: input.clone(),
        multiline: false,
        pal,
    }
    .into_any_element()
}

/// A field with no label over it: its placeholder says what it's for.
pub fn saved_compact(input: &Entity<InputState>, multiline: bool, pal: Palette) -> AnyElement {
    SavedField {
        label: None,
        input: input.clone(),
        multiline,
        pal,
    }
    .into_any_element()
}

/// Fields side by side, sharing the width; a lone control keeps its own width.
pub fn saved_row(fields: Vec<AnyElement>, fixed: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap(theme::s8())
        .children(
            fields
                .into_iter()
                .map(|f| div().flex_1().min_w_0().child(f)),
        )
        .children(fixed)
        .into_any_element()
}

pub fn saved_multiline(label: &str, input: &Entity<InputState>, pal: Palette) -> AnyElement {
    SavedField {
        label: Some(SharedString::from(label.to_string())),
        input: input.clone(),
        multiline: true,
        pal,
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct SavedSurface {
    pal: Palette,
    controls: Vec<AnyElement>,
}

impl RenderOnce for SavedSurface {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.pal;
        div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .gap(theme::s12())
            .p(theme::s16())
            .rounded(theme::r_card())
            .bg(pal.surface)
            .border(theme::hairline(window))
            .border_color(pal.edge)
            .children(self.controls)
    }
}

pub fn saved_surface(pal: Palette, controls: Vec<AnyElement>) -> AnyElement {
    SavedSurface { pal, controls }.into_any_element()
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

pub fn saved_column(children: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(theme::s12())
        .children(children)
        .into_any_element()
}

pub fn saved_text(text: String, pal: Palette) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .text_token(theme::BODY)
        .text_color(pal.text)
        .child(SharedString::from(text))
        .into_any_element()
}

pub fn saved_title(text: String, pal: Palette) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .text_token(theme::BODY_STRONG)
        .text_color(pal.text)
        .child(SharedString::from(text))
        .into_any_element()
}

pub fn saved_detail_title(text: String, pal: Palette) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .text_token(theme::SAID)
        .text_color(pal.text)
        .child(SharedString::from(text))
        .into_any_element()
}

pub fn saved_quote(text: String, pal: Palette) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .text_token(theme::BODY_MEDIUM)
        .text_color(pal.text)
        .child(SharedString::from(text))
        .into_any_element()
}

pub fn saved_muted(text: String, pal: Palette) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .text_token(theme::SMALL)
        .text_color(pal.muted)
        .child(SharedString::from(text))
        .into_any_element()
}

pub fn saved_error(text: String, pal: Palette) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .text_token(theme::SMALL)
        .text_color(pal.danger)
        .child(SharedString::from(text))
        .into_any_element()
}

pub fn saved_url_link(
    id: impl Into<SharedString>,
    url: String,
    pal: Palette,
    on_click: ClickHandler,
) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .child(
            Link::new(id.into(), url, LinkTone::Accent, pal)
                .style(theme::SMALL)
                .on_click_opt(Some(on_click)),
        )
        .into_any_element()
}

pub fn saved_pasted_preview(preview: Arc<Image>, pal: Palette) -> AnyElement {
    div()
        .w(theme::add_photo_preview_w())
        .h(theme::add_photo_preview_h())
        .rounded(theme::r_row())
        .bg(pal.well)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .child(
            crate::pictures::pasted(preview)
                .size_full()
                .rounded(theme::r_row())
                .object_fit(ObjectFit::Contain),
        )
        .into_any_element()
}

pub fn saved_heading(label: &'static str, pal: Palette) -> AnyElement {
    super::needs_you::block_heading(label, pal)
}

pub fn saved_group(label: &'static str, children: Vec<AnyElement>, pal: Palette) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(theme::s8())
        .child(saved_heading(label, pal))
        .children(children)
        .into_any_element()
}

fn split_numbered_step(line: &str) -> (Option<&str>, &str) {
    let trimmed = line.trim();
    if let Some((num, rest)) = trimmed.split_once('.')
        && !num.is_empty()
        && num.chars().all(|c| c.is_ascii_digit())
    {
        return (Some(num), rest.trim());
    }
    (None, trimmed)
}

pub fn workflow_step(line: &str, pal: Palette) -> AnyElement {
    let text = line.trim();
    let lower = text.to_ascii_lowercase();
    let approval = lower.contains("wait for the user's approval")
        || lower.contains("stop for the user's yes")
        || lower.contains("[approval]");
    let cleaned = text.replace("[approval] ", "").replace("[approval]", "");
    let (num, body) = split_numbered_step(&cleaned);
    let label = body.to_string();
    match num {
        Some(n) => div()
            .w_full()
            .min_w_0()
            .flex()
            .items_start()
            .gap(theme::s12())
            .child(
                div()
                    .flex_shrink_0()
                    .size(theme::step_badge_size())
                    .rounded_full()
                    .bg(if approval { pal.accent } else { pal.control })
                    .text_token(theme::SMALL_MEDIUM)
                    .text_color(if approval { pal.on_accent } else { pal.muted })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(SharedString::from(n.to_string())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_token(if approval {
                        theme::BODY_MEDIUM
                    } else {
                        theme::BODY
                    })
                    .text_color(if approval { pal.accent } else { pal.text })
                    .child(SharedString::from(label)),
            )
            .into_any_element(),
        None => div()
            .w_full()
            .min_w_0()
            .text_token(if approval {
                theme::BODY_MEDIUM
            } else {
                theme::BODY
            })
            .text_color(if approval { pal.accent } else { pal.text })
            .child(SharedString::from(label))
            .into_any_element(),
    }
}

#[derive(IntoElement)]
struct PromptSheet {
    pal: Palette,
    rows: Vec<PromptRowItem>,
}

pub struct PromptRowItem {
    pub id: String,
    pub title: String,
    pub open: bool,
    pub on_toggle: ClickHandler,
    pub body: Option<AnyElement>,
}

impl RenderOnce for PromptSheet {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.pal;
        let line = theme::hairline(window);
        let mut sheet = div()
            .w_full()
            .min_w_0()
            .rounded(theme::r_card())
            .bg(pal.surface)
            .border(line)
            .border_color(pal.edge)
            .flex()
            .flex_col();
        for (i, row) in self.rows.into_iter().enumerate() {
            let row_id = ElementId::Name(SharedString::from(format!("prompt-row-{}", row.id)));
            let (h, on_hover) = motion::hover(row_id.clone(), window, cx);
            let head = div()
                .id(row_id)
                .w_full()
                .min_w_0()
                .px(theme::s16())
                .py(theme::s12())
                .flex()
                .items_center()
                .justify_between()
                .cursor_pointer()
                .bg(theme::mix(
                    pal.surface_hi.opacity(0.0),
                    pal.surface_hi,
                    if row.open { 0.6 } else { h },
                ))
                .on_hover(on_hover)
                .on_click(move |ev, w, cx| (row.on_toggle)(ev, w, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_token(if row.open {
                            theme::BODY_MEDIUM
                        } else {
                            theme::BODY
                        })
                        .text_color(pal.text)
                        .child(SharedString::from(row.title)),
                );
            sheet = sheet.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .when(i > 0, |el| el.border_t(line).border_color(pal.line))
                    .child(head)
                    .when_some(row.body, |el, body| {
                        el.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .px(theme::s16())
                                .pb(theme::s16())
                                .pt(theme::s4())
                                .flex()
                                .flex_col()
                                .gap(theme::s12())
                                .child(body),
                        )
                    }),
            );
        }
        sheet
    }
}

pub fn prompt_sheet(pal: Palette, rows: Vec<PromptRowItem>) -> AnyElement {
    PromptSheet { pal, rows }.into_any_element()
}

#[derive(IntoElement)]
struct SavedPicture {
    id: SharedString,
    path: PathBuf,
    pal: Palette,
    on_open: Option<ClickHandler>,
}

impl RenderOnce for SavedPicture {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.pal;
        let line = theme::hairline(window);
        let max_h = theme::gallery_narrow_image_max_h();
        let (ih, on_hover) = motion::hover(ElementId::Name(self.id.clone()), window, cx);
        div()
            .id(ElementId::Name(self.id))
            .relative()
            .w_full()
            .h(max_h)
            .flex_shrink_0()
            .rounded(theme::r_row())
            .bg(pal.well)
            .border(line)
            .border_color(theme::mix(pal.line_strong, pal.muted, ih * 0.6))
            .overflow_hidden()
            .when(self.on_open.is_some(), |el| {
                el.cursor_pointer()
                    .on_hover(on_hover)
                    .tooltip(move |_, cx| tooltip_view("Open the full image", None, pal, cx))
            })
            .when_some(self.on_open, |el, f| {
                el.on_click(move |ev, w, cx| f(ev, w, cx))
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(theme::r_row())
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        crate::pictures::sharp(self.path)
                            .size_full()
                            .rounded(theme::r_row())
                            .object_fit(ObjectFit::Contain),
                    ),
            )
    }
}

pub fn saved_picture(
    id: impl Into<SharedString>,
    path: PathBuf,
    pal: Palette,
    on_open: Option<ClickHandler>,
) -> AnyElement {
    SavedPicture {
        id: id.into(),
        path,
        pal,
        on_open,
    }
    .into_any_element()
}

#[derive(IntoElement)]
pub struct SavedDetails {
    pub palette: Palette,
    pub back_label: SharedString,
    pub children: Vec<AnyElement>,
    pub can_step: bool,
    pub on_prev: Option<ClickHandler>,
    pub on_next: Option<ClickHandler>,
    pub on_close: ClickHandler,
    pub wide: bool,
}

impl RenderOnce for SavedDetails {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let narrow = !self.wide;

        let mut nav = div().flex().items_center().gap(theme::s4());
        if self.can_step {
            nav = nav
                .child(
                    IconButton::new("saved-prev", assets::CHEVRON_LEFT, pal)
                        .tooltip("Previous", Some("\u{2190}"))
                        .on_click_opt(self.on_prev),
                )
                .child(
                    IconButton::new("saved-next", assets::CHEVRON_RIGHT, pal)
                        .tooltip("Next", Some("\u{2192}"))
                        .on_click_opt(self.on_next),
                );
        }
        let on_close = Rc::new(self.on_close);
        let close_for_back = narrow.then(|| on_close.clone());
        let close_btn: ClickHandler = Box::new(move |ev, w, cx| on_close(ev, w, cx));
        nav = nav.child(
            IconButton::new("saved-close", assets::CLOSE, pal)
                .tooltip("Close", Some("Esc"))
                .on_click_opt(Some(close_btn)),
        );

        let top = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .when_some(close_for_back, |el, rc| {
                el.child(
                    Link::new(
                        "close-saved-detail",
                        format!("\u{2190} {}", self.back_label),
                        LinkTone::Muted,
                        pal,
                    )
                    .style(theme::SMALL)
                    .on_click(move |ev, w, cx| rc(ev, w, cx)),
                )
            })
            .when(self.wide, |el| el.child(div().flex_1()))
            .child(nav);

        let content = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .pt(theme::gallery_panel_pad_top())
            .px(theme::gallery_panel_pad_x())
            .pb(theme::gallery_panel_pad_bottom())
            .gap(theme::gallery_panel_gap())
            .child(top)
            .children(self.children);

        if self.wide {
            div().id("saved-detail").w_full().child(content)
        } else {
            div()
                .id("saved-detail")
                .w_full()
                .rounded(theme::r_card())
                .bg(pal.surface)
                .border(line)
                .border_color(pal.edge)
                .child(content)
        }
    }
}

pub fn saved_button(
    id: impl Into<ElementId>,
    label: &'static str,
    palette: Palette,
    f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    Button::new(id, label, palette)
        .keyboard()
        .on_click(f)
        .into_any_element()
}

pub fn saved_button_kind(
    id: impl Into<ElementId>,
    label: &'static str,
    kind: ButtonKind,
    palette: Palette,
    f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    Button::new(id, label, palette)
        .keyboard()
        .kind(kind)
        .on_click(f)
        .into_any_element()
}
