//! The Clipboard view's grid: copied pictures newest first under day headings, and, for
//! the one picked, a line of actions above the grid (no side panel: the design).

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ObjectFit, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, Window, div, img,
    prelude::FluentBuilder, px,
};

use crate::components::{Button, ButtonKind};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipAction {
    MarkUp,
    Copy,
    Remove,
    Undo,
}

pub struct ClipTile {
    pub name: String,
    pub thumb: PathBuf,
    pub when: String,
    pub day: SharedString,
    pub selected: bool,
}

type PickHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type ActionHandler = Rc<dyn Fn(&ClipAction, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ClipGrid {
    palette: Palette,
    tiles: Vec<ClipTile>,
    selected: Option<String>,
    said: Option<String>,
    can_undo: bool,
    on_pick: Option<PickHandler>,
    on_action: Option<ActionHandler>,
}

impl ClipGrid {
    pub fn new(palette: Palette, tiles: Vec<ClipTile>) -> Self {
        Self {
            palette,
            tiles,
            selected: None,
            said: None,
            can_undo: false,
            on_pick: None,
            on_action: None,
        }
    }
    /// The picked picture's line, such as "Copied at 14:02".
    pub fn selected(mut self, line: Option<String>) -> Self {
        self.selected = line;
        self
    }
    pub fn said(mut self, said: Option<String>) -> Self {
        self.said = said;
        self
    }
    pub fn can_undo(mut self, can: bool) -> Self {
        self.can_undo = can;
        self
    }
    pub fn on_pick(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
    pub fn on_action(mut self, f: impl Fn(&ClipAction, &mut Window, &mut App) + 'static) -> Self {
        self.on_action = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for ClipGrid {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let act = self.on_action.clone();
        let button = |id: &'static str, label: &'static str, kind: ButtonKind, a: ClipAction| {
            let f = act.clone();
            Button::new(id, label, pal)
                .kind(kind)
                .when_some(f, |b, f| b.on_click(move |_, w, cx| f(&a, w, cx)))
        };

        // The line above the grid: the picked picture's actions, or what just happened.
        let mut bar = div()
            .w_full()
            .min_h(theme::r(36.0))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(theme::s8())
            .text_token(theme::BODY)
            .text_color(pal.muted);
        if let Some(line) = &self.selected {
            bar = bar
                .child(
                    div()
                        .mr(theme::s8())
                        .text_color(pal.text)
                        .child(SharedString::from(line.clone())),
                )
                .child(button(
                    "clip-markup",
                    "Mark up",
                    ButtonKind::Main,
                    ClipAction::MarkUp,
                ))
                .child(button(
                    "clip-copy",
                    "Copy again",
                    ButtonKind::Default,
                    ClipAction::Copy,
                ))
                .child(button(
                    "clip-remove",
                    "Remove",
                    ButtonKind::Quiet,
                    ClipAction::Remove,
                ));
        } else if let Some(s) = &self.said {
            bar = bar.child(SharedString::from(s.clone()));
            if self.can_undo {
                bar = bar.child(button(
                    "clip-undo",
                    "Undo",
                    ButtonKind::Quiet,
                    ClipAction::Undo,
                ));
            }
        } else {
            bar = bar.child("Pick a picture to mark it up, copy it again or remove it.");
        }

        let mut col = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::s16())
            .child(bar);
        let mut day: Option<SharedString> = None;
        let mut grid = div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(theme::s12());
        for (i, t) in self.tiles.into_iter().enumerate() {
            if day.as_ref() != Some(&t.day) {
                if day.is_some() {
                    col = col.child(grid);
                    grid = div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(theme::s12());
                }
                col = col.child(
                    div()
                        .text_token(theme::SMALL_MEDIUM)
                        .text_color(pal.muted)
                        .child(t.day.clone()),
                );
                day = Some(t.day.clone());
            }
            let f = self.on_pick.clone();
            let name = t.name.clone();
            grid = grid.child(
                div()
                    .id(ElementId::NamedInteger("clip".into(), i as u64))
                    .w(px(232.))
                    .h(px(146.))
                    .rounded(theme::r_card())
                    .overflow_hidden()
                    .cursor_pointer()
                    .border(if t.selected {
                        px(2.)
                    } else {
                        theme::hairline(window)
                    })
                    .border_color(if t.selected {
                        pal.accent
                    } else {
                        pal.line_strong
                    })
                    .bg(pal.surface_hi)
                    .child(img(t.thumb).size_full().object_fit(ObjectFit::Cover))
                    .tooltip({
                        let when = t.when.clone();
                        move |_, cx| crate::components::tooltip_view(&when, None, pal, cx)
                    })
                    .when_some(f, |el, f| el.on_click(move |_, w, cx| f(&name, w, cx))),
            );
        }
        if day.is_some() {
            col = col.child(grid);
        }
        col
    }
}
