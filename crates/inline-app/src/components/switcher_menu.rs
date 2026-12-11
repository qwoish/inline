//! Profile switcher floating menu.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, svg,
};

use crate::assets;
use crate::components::focus_ring_overlay;
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone)]
pub struct SwitcherEntry {
    pub name: String,
    pub title: String,
    /// Nesting depth: 0 for top-level profiles (`main`, `ui`), 1 for children (`ui/roblox`), etc.
    pub depth: usize,
    pub is_current: bool,
    pub has_new: bool,
}

type SelectHandler = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;
type DismissHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct SwitcherMenu {
    palette: Palette,
    entries: Vec<SwitcherEntry>,
    focused_index: Option<usize>,
    on_select: Option<SelectHandler>,
    on_dismiss: Option<DismissHandler>,
}

impl SwitcherMenu {
    pub fn new(palette: Palette, entries: Vec<SwitcherEntry>) -> Self {
        Self {
            palette,
            entries,
            focused_index: None,
            on_select: None,
            on_dismiss: None,
        }
    }

    pub fn focused_index(mut self, index: Option<usize>) -> Self {
        self.focused_index = index;
        self
    }

    pub fn on_select(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }

    pub fn on_dismiss(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Box::new(f));
        self
    }
}

impl RenderOnce for SwitcherMenu {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);

        let mut panel = div()
            .id("switcher-menu-panel")
            .absolute()
            .left(theme::s3())
            .top(theme::menu_top())
            .w(theme::menu_width())
            .p(theme::menu_pad())
            .bg(pal.raised)
            .border(line)
            .border_color(pal.border_strong)
            .rounded(theme::r_float())
            .shadow(pal.shadow_float(window))
            .flex()
            .flex_col()
            // Prevent clicks inside the panel from falling through to the backdrop.
            .on_click(|_, _, cx| cx.stop_propagation());

        for (idx, entry) in self.entries.into_iter().enumerate() {
            let is_focused = self.focused_index == Some(idx);
            let pad_left = if entry.depth == 0 {
                theme::s2()
            } else {
                theme::menu_child_indent() * (entry.depth as f32)
            };
            let on_select = self.on_select.clone();
            let target_name = entry.name.clone();
            let title: SharedString = entry.title.into();

            let row = div()
                .id(("switcher-item", idx))
                .relative()
                .w_full()
                .h(theme::menu_item_height())
                .pl(pad_left)
                .pr(theme::s2())
                .rounded(theme::r_ctl())
                .flex()
                .items_center()
                .gap(theme::s2())
                .cursor_pointer()
                .hover(move |s| s.bg(pal.hover))
                .when_some(on_select, |el, cb| {
                    el.on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        cb(&target_name, window, cx);
                    })
                })
                .when(is_focused, |el| el.child(focus_ring_overlay(pal)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_token(if entry.is_current {
                            theme::UI_MEDIUM
                        } else {
                            theme::UI
                        })
                        .text_color(if entry.is_current {
                            pal.text
                        } else {
                            pal.text_muted
                        })
                        .child(title),
                )
                .when(entry.has_new, |el| {
                    el.child(
                        div()
                            .w(theme::dot_size())
                            .h(theme::dot_size())
                            .rounded(theme::r_dot())
                            .bg(pal.accent)
                            .flex_shrink_0(),
                    )
                })
                .when(entry.is_current, |el| {
                    el.child(
                        svg()
                            .path(assets::CHECK)
                            .size(theme::CTL_MD.icon())
                            .text_color(pal.text_muted)
                            .flex_shrink_0(),
                    )
                });

            panel = panel.child(row);
        }

        // Divider + New profile… (no-op in Stage 2A)
        panel = panel
            .child(div().w_full().h(line).my(theme::s1()).bg(pal.border))
            .child(menu_static_row("switcher-new-profile", "New profile…", pal))
            // Divider + Settings (no-op in Stage 2A)
            .child(div().w_full().h(line).my(theme::s1()).bg(pal.border))
            .child(menu_static_row("switcher-settings", "Settings", pal));

        // Full-window transparent backdrop to catch outside clicks.
        div()
            .id("switcher-menu-backdrop")
            .absolute()
            .inset_0()
            .when_some(self.on_dismiss, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .child(panel)
    }
}

fn menu_static_row(id: &'static str, label: &'static str, pal: Palette) -> impl IntoElement {
    div()
        .id(id)
        .w_full()
        .h(theme::menu_item_height())
        .px(theme::s2())
        .rounded(theme::r_ctl())
        .flex()
        .items_center()
        .cursor_pointer()
        .text_token(theme::UI)
        .text_color(pal.text_muted)
        .hover(move |s| s.bg(pal.hover))
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(label)
}
