//! Profile gallery components:
//! - `PhotoPanel`: what a picture says, beside it in the viewer, or in place with the picture below 900 px.
//! - `AddPhotoCard`: in-place card at the top of a profile page after pasting or dropping an image.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnimationExt, App, ClickEvent, ElementId, Entity, Image, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, svg,
};
use gpui_component::input::{Enter, Input, InputState};
use inline_core::PhotoKind;

use crate::assets;
use crate::components::{
    Button, ButtonKind, ClickHandler, IndexHandler, Link, LinkTone, Segmented, StrHandler, motion,
    plain_input, tooltip_view,
};
use crate::model::PhotoEntry;
use crate::theme::{self, Palette, TextStyled};

/// A quiet 30 × 30 square icon button, for universal actions (←, →, ×).
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: &'static str,
    palette: Palette,
    tooltip: Option<(SharedString, Option<&'static str>)>,
    on_click: Option<ClickHandler>,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, icon: &'static str, palette: Palette) -> Self {
        Self {
            id: id.into(),
            icon,
            palette,
            tooltip: None,
            on_click: None,
        }
    }

    pub fn tooltip(mut self, label: impl Into<SharedString>, keys: Option<&'static str>) -> Self {
        self.tooltip = Some((label.into(), keys));
        self
    }

    pub fn on_click_opt(mut self, f: Option<ClickHandler>) -> Self {
        self.on_click = f;
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let (h, on_hover) = motion::hover(self.id.clone(), window, cx);
        let tooltip = self.tooltip;
        div()
            .id(self.id)
            .size(theme::ctl_height())
            .flex_shrink_0()
            .rounded(theme::r_ctl())
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
            .on_hover(on_hover)
            .when_some(tooltip, |el, (label, keys)| {
                el.tooltip(move |_, cx| tooltip_view(label.clone(), keys, pal, cx))
            })
            .when_some(self.on_click, |el, f| {
                el.on_click(move |ev, w, cx| f(ev, w, cx))
            })
            .child(
                svg()
                    .path(self.icon)
                    .size(theme::ctl_icon())
                    .text_color(theme::mix(pal.muted, pal.text, h)),
            )
    }
}

/// The photo detail view:
/// - Wide (`>= 900 px`): the words beside the picture in the viewer.
/// - Narrow (`< 900 px`): an in-place card replacing the gallery grid inside the page column.
#[derive(IntoElement)]
pub struct PhotoPanel {
    palette: Palette,
    photo: PhotoEntry,
    profile_title: String,
    narrow: bool,
    can_step: bool,
    confirming_remove: bool,
    move_targets: Option<Vec<(String, String)>>,
    on_prev: Option<ClickHandler>,
    on_next: Option<ClickHandler>,
    on_close: Option<ClickHandler>,
    on_open_image: Option<ClickHandler>,
    on_open_rule: Option<ClickHandler>,
    on_copy_id: Option<ClickHandler>,
    on_toggle_move: Option<ClickHandler>,
    on_move_to: Option<StrHandler>,
    on_remove: Option<ClickHandler>,
    describe: Option<DescribeBox>,
}

/// What a reference can be picked for, for a tap instead of a sentence.
pub const PARTS: [&str; 9] = [
    "Shape", "Colours", "Layout", "Light", "Material", "Detail", "Pose", "Movement", "Mood",
];

type Does = Rc<dyn Fn(&mut Window, &mut App)>;

/// The user's own words about a reference: a line to write on and parts to tap.
pub struct DescribeBox {
    pub input: Entity<InputState>,
    pub parts: Vec<String>,
    /// Going through them one after another; how many are left after this one.
    pub left: Option<usize>,
    pub on_part: StrHandler,
    pub on_save: Does,
    pub on_skip: Does,
}

