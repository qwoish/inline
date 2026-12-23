//! Making things: the menu under the Inline name, the `!n`, `!b` and `!p` rows in Go to
//! anything, and naming a new profile.

use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, ParentElement, Styled, Subscription,
    Window, div,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::NewNote;

use super::MainWindow;
use crate::components::{How, Make, MakeMenu, dismiss_layer, motion, name_panel};
use crate::tabs::{Address, ProfileView};
use crate::theme;

#[derive(Default)]
pub(super) struct MakeUi {
    /// The menu under the Inline name is open.
    pub open: bool,
    /// A new profile's name being typed.
    naming: Option<(Entity<InputState>, Subscription)>,
}

/// A profile's name on disk from the words it was given: `Photography and film` →
/// `photography-and-film`.
pub(super) fn profile_slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

impl MainWindow {
    pub(super) fn toggle_make_menu(&mut self, cx: &mut Context<Self>) {
        let open = !self.make.open;
        self.close_floats();
        self.close_settings(cx);
        self.make.open = open;
        cx.notify();
    }

    /// A new profile's name is being typed.
    pub(super) fn make_is_naming(&self) -> bool {
        self.make.naming.is_some()
    }

    /// Makes one, named or not, and opens it.
    pub(super) fn make_new(
        &mut self,
        what: Make,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.make.open = false;
        self.shell.own.adding_to = None;
        let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        match (what, name) {
            (Make::Note, None) => self.new_note(None, window, cx),
            (Make::Note, Some(title)) => {
                let made = self.vault.add_note(NewNote {
                    title: Some(title),
                    ..Default::default()
                });
                match made {
                    Ok(saved) => {
                        self.reload_from_vault(cx);
                        self.go_to(&Address::Note(saved.id), How::Here, window, cx);
                    }
                    Err(e) => self.push_toast(e.to_string(), None, None, cx),
                }
            }
            (Make::Board, None) => self.new_board(window, cx),
            (Make::Board, Some(title)) => match self.vault.new_board(&title, None, None) {
                Ok(b) => {
                    self.refresh_board_list();
                    self.go_to(&Address::Board(b.slug), How::Here, window, cx);
                }
                Err(e) => self.push_toast(e.to_string(), None, None, cx),
            },
            (Make::Profile, None) => self.start_naming_profile(window, cx),
            (Make::Profile, Some(title)) => self.new_profile_named(&title, window, cx),
            (Make::Project, _) => self.browse_project_folders(window, cx),
        }
        cx.notify();
    }

    fn start_naming_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_floats();
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Name the profile, like Photography")
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        let sub = cx.subscribe_in(
            &input,
            window,
            |this, input, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    let title = input.read(cx).value().trim().to_string();
                    this.make.naming = None;
                    if !title.is_empty() {
                        this.new_profile_named(&title, window, cx);
                    }
                    this.focus_handle.focus(window);
                    cx.notify();
                }
            },
        );
        self.make.naming = Some((input, sub));
        cx.notify();
    }

    fn new_profile_named(&mut self, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        let base = profile_slug(title);
        if base.is_empty() {
            self.push_toast(
                "A profile's name needs a letter or a digit.".into(),
                None,
                None,
                cx,
            );
            return;
        }
        // Another profile may have the name already: the next free one.
        let mut name = base.clone();
        let mut n = 2;
        while self.vault.profile_exists(&name) {
            name = format!("{base}-{n}");
            n += 1;
        }
        let when = format!("Anything about {title}.");
        match self.vault.new_profile(&name, &when, Some(title), &[]) {
            Ok(_) => {
                self.reload_from_vault(cx);
                let at = Address::Profile(name, ProfileView::Guide);
                self.go_to(&at, How::Here, window, cx);
                self.made_for_category(&at, cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    pub(super) fn render_profile_naming(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (input, _) = self.make.naming.as_ref()?;
        Some(name_panel(
            self.theme_mode.palette(),
            input,
            cx.listener(|this, _, window, cx| {
                this.make.naming = None;
                this.focus_handle.focus(window);
                cx.notify();
            }),
            window,
        ))
    }

    /// The menu, hanging under the Inline name.
    pub(super) fn render_make_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use gpui::AnimationExt;
        if !self.make.open {
            return None;
        }
        let menu = MakeMenu::new(self.theme_mode.palette()).on_pick(
            cx.listener(|this, what: &Make, window, cx| this.make_new(*what, None, window, cx)),
        );
        let placed = div()
            .absolute()
            .top(theme::title_bar_height())
            .left(theme::s8())
            .child(menu)
            .with_animation(
                "make-menu-in",
                motion::animation(theme::T_FLOAT_MS, cx),
                |el, t| el.opacity(t).mt(theme::r(-4.0 * (1.0 - t))),
            )
            .into_any_element();
        let _ = window;
        Some(dismiss_layer(
            "make-menu-layer",
            placed,
            cx.listener(|this, _, _, cx| {
                this.make.open = false;
                cx.notify();
            }),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::profile_slug;

    #[test]
    fn a_profile_is_named_from_its_words() {
        assert_eq!(profile_slug("Photography and film"), "photography-and-film");
        assert_eq!(profile_slug("  3D & Rendering! "), "3d-rendering");
        assert_eq!(profile_slug("¿?"), "");
    }
}
