//! Notes parts: title lists, dated parts, the add
//! box, the `…` menu and the back link above a page.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, ElementId, Entity, Image, InteractiveElement, IntoElement,
    KeyDownEvent, ObjectFit, ParentElement, Pixels, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, Window, canvas, div, img,
    prelude::FluentBuilder,
};
use gpui_component::input::{Enter, Input, InputState, Paste};

use crate::components::needs_you::block_heading;
use crate::components::profile_menu::float_panel;
use crate::components::{
    Button, ButtonKind, ClickHandler, GoHandler, GoMenuHandler, IndexHandler, Link, LinkTone,
    SpotHandler, StrHandler, Written, motion, tooltip_view,
};
use crate::tabs::Address;
use crate::theme::{self, Palette, TextStyled};

/// Where a control was last drawn, so a float can hang from it.
pub type Anchor = Rc<Cell<Option<Bounds<Pixels>>>>;

/// Records `anchor`'s bounds each frame; put it inside the control's box.
pub fn anchor_recorder(anchor: Anchor) -> AnyElement {
    canvas(
        move |bounds, _, _| anchor.set(Some(bounds)),
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
    .into_any_element()
}

/// A control with its anchor recorded.
pub fn anchored(anchor: Anchor, control: impl IntoElement) -> AnyElement {
    div()
        .relative()
        .child(control)
        .child(anchor_recorder(anchor))
        .into_any_element()
}

/// The quiet `← Notes` (or `← Home`) above a page's header.
pub fn back_link(
    label: impl Into<SharedString>,
    pal: Palette,
    on_click: ClickHandler,
) -> AnyElement {
    let label: SharedString = label.into();
    div()
        .flex()
        .mb(-theme::s16())
        .child(
            Link::new(
                "page-back",
                format!("\u{2190} {label}"),
                LinkTone::Muted,
                pal,
            )
            .style(theme::SMALL)
            .on_click(move |ev, w, cx| on_click(ev, w, cx)),
        )
        .into_any_element()
}

/// One row of a title list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleListRow {
    /// What the row opens: a note id, or a link's target.
    pub key: String,
    pub title: String,
    /// A file that moved: the title reads "… has moved." in `muted` and nothing opens.
    pub missing: bool,
    /// `Relink` is offered (the core found the file elsewhere in the project).
    pub relink: bool,
    /// `Remove` is offered at the row's end on hover.
    pub removable: bool,
}

impl TitleListRow {
    pub fn plain(key: impl Into<String>, title: impl Into<String>) -> Self {
        TitleListRow {
            key: key.into(),
            title: title.into(),
            missing: false,
            relink: false,
            removable: false,
        }
    }
}

/// A heading above a `surface` sheet of titles.
#[derive(IntoElement)]
pub struct TitleList {
    id: SharedString,
    palette: Palette,
    heading: Option<SharedString>,
    rows: Vec<TitleListRow>,
    on_open: Option<StrHandler>,
    notes: Option<(GoHandler, GoMenuHandler)>,
    more: Option<ClickHandler>,
    on_relink: Option<StrHandler>,
    on_remove: Option<StrHandler>,
}

impl TitleList {
    pub fn new(id: impl Into<SharedString>, palette: Palette, rows: Vec<TitleListRow>) -> Self {
        Self {
            id: id.into(),
            palette,
            heading: None,
            rows,
            on_open: None,
            notes: None,
            more: None,
            on_relink: None,
            on_remove: None,
        }
    }

    pub fn heading(mut self, heading: impl Into<SharedString>) -> Self {
        self.heading = Some(heading.into());
        self
    }

    pub fn on_open(mut self, f: StrHandler) -> Self {
        self.on_open = Some(f);
        self
    }

    /// Every row is a note by its id: a click opens it, and the other ways of opening a page
    /// (a new tab, the right-click menu) work as they do in the sidebar.
    pub fn notes(mut self, go: GoHandler, menu: GoMenuHandler) -> Self {
        self.notes = Some((go, menu));
        self
    }

    /// There are more rows than these: a last line asks for them.
    pub fn on_more(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.more = Some(Box::new(f));
        self
    }

    pub fn on_relink(mut self, f: StrHandler) -> Self {
        self.on_relink = Some(f);
        self
    }

    pub fn on_remove(mut self, f: StrHandler) -> Self {
        self.on_remove = Some(f);
        self
    }
}