impl DescribeBox {
    fn render(self, pal: Palette, window: &mut Window) -> impl IntoElement {
        let line = theme::hairline(window);
        // Parts written by hand in the file stay, and can be taken off here.
        let own = self
            .parts
            .iter()
            .filter(|p| !PARTS.contains(&p.as_str()))
            .cloned();
        let all: Vec<String> = PARTS.iter().map(|p| p.to_string()).chain(own).collect();
        let parts = all.into_iter().enumerate().map(|(i, part)| {
            let on = self.on_part.clone();
            let label = part.clone();
            Button::new(
                ElementId::NamedInteger("describe-part".into(), i as u64),
                label,
                pal,
            )
            // Off it's a plain word, on it stands up, as in the app's other switches.
            .kind(if self.parts.contains(&part) {
                ButtonKind::Default
            } else {
                ButtonKind::Quiet
            })
            .on_click(move |_, w, cx| on(&part, w, cx))
        });
        let (enter, save, skip) = (self.on_save.clone(), self.on_save, self.on_skip);
        let breaks = self.input.clone();
        let next = self.left.is_some_and(|n| n > 0);
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::s12())
            .child(
                div()
                    .text_token(theme::BODY_MEDIUM)
                    .text_color(pal.text)
                    .child("Description"),
            )
            .child(
                div()
                    .w_full()
                    .px(theme::ctl_pad_x())
                    .py(theme::input_pad_y())
                    .rounded(theme::r_ctl())
                    .bg(pal.well)
                    .border(line)
                    .border_color(pal.line_strong)
                    .text_token(theme::BODY)
                    .text_color(pal.text)
                    // Enter saves; Shift+Enter breaks the line.
                    .capture_action(move |a: &Enter, window, cx| {
                        if !a.secondary {
                            cx.stop_propagation();
                            enter(window, cx);
                        }
                    })
                    .capture_key_down(move |ev, window, cx| {
                        let k = &ev.keystroke;
                        if k.key == "enter" && k.modifiers.shift && !k.modifiers.control {
                            breaks.update(cx, |s, cx| s.insert("\n", window, cx));
                            cx.stop_propagation();
                        }
                    })
                    .child(
                        Input::new(&self.input)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false)
                            .p_0()
                            .text_token(theme::BODY),
                    ),
            )
            .child(
                div()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child("What you like about it, if you want"),
            )
            .child(
                div()
                    .mt(-theme::s4())
                    .flex()
                    .flex_wrap()
                    .gap(theme::s4())
                    .children(parts),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(theme::s8())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_token(theme::SMALL)
                            .text_color(pal.muted)
                            .children(self.left.map(|n| match n {
                                0 => "The last one".to_string(),
                                n => format!("{n} more after this"),
                            })),
                    )
                    .when(self.left.is_some(), |el| {
                        el.child(
                            Button::new("describe-skip", "Skip", pal)
                                .kind(ButtonKind::Quiet)
                                .on_click(move |_, w, cx| skip(w, cx)),
                        )
                    })
                    .child(
                        Button::new(
                            "describe-save",
                            if next { "Save, next" } else { "Save" },
                            pal,
                        )
                        .kind(ButtonKind::Main)
                        .on_click(move |_, w, cx| save(w, cx)),
                    ),
            )
    }
}

macro_rules! panel_handler {
    ($name:ident) => {
        pub fn $name(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
            self.$name = Some(Box::new(f));
            self
        }
    };
}

impl PhotoPanel {
    pub fn new(
        palette: Palette,
        photo: PhotoEntry,
        profile_title: impl Into<String>,
        narrow: bool,
    ) -> Self {
        Self {
            palette,
            photo,
            profile_title: profile_title.into(),
            narrow,
            can_step: false,
            confirming_remove: false,
            move_targets: None,
            on_prev: None,
            on_next: None,
            on_close: None,
            on_open_image: None,
            on_open_rule: None,
            on_copy_id: None,
            on_toggle_move: None,
            on_move_to: None,
            on_remove: None,
            describe: None,
        }
    }

    /// Room for the user's own words, on a reference.
    pub fn describe(mut self, box_: Option<DescribeBox>) -> Self {
        self.describe = box_;
        self
    }

    pub fn can_step(mut self, can: bool) -> Self {
        self.can_step = can;
        self
    }

    pub fn confirming_remove(mut self, confirming: bool) -> Self {
        self.confirming_remove = confirming;
        self
    }

