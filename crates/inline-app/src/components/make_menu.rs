//! What the Inline name opens: one place to make anything new, each with a line that says
//! what it is, so a board, a profile and a project are told apart before you make one.

use std::rc::Rc;

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, svg,
};

use crate::components::title_bar::kind_icon;
use crate::components::{float_panel, motion};
use crate::tabs::Kind;
use crate::theme::{self, Palette, TextStyled};

/// One thing to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Make {
    Note,
    Board,
    Profile,
    Project,
}

impl Make {
    pub const ALL: [Make; 4] = [Make::Note, Make::Board, Make::Profile, Make::Project];

    pub fn title(self) -> &'static str {
        match self {
            Make::Note => "New note",
            Make::Board => "New board",
            Make::Profile => "New profile",
            Make::Project => "New project",
        }
    }

    /// What it is, in a line.
    pub fn sentence(self) -> &'static str {
        match self {
            Make::Note => "Words, links and pictures to keep.",
            Make::Board => "A canvas to lay pictures and ideas out on.",
            Make::Profile => "How you like something done. Your agents follow it too.",
            Make::Project => "A folder you work in, with its own profiles and board.",
        }
    }

    /// The Go to anything shortcut that makes it, when there is one.
    pub fn bang(self) -> Option<&'static str> {
        match self {
            Make::Note => Some("!n"),
            Make::Board => Some("!b"),
            Make::Profile => Some("!p"),
            Make::Project => None,
        }
    }

    pub fn kind(self) -> Kind {
        match self {
            Make::Note => Kind::Notes,
            Make::Board => Kind::Boards,
            Make::Profile => Kind::Profiles,
            Make::Project => Kind::Projects,
        }
    }
}

type PickHandler = Rc<dyn Fn(&Make, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct MakeMenu {
    palette: Palette,
    on_pick: Option<PickHandler>,
}

impl MakeMenu {
    pub fn new(palette: Palette) -> Self {
        Self {
            palette,
            on_pick: None,
        }
    }

    pub fn on_pick(mut self, f: impl Fn(&Make, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
}

/// Design px.
pub const MAKE_MENU_PX: f32 = 340.0;

impl RenderOnce for MakeMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let mut list = float_panel(pal, window)
            .id("make-menu")
            .w(theme::r(MAKE_MENU_PX))
            .p(theme::menu_pad())
            .flex()
            .flex_col()
            .on_click(|_, _, cx| cx.stop_propagation());
        for make in Make::ALL {
            let rid = ElementId::Name(format!("make-{}", make.title()).into());
            let (h, on_hover) = motion::hover(rid.clone(), window, cx);
            let cb = self.on_pick.clone();
            list = list.child(
                div()
                    .id(rid)
                    .w_full()
                    .px(theme::s12())
                    .py(theme::s8())
                    .rounded(theme::r_ctl())
                    .flex()
                    .items_start()
                    .gap(theme::s12())
                    .cursor_pointer()
                    .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
                    .on_hover(on_hover)
                    .when_some(cb, |el, cb| {
                        el.on_click(move |_, w, cx| {
                            cx.stop_propagation();
                            cb(&make, w, cx)
                        })
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .mt(theme::r(2.0))
                            .size(theme::r(30.0))
                            .rounded(theme::r_ctl())
                            .bg(pal.well)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path(kind_icon(make.kind()))
                                    .size(theme::icon_small())
                                    .text_color(theme::mix(pal.muted, pal.text, h)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s8())
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .text_token(theme::SMALL_MEDIUM)
                                            .text_color(pal.text)
                                            .child(make.title()),
                                    )
                                    .when_some(make.bang(), |el, b| {
                                        el.child(
                                            div()
                                                .flex_shrink_0()
                                                .text_token(theme::SMALL)
                                                .text_color(pal.muted)
                                                .child(SharedString::from(b)),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_token(theme::SMALL)
                                    .text_color(pal.muted)
                                    .child(make.sentence()),
                            ),
                    ),
            );
        }
        list
    }
}