impl RenderOnce for TitleList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let narrow = theme::layout_width(window) < theme::NARROW_WIDTH;
        let more = self.more.map(|f| {
            let id = ElementId::Name(format!("{}-more", self.id).into());
            div().flex().py(theme::row_pad_y()).child(
                Link::new(id, "Show more", LinkTone::Muted, pal)
                    .style(theme::BODY_MEDIUM)
                    .on_click(move |ev, w, cx| f(ev, w, cx)),
            )
        });
        let mut list = div().flex().flex_col();
        for (i, row) in self.rows.into_iter().enumerate() {
            let rid = ElementId::Name(format!("{}-{i}", self.id).into());
            let (h, on_hover) = motion::hover(rid.clone(), window, cx);
            let key = row.key.clone();
            let open = (!row.missing).then(|| self.on_open.clone()).flatten();
            let note = self.notes.clone().filter(|_| !row.missing);
            let note_at = Address::Note(row.key.clone());
            let action =
                |label: &'static str, tone: LinkTone, cb: Option<StrHandler>, suffix: &str| {
                    let key = key.clone();
                    Link::new(
                        ElementId::Name(format!("{}-{i}-{suffix}", self.id).into()),
                        label,
                        tone,
                        pal,
                    )
                    .style(theme::BODY_MEDIUM)
                    .when_some(cb, move |l, cb| {
                        l.on_click(move |_, w, cx| {
                            cx.stop_propagation();
                            cb(&key, w, cx)
                        })
                    })
                };
            let relink = (row.missing && row.relink)
                .then(|| action("Relink", LinkTone::Accent, self.on_relink.clone(), "relink"));
            let remove = (row.removable && h > 0.0)
                .then(|| action("Remove", LinkTone::Muted, self.on_remove.clone(), "remove"));
            list = list.child(
                div()
                    .id(rid)
                    .mx(-theme::row_pad_x())
                    .px(theme::row_pad_x())
                    .py(theme::row_pad_y())
                    .rounded(theme::r_row())
                    .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
                    .when(open.is_some() || note.is_some(), |el| {
                        super::keyboard_target(el, pal, window)
                    })
                    .flex()
                    .items_baseline()
                    .gap(theme::s12())
                    .on_hover(on_hover)
                    .when_some(note, |el, (go, menu)| {
                        super::goes_to(el, note_at, Some(go), Some(menu))
                    })
                    .when_some(open, |el, cb| {
                        el.cursor_pointer()
                            .on_click(move |_, w, cx| cb(&key, w, cx))
                    })
                    .child(
                        div()
                            .min_w_0()
                            .when(!row.missing, |el| el.flex_1())
                            .text_token(theme::BODY)
                            .text_color(if row.missing { pal.muted } else { pal.text })
                            .truncate()
                            .child(SharedString::from(row.title)),
                    )
                    .when_some(relink, |el, l| el.child(l))
                    .when(row.missing, |el| el.child(div().flex_1()))
                    .when_some(remove, |el, l| el.child(l)),
            );
        }
        div()
            .flex()
            .flex_col()
            .when_some(self.heading, |el, h| el.child(block_heading(h, pal)))
            .child(
                div()
                    .w_full()
                    .px(theme::sheet_pad_x(narrow))
                    .py(theme::s12())
                    .rounded(theme::r_card())
                    .bg(pal.surface)
                    .border(theme::hairline(window))
                    .border_color(pal.edge)
                    .child(list)
                    .children(more),
            )
    }
}

/// One part of a note to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartLook {
    /// `11 Dec, 14:03`; none for the text at the top.
    pub date: Option<String>,
    pub text: String,
    pub images: Vec<PathBuf>,
    /// Voice memos: label and file.
    pub sounds: Vec<(String, PathBuf)>,
}

/// A note's text in dated parts, the add box last.
#[derive(IntoElement)]
pub struct DatedParts {
    palette: Palette,
    parts: Vec<PartLook>,
    editing: Option<(usize, AnyElement)>,
    last: Option<AnyElement>,
    /// How big it reads.
    size: f32,
    on_write: Option<SpotHandler>,
    on_link: Option<StrHandler>,
    on_copy: Option<StrHandler>,
    on_open_image: Option<StrHandler>,
    /// The memo playing now, and Play or Stop for one.
    playing: Option<PathBuf>,
    on_play: Option<StrHandler>,
}