    pub fn move_targets(mut self, targets: Option<Vec<(String, String)>>) -> Self {
        self.move_targets = targets;
        self
    }

    pub fn on_move_to(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_move_to = Some(Rc::new(f));
        self
    }

    panel_handler!(on_prev);
    panel_handler!(on_next);
    panel_handler!(on_close);
    panel_handler!(on_open_image);
    panel_handler!(on_open_rule);
    panel_handler!(on_copy_id);
    panel_handler!(on_toggle_move);
    panel_handler!(on_remove);
}

impl RenderOnce for PhotoPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let photo = self.photo;
        // Top controls: ← Gallery on left in narrow mode; ← → × on right.
        let mut nav = div().flex().items_center().gap(theme::s4());
        if self.can_step {
            nav = nav
                .child(
                    IconButton::new("photo-prev", assets::CHEVRON_LEFT, pal)
                        .tooltip("Previous", Some("←"))
                        .on_click_opt(self.on_prev),
                )
                .child(
                    IconButton::new("photo-next", assets::CHEVRON_RIGHT, pal)
                        .tooltip("Next", Some("→"))
                        .on_click_opt(self.on_next),
                );
        }
        let on_close = self.on_close.map(Rc::new);
        let close_for_back = if self.narrow { on_close.clone() } else { None };
        let close_btn_cb: Option<ClickHandler> = on_close.map(|rc| {
            Box::new(move |ev: &ClickEvent, w: &mut Window, cx: &mut App| rc(ev, w, cx))
                as ClickHandler
        });
        nav = nav.child(
            IconButton::new("photo-close", assets::CLOSE, pal)
                .tooltip("Close", Some("Esc"))
                .on_click_opt(close_btn_cb),
        );

        let top = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .when_some(close_for_back, |el, rc| {
                el.child(
                    Link::new(
                        "photo-back-gallery",
                        "\u{2190} Gallery",
                        LinkTone::Muted,
                        pal,
                    )
                    .style(theme::SMALL)
                    .on_click(move |ev, w, cx| rc(ev, w, cx)),
                )
            })
            .when(!self.narrow, |el| el.child(div().flex_1()))
            .child(nav);

        // Full image fitted whole inside a `shell` well; clicking opens the external viewer.
        let (ih, on_ihover) = motion::hover("photo-panel-image", window, cx);
        let big = div()
            .id("photo-panel-image")
            .relative()
            .w_full()
            .h(theme::gallery_narrow_image_max_h())
            .flex_shrink_0()
            .rounded(theme::r_row())
            .bg(pal.well)
            .border(line)
            .border_color(theme::mix(pal.line_strong, pal.muted, ih * 0.6))
            .overflow_hidden()
            .cursor_pointer()
            .on_hover(on_ihover)
            .tooltip(move |_, cx| tooltip_view("Open the full image", None, pal, cx))
            .when_some(self.on_open_image, |el, f| {
                el.on_click(move |ev, w, cx| f(ev, w, cx))
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(theme::r_row())
                    .overflow_hidden()
                    .child(
                        crate::pictures::whole(crate::pictures::sharp(photo.image_path.clone()))
                            .rounded(theme::r_row()),
                    )
                    .children(crate::components::markup_stage::marks_over(
                        &photo.image_path,
                        crate::components::markup_stage::Fit::Contain,
                    )),
            );

        // User's words large in quotes, then the rule it belongs to (without echoing identical text).
        // Where the words are written they aren't said twice: its name stands over them.
        let said = photo.user_said.as_ref().filter(|_| self.describe.is_none());
        let (headline, subline) = match said {
            Some(said) => {
                let quote = format!("\u{201c}{said}\u{201d}");
                let rule_line = if photo.text.trim().is_empty()
                    || photo.text.trim().eq_ignore_ascii_case(said.trim())
                {
                    let kind_word = match photo.kind {
                        PhotoKind::Disliked => "Dislike",
                        PhotoKind::Liked => "Like",
                        PhotoKind::Reference => "Reference",
                    };
                    format!("{kind_word} in {}.", self.profile_title)
                } else {
                    photo.text.clone()
                };
                (quote, Some(rule_line))
            }
            None => {
                let sub = photo
                    .detail
                    .clone()
                    .filter(|d| !d.trim().eq_ignore_ascii_case(photo.text.trim()));
                (photo.text.clone(), sub)
            }
        };

        let open_label = if photo.is_rule {
            "Open the rule"
        } else {
            "Open reference"
        };
        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme::s8())
            .child(Button::new("photo-open-rule", open_label, pal).on_click_opt(self.on_open_rule))
            .child(
                Button::new(
                    "photo-copy-id",
                    crate::components::copy_id_label(&photo.id),
                    pal,
                )
                .kind(ButtonKind::Quiet)
                .on_click_opt(self.on_copy_id),
            )
            .child(
                Button::new("photo-move", "Move to\u{2026}", pal)
                    .kind(ButtonKind::Quiet)
                    .selected(self.move_targets.is_some())
                    .on_click_opt(self.on_toggle_move),
            )
            .child(if self.confirming_remove {
                Button::new("photo-remove", "Click again to remove", pal)
                    .kind(ButtonKind::Danger)
                    .on_click_opt(self.on_remove)
            } else {
                Button::new("photo-remove", "Remove", pal)
                    .kind(ButtonKind::Quiet)
                    .tooltip("Remove", Some("Delete"))
                    .on_click_opt(self.on_remove)
            });

        let move_row = self.move_targets.map(|targets| {
            let mut row = div().flex().flex_wrap().items_center().gap(theme::s8());
            for (i, (name, title)) in targets.into_iter().enumerate() {
                let cb = self.on_move_to.clone();
                row = row.child(
                    Button::new(
                        ElementId::NamedInteger("photo-move-to".into(), i as u64),
                        title,
                        pal,
                    )
                    .kind(ButtonKind::Quiet)
                    .flush(i == 0)
                    .when_some(cb, |b, cb| b.on_click(move |_, w, cx| cb(&name, w, cx))),
                );
            }
            row
        });

        let describe = self.describe.map(|d| d.render(pal, window));

        let footer = div()
            .w_full()
            .when(!self.narrow, |el| el.mt_auto())
            .pt(theme::s8())
            .flex()
            .flex_col()
            .gap(theme::s8())
            .child(actions)
            .when_some(move_row, |el, r| el.child(r));

        let inner = div()
            .w_full()
            .min_h_full()
            .flex()
            .flex_col()
            .gap(theme::gallery_panel_gap())
            .child(top)
            .when(self.narrow, |el| el.child(big))
            .child(
                div()
                    .w_full()
                    .text_token(theme::SAID)
                    .text_color(pal.text)
                    .child(SharedString::from(headline)),
            )
            .when_some(subline, |el, sub| {
                el.child(
                    div()
                        .w_full()
                        .mt(-theme::s8())
                        .text_token(theme::BODY)
                        .text_color(pal.muted)
                        .child(SharedString::from(sub)),
                )
            })
            .children(describe)
            .child(footer);

        if self.narrow {
            div()
                .w_full()
                .p(theme::s24())
                .rounded(theme::r_card())
                .bg(pal.surface)
                .border(line)
                .border_color(pal.edge)
                .child(inner)
                .with_animation(
                    "photo-panel-narrow",
                    motion::animation(theme::T_PAGE_MS, cx),
                    |el, d| el.opacity(d).top(theme::page_rise(d)),
                )
                .into_any_element()
        } else {
            div()
                .size_full()
                .pt(theme::gallery_panel_pad_top())
                .px(theme::gallery_panel_pad_x())
                .pb(theme::gallery_panel_pad_bottom())
                .child(inner)
                .into_any_element()
        }
    }
}

