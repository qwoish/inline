//! The right-click menu, the same everywhere: what you clicked on at the
//! top, then what you can do with it, each with its icon and, at the right, its keys.

use std::path::PathBuf;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, StyledImage, Window, div,
    prelude::FluentBuilder, svg,
};

use crate::components::{IndexHandler, float_panel, keyboard_target, motion};
use crate::theme::{self, Palette, TextStyled};

/// One thing to pick.
#[derive(Debug, Clone, Default)]
pub struct MenuItem {
    label: String,
    icon: Option<&'static str>,
    /// Its keys, or a number, at the right.
    hint: Option<String>,
    danger: bool,
    /// A line over it, to set it apart.
    apart: bool,
}

impl MenuItem {
    pub fn new(icon: &'static str, label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: Some(icon),
            ..Self::default()
        }
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn apart(mut self) -> Self {
        self.apart = true;
        self
    }
}

impl From<String> for MenuItem {
    fn from(label: String) -> Self {
        Self {
            label,
            ..Self::default()
        }
    }
}

/// What the menu is about: its picture or icon, and its name.
#[derive(Debug, Clone)]
pub struct MenuTitle {
    pub picture: Option<PathBuf>,
    pub icon: Option<&'static str>,
    pub name: String,
}

#[derive(IntoElement)]
pub struct ActionMenu {
    id: SharedString,
    palette: Palette,
    title: Option<MenuTitle>,
    items: Vec<MenuItem>,
    on_select: Option<IndexHandler>,
    keyboard: bool,
}

/// Design px. The line that sets an item apart, with the room round it.
const APART_PX: f32 = 9.0;
/// The picture beside the name.
const PICTURE_PX: f32 = 20.0;

impl ActionMenu {
    pub fn new<T: Into<MenuItem>>(
        id: impl Into<SharedString>,
        palette: Palette,
        items: Vec<T>,
    ) -> Self {
        Self {
            id: id.into(),
            palette,
            title: None,
            items: items.into_iter().map(Into::into).collect(),
            on_select: None,
            keyboard: false,
        }
    }

    pub fn title(mut self, title: Option<MenuTitle>) -> Self {
        self.title = title;
        self
    }

    pub fn keyboard(mut self) -> Self {
        self.keyboard = true;
        self
    }

    pub fn on_select(mut self, f: IndexHandler) -> Self {
        self.on_select = Some(f);
        self
    }

    /// How tall it is, in rows, so it can be kept inside the window.
    pub fn rows(&self) -> usize {
        let lines = self.apart_lines() as f32 * APART_PX / theme::MENU_ROW_PX;
        self.items.len() + usize::from(self.title.is_some()) + lines.ceil() as usize
    }

    fn apart_lines(&self) -> usize {
        self.items.iter().skip(1).filter(|i| i.apart).count()
    }

    fn head(&self, title: MenuTitle, window: &Window) -> AnyElement {
        let pal = self.palette;
        let lead = match (title.picture, title.icon) {
            (Some(p), _) => Some(
                div()
                    .flex_shrink_0()
                    .size(theme::r(PICTURE_PX))
                    .rounded(theme::r(5.0))
                    .overflow_hidden()
                    .child(
                        crate::pictures::small(p)
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    )
                    .into_any_element(),
            ),
            (None, Some(i)) => Some(
                svg()
                    .path(i)
                    .size(theme::icon_small())
                    .flex_shrink_0()
                    .text_color(pal.text)
                    .into_any_element(),
            ),
            _ => None,
        };
        // A no-wrap line keeps its first measure, so it's cut to the room it has here.
        let taken = if lead.is_some() { 30.0 } else { 0.0 };
        let room = theme::MENU_PX - 12.0 - 24.0 - taken;
        let name = theme::cut_to(&title.name, theme::SMALL_MEDIUM, room, window);
        div()
            .h(theme::menu_row_height())
            .flex_shrink_0()
            .px(theme::s12())
            .flex()
            .items_center()
            .gap(theme::r(10.0))
            .text_token(theme::SMALL_MEDIUM)
            .text_color(pal.text)
            .children(lead)
            .child(SharedString::from(name))
            .into_any_element()
    }
}

impl RenderOnce for ActionMenu {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let title = self.title.take();
        // A key named after its item never runs into it: the menu grows by what it needs.
        let wide = self.items.iter().filter_map(|i| {
            let hint = theme::text_width(i.hint.as_deref()?, theme::TINY, window);
            let icon = if i.icon.is_some() { 30.0 } else { 0.0 };
            Some(theme::text_width(&i.label, theme::SMALL, window) + icon + hint + 52.0)
        });
        let wide = wide.fold(theme::MENU_PX, f32::max);
        let head = title.map(|t| self.head(t, window));
        let mut list = float_panel(pal, window)
            .id(ElementId::Name(self.id.clone()))
            .w(theme::r(wide))
            .p(theme::menu_pad())
            .flex()
            .flex_col()
            .on_click(|_, _, cx| cx.stop_propagation())
            .children(head);
        for (i, item) in self.items.into_iter().enumerate() {
            if item.apart && i > 0 {
                list = list.child(
                    div()
                        .flex_shrink_0()
                        .my(theme::s4())
                        .mx(theme::s12())
                        .h(theme::r(1.0))
                        .bg(pal.line),
                );
            }
            let rid = ElementId::Name(format!("{}-{i}", self.id).into());
            let (h, on_hover) = motion::hover(rid.clone(), window, cx);
            let cb = self.on_select.clone();
            let ink = if item.danger {
                pal.danger
            } else {
                theme::mix(pal.ink, pal.text, h)
            };
            let icon_ink = if item.danger {
                pal.danger
            } else {
                theme::mix(pal.muted, pal.text, h)
            };
            list = list.child(
                div()
                    .id(rid)
                    .relative()
                    .h(theme::menu_row_height())
                    .flex_shrink_0()
                    .px(theme::s12())
                    .rounded(theme::r_ctl())
                    .flex()
                    .items_center()
                    .gap(theme::r(10.0))
                    .cursor_pointer()
                    .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
                    .text_token(theme::SMALL)
                    .text_color(ink)
                    .when(self.keyboard && cb.is_some(), |el| {
                        keyboard_target(el, pal, window)
                    })
                    .on_hover(on_hover)
                    .when_some(cb, |el, cb| {
                        el.on_click(move |_, w, cx| {
                            cx.stop_propagation();
                            cb(&i, w, cx)
                        })
                    })
                    .when_some(item.icon, |el, path| {
                        el.child(
                            svg()
                                .path(path)
                                .size(theme::icon_small())
                                .flex_shrink_0()
                                .text_color(icon_ink),
                        )
                    })
                    .child(SharedString::from(item.label))
                    .when_some(item.hint, |el, hint| {
                        el.child(
                            div()
                                .absolute()
                                .right(theme::s12())
                                .text_token(theme::TINY)
                                .text_color(pal.muted)
                                .child(SharedString::from(hint)),
                        )
                    }),
            );
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_knows_how_tall_it_is() {
        let pal = theme::ThemeMode::Night.palette();
        let plain = ActionMenu::new("m", pal, vec!["One".to_string(), "Two".to_string()]);
        assert_eq!(plain.rows(), 2);
        let full = ActionMenu::new(
            "m",
            pal,
            vec![
                MenuItem::new("a", "One").apart(),
                MenuItem::new("b", "Two").apart(),
            ],
        )
        .title(Some(MenuTitle {
            picture: None,
            icon: None,
            name: "What".into(),
        }));
        assert_eq!(full.rows(), 4);
    }
}