impl DatedParts {
    pub fn new(palette: Palette, parts: Vec<PartLook>, size: f32) -> Self {
        Self {
            palette,
            parts,
            editing: None,
            last: None,
            size,
            on_write: None,
            on_link: None,
            on_copy: None,
            on_open_image: None,
            playing: None,
            on_play: None,
        }
    }

    /// Plays a memo in place, or stops the one playing (its path).
    pub fn on_play(mut self, playing: Option<PathBuf>, f: StrHandler) -> Self {
        self.playing = playing;
        self.on_play = Some(f);
        self
    }

    /// The part being edited, and its editor in place of its text.
    pub fn editing(mut self, editing: Option<(usize, AnyElement)>) -> Self {
        self.editing = editing;
        self
    }

    /// The last part: the add box.
    pub fn last(mut self, el: Option<AnyElement>) -> Self {
        self.last = el;
        self
    }

    /// A click on the words starts writing there.
    pub fn on_write(mut self, f: SpotHandler) -> Self {
        self.on_write = Some(f);
        self
    }

    pub fn on_link(mut self, f: StrHandler) -> Self {
        self.on_link = Some(f);
        self
    }

    /// Copies a prompt.
    pub fn on_copy(mut self, f: StrHandler) -> Self {
        self.on_copy = Some(f);
        self
    }

    pub fn on_open_image(mut self, f: StrHandler) -> Self {
        self.on_open_image = Some(f);
        self
    }
}

impl RenderOnce for DatedParts {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        // A new note has nothing in it yet but a place to start.
        let blank = self.parts.len() <= 1
            && self
                .parts
                .iter()
                .all(|p| p.text.trim().is_empty() && p.images.is_empty() && p.sounds.is_empty());
        let mut sheet = div().w_full().flex().flex_col();
        let mut editing = self.editing;
        let mut shown = 0usize;
        for (i, part) in self.parts.into_iter().enumerate() {
            let editor = match editing.take() {
                Some((at, el)) if at == i => Some(el),
                other => {
                    editing = other;
                    None
                }
            };
            // An empty text at the top, with nothing attached, takes no room.
            if i == 0
                && !blank
                && editor.is_none()
                && part.text.trim().is_empty()
                && part.images.is_empty()
                && part.sounds.is_empty()
            {
                continue;
            }
            let tid = ElementId::NamedInteger("note-part".into(), i as u64);
            let (h, on_hover) = motion::hover(tid.clone(), window, cx);
            let on_write = self.on_write.clone();
            let text = match editor {
                Some(ed) => ed,
                None if part.text.trim().is_empty() => div()
                    .id(tid)
                    .cursor_text()
                    .on_hover(on_hover)
                    .text_token(theme::read_text(self.size))
                    .text_color(theme::mix(pal.muted, pal.text, h))
                    .when_some(on_write, |el, cb| {
                        el.on_click(move |_, w, cx| cb(&(i, None), w, cx))
                    })
                    .child(if blank { "Start writing" } else { "Add words" })
                    .into_any_element(),
                None => Written::new(format!("note-words-{i}"), pal, part.text, self.size)
                    .on_write(i, on_write)
                    .on_link(self.on_link.clone())
                    .on_copy(self.on_copy.clone())
                    .into_any_element(),
            };
            let has_sounds = !part.sounds.is_empty();
            let mut sounds = div().flex().flex_col().gap(theme::s8());
            for (k, (label, path)) in part.sounds.into_iter().enumerate() {
                let on = self.playing.as_ref() == Some(&path);
                let cb = self.on_play.clone();
                let p = path.to_string_lossy().into_owned();
                sounds = sounds.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s12())
                        .child(
                            Button::new(
                                ElementId::Name(format!("note-memo-{i}-{k}").into()),
                                if on { "Stop" } else { "Play" },
                                pal,
                            )
                            .when_some(cb, |b, cb| b.on_click(move |_, w, cx| cb(&p, w, cx))),
                        )
                        .child(
                            div()
                                .text_token(theme::BODY)
                                .text_color(pal.text)
                                .child(SharedString::from(label)),
                        ),
                );
            }
            let has_images = !part.images.is_empty();
            let mut images = div().flex().flex_wrap().gap(theme::s12());
            for (k, path) in part.images.into_iter().enumerate() {
                let iid = ElementId::Name(format!("note-image-{i}-{k}").into());
                let (ih, on_ihover) = motion::hover(iid.clone(), window, cx);
                let cb = self.on_open_image.clone();
                let p = path.to_string_lossy().into_owned();
                images = images.child(
                    div()
                        .id(iid)
                        .max_w(theme::screenshot_max_width())
                        .max_h(theme::screenshot_max_height())
                        .rounded(theme::r_ctl())
                        .border(line)
                        .border_color(theme::mix(pal.line_strong, pal.muted, ih * 0.6))
                        .overflow_hidden()
                        .cursor_pointer()
                        .on_hover(on_ihover)
                        .tooltip(move |_, cx| tooltip_view("Open the full image", None, pal, cx))
                        .when_some(cb, |el, cb| el.on_click(move |_, w, cx| cb(&p, w, cx)))
                        .child(
                            img(path)
                                .max_w(theme::screenshot_max_width())
                                .max_h(theme::screenshot_max_height())
                                .object_fit(ObjectFit::Contain),
                        ),
                );
            }
            sheet = sheet.child(
                div()
                    .w_full()
                    .py(theme::part_pad_y())
                    .when(shown > 0, |el| el.border_t(line).border_color(pal.line))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .when_some(part.date, |el, d| {
                                el.child(
                                    div()
                                        .mb(theme::s4())
                                        .text_token(theme::SMALL)
                                        .text_color(pal.muted)
                                        .child(SharedString::from(d)),
                                )
                            })
                            .child(text)
                            .when(has_sounds, |el| el.child(sounds.mt(theme::s12())))
                            .when(has_images, |el| el.child(images.mt(theme::s12()))),
                    ),
            );
            shown += 1;
        }
        // If an external edit removed the entry being edited while its draft/conflict editor
        // is still open, keep the editor visible so the user's draft is never lost.
        if let Some((_, orphan_editor)) = editing {
            sheet = sheet.child(
                div()
                    .w_full()
                    .py(theme::part_pad_y())
                    .when(shown > 0, |el| el.border_t(line).border_color(pal.line))
                    .child(orphan_editor),
            );
            shown += 1;
        }
        if let Some(last) = self.last {
            sheet = sheet.child(
                div()
                    .w_full()
                    .py(theme::part_pad_y())
                    .when(shown > 0, |el| el.border_t(line).border_color(pal.line))
                    .child(last),
            );
        }
        sheet
    }
}