/// In-place card at the top of a profile page after pasting or dropping an image.
#[derive(IntoElement)]
pub struct AddPhotoCard {
    palette: Palette,
    preview: Arc<Image>,
    kind: PhotoKind,
    input: Entity<InputState>,
    error: Option<String>,
    on_kind: Option<IndexHandler>,
    /// How many were picked together, and adding them at once.
    all: Option<(usize, ClickHandler)>,
    on_cancel: Option<ClickHandler>,
    on_save: Option<ClickHandler>,
}

impl AddPhotoCard {
    pub fn new(
        palette: Palette,
        preview: Arc<Image>,
        kind: PhotoKind,
        input: Entity<InputState>,
    ) -> Self {
        Self {
            palette,
            preview,
            kind,
            input,
            error: None,
            on_kind: None,
            all: None,
            on_cancel: None,
            on_save: None,
        }
    }

    pub fn error(mut self, err: Option<String>) -> Self {
        self.error = err.filter(|s| !s.trim().is_empty());
        self
    }

    /// `n` were picked together: a button adds them all as references. None at 0.
    pub fn and_all(
        mut self,
        n: usize,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.all = (n > 0).then(|| (n, Box::new(f) as ClickHandler));
        self
    }

    pub fn on_kind(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_kind = Some(Rc::new(f));
        self
    }

    pub fn on_cancel(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(Box::new(f));
        self
    }

    pub fn on_save(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_save = Some(Box::new(f));
        self
    }
}

impl RenderOnce for AddPhotoCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let stacked = theme::layout_width(window) < theme::SHEET_STACK_WIDTH;

        let preview = div()
            .relative()
            .flex_shrink_0()
            .w(theme::add_photo_preview_w())
            .h(theme::add_photo_preview_h())
            .rounded(theme::r_ctl())
            .bg(pal.surface_hi)
            .border(line)
            .border_color(pal.line_strong)
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(theme::r_ctl())
                    .overflow_hidden()
                    .child(
                        crate::pictures::whole(crate::pictures::pasted(self.preview))
                            .rounded(theme::r_ctl()),
                    ),
            );

        let mut seg = Segmented::new(
            "add-photo-kind",
            vec!["Disliked".into(), "Liked".into(), "Reference".into()],
            PhotoKind::ORDER
                .iter()
                .position(|k| *k == self.kind)
                .unwrap_or(0),
            pal,
        );
        if let Some(cb) = self.on_kind {
            seg = seg.on_select(move |i, w, cx| cb(i, w, cx));
        }

        let input_box = div()
            .w_full()
            .px(theme::ctl_pad_x())
            .py(theme::input_pad_y())
            .rounded(theme::r_ctl())
            .bg(pal.well)
            .border(line)
            .border_color(pal.line_strong)
            .text_token(theme::BODY)
            .text_color(pal.text)
            .child(plain_input(&self.input, theme::BODY));

        let buttons = div()
            .w_full()
            .flex()
            .justify_end()
            .gap(theme::s8())
            .child(
                Button::new("add-photo-cancel", "Cancel", pal)
                    .kind(ButtonKind::Quiet)
                    .on_click_opt(self.on_cancel),
            )
            .children(self.all.map(|(n, f)| {
                Button::new("add-photo-all", format!("Add all {n} as references"), pal).on_click(f)
            }))
            .child(
                Button::new("add-photo-save", "Add", pal)
                    .kind(ButtonKind::Main)
                    .on_click_opt(self.on_save),
            );

        let form = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(theme::s12())
            .child(div().flex().child(seg))
            .child(input_box)
            .when_some(self.error, |el, err| {
                el.child(
                    div()
                        .text_token(theme::SMALL)
                        .text_color(pal.danger)
                        .child(SharedString::from(err)),
                )
            })
            .child(buttons);

        div()
            .id("add-photo-card")
            .w_full()
            .p(theme::s20())
            .rounded(theme::r_card())
            .bg(pal.surface)
            .border(line)
            .border_color(pal.edge)
            .flex()
            .when(stacked, |el| el.flex_col().gap(theme::s16()))
            .when(!stacked, |el| el.flex_row().gap(theme::s20()))
            .child(preview)
            .child(form)
            .with_animation(
                "add-photo-in",
                motion::animation(theme::T_OPEN_MS, cx),
                |el, d| el.opacity(d),
            )
    }
}