/// Called with each key the add box sees; returns true when it took the key.
pub type KeyHandler = Rc<dyn Fn(&KeyDownEvent, &mut Window, &mut App) -> bool + 'static>;
/// Called on a paste; returns true when it took the clipboard (an image).
pub type PasteHandler = Rc<dyn Fn(&mut Window, &mut App) -> bool + 'static>;

/// The add box at the end of a note: `Enter` adds, `Shift+Enter` breaks
/// the line, a pasted image waits above it as a thumbnail.
#[derive(IntoElement)]
pub struct AddBox {
    palette: Palette,
    input: Entity<InputState>,
    image: Option<Arc<Image>>,
    on_submit: Option<ClickHandler>,
    on_key: Option<KeyHandler>,
    on_paste: Option<PasteHandler>,
    on_drop_image: Option<ClickHandler>,
    /// Record or Stop for a voice memo, while the Voice memos plugin is on.
    record: Option<(&'static str, ClickHandler)>,
}

impl AddBox {
    pub fn new(palette: Palette, input: Entity<InputState>, image: Option<Arc<Image>>) -> Self {
        Self {
            palette,
            input,
            image,
            on_submit: None,
            on_key: None,
            on_paste: None,
            on_drop_image: None,
            record: None,
        }
    }

    pub fn on_submit(mut self, f: ClickHandler) -> Self {
        self.on_submit = Some(f);
        self
    }

    pub fn on_key(mut self, f: KeyHandler) -> Self {
        self.on_key = Some(f);
        self
    }

    pub fn on_paste(mut self, f: PasteHandler) -> Self {
        self.on_paste = Some(f);
        self
    }

    pub fn on_drop_image(mut self, f: ClickHandler) -> Self {
        self.on_drop_image = Some(f);
        self
    }

    pub fn record(mut self, label: &'static str, f: ClickHandler) -> Self {
        self.record = Some((label, f));
        self
    }
}

impl RenderOnce for AddBox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let thumb = self.image.map(|shot| {
            let (h, on_hover) = motion::hover("add-box-image", window, cx);
            let drop = self.on_drop_image;
            div().flex().mb(theme::s8()).child(
                div()
                    .id("add-box-image")
                    .h(theme::add_thumb_height())
                    .rounded(theme::r_ctl())
                    .border(line)
                    .border_color(theme::mix(pal.line_strong, pal.muted, h * 0.6))
                    .overflow_hidden()
                    .cursor_pointer()
                    .on_hover(on_hover)
                    .tooltip(move |_, cx| tooltip_view("Click to remove the image", None, pal, cx))
                    .when_some(drop, |el, f| el.on_click(move |ev, w, cx| f(ev, w, cx)))
                    .child(
                        img(shot)
                            .h(theme::add_thumb_height())
                            .object_fit(ObjectFit::Contain),
                    ),
            )
        });
        let submit = self.on_submit.map(Rc::new);
        let on_key = self.on_key;
        let on_paste = self.on_paste;
        let record = self.record.map(|(label, f)| {
            div().flex().justify_end().mt(theme::s8()).child(
                Button::new("add-box-record", label, pal)
                    .kind(ButtonKind::Quiet)
                    .tooltip("Record a voice memo into this note", None)
                    .on_click(move |e, w, cx| f(e, w, cx)),
            )
        });
        div()
            .w_full()
            .flex()
            .flex_col()
            .when_some(thumb, |el, t| el.child(t))
            .child(
                div()
                    .id("add-box")
                    .w_full()
                    .px(theme::add_box_pad_x())
                    .py(theme::add_box_pad_y())
                    .rounded(theme::r_row())
                    .bg(pal.well)
                    .border(line)
                    .border_color(pal.line)
                    .text_token(theme::BODY)
                    .text_color(pal.text)
                    // Enter adds the entry, before the input would break the line.
                    .when_some(submit, |el, f| {
                        el.capture_action(move |a: &Enter, w, cx| {
                            if !a.secondary {
                                cx.stop_propagation();
                                f(&gpui::ClickEvent::default(), w, cx);
                            }
                        })
                    })
                    .when_some(on_paste, |el, f| {
                        el.capture_action(move |_: &Paste, w, cx| {
                            if f(w, cx) {
                                cx.stop_propagation();
                            }
                        })
                    })
                    .when_some(on_key, |el, f| {
                        el.capture_key_down(move |ev, w, cx| {
                            if f(ev, w, cx) {
                                cx.stop_propagation();
                            }
                        })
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
            .when_some(record, |el, r| el.child(r))
    }
}

/// A `float` menu of actions (the note page's `…`), rows as in the profile menu.
#[derive(IntoElement)]
pub struct ActionMenu {
    id: SharedString,
    palette: Palette,
    items: Vec<String>,
    on_select: Option<IndexHandler>,
    keyboard: bool,
}

impl ActionMenu {
    pub fn new(id: impl Into<SharedString>, palette: Palette, items: Vec<String>) -> Self {
        Self {
            id: id.into(),
            palette,
            items,
            on_select: None,
            keyboard: false,
        }
    }

    pub fn keyboard(mut self) -> Self {
        self.keyboard = true;
        self
    }

    pub fn on_select(mut self, f: IndexHandler) -> Self {
        self.on_select = Some(f);
        self
    }
}

impl RenderOnce for ActionMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let mut list = float_panel(pal, window)
            .id(ElementId::Name(self.id.clone()))
            .w(theme::menu_width())
            .p(theme::menu_pad())
            .flex()
            .flex_col()
            .on_click(|_, _, cx| cx.stop_propagation());
        for (i, label) in self.items.into_iter().enumerate() {
            let rid = ElementId::Name(format!("{}-{i}", self.id).into());
            let (h, on_hover) = motion::hover(rid.clone(), window, cx);
            let cb = self.on_select.clone();
            list = list.child(
                div()
                    .id(rid)
                    .h(theme::menu_row_height())
                    .flex_shrink_0()
                    .px(theme::s12())
                    .rounded(theme::r_ctl())
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
                    .text_token(theme::SMALL)
                    .text_color(theme::mix(pal.muted, pal.text, h.max(0.6)))
                    .when(self.keyboard && cb.is_some(), |el| {
                        super::keyboard_target(el, pal, window)
                    })
                    .on_hover(on_hover)
                    .when_some(cb, |el, cb| {
                        el.on_click(move |_, w, cx| {
                            cx.stop_propagation();
                            cb(&i, w, cx)
                        })
                    })
                    .child(SharedString::from(label)),
            );
        }
        list
    }
}
