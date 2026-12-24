//! What goes with what: a project's profiles, the projects a profile is read in, where a board
//! belongs, and a project's own references. Each is changed where you look at it.

use std::path::PathBuf;

use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};
use inline_core::{ImageInput, Target};

use super::gallery::{is_image_file, name_of};
use super::shell::MenuFor;
use super::{ActivePage, MainWindow};
use crate::assets;
use crate::components::action_menu::MenuItem;
use crate::components::{Button, ButtonKind, guide_width, kept_part};
use crate::tabs::{Address, ProfileView};
use crate::theme;

/// What a project's Add offers.
pub(super) const ADD_TO_PROJECT: [&str; 3] = ["Reference", "Board", "Profile"];

/// One thing a place can be tied to.
pub(super) struct Choice {
    /// `profile:<name>` or `project:<name>`; nothing for a board that belongs to nothing.
    to: Option<Target>,
    pub(super) name: String,
    pub(super) on: bool,
}

impl MainWindow {
    /// Every profile but Main, which is always read, with the profile it's inside before it.
    fn profile_choices(&self, on: &[String]) -> Vec<Choice> {
        let all = &self.page.switcher;
        all.iter()
            .filter(|p| p.name != "main")
            .map(|p| {
                let inside = p
                    .name
                    .rsplit_once('/')
                    .and_then(|(up, _)| all.iter().find(|q| q.name == up))
                    .map_or_else(String::new, |q| format!("{} / ", q.title));
                Choice {
                    to: Some(Target::Profile(p.name.clone())),
                    name: format!("{inside}{}", p.title),
                    on: on.contains(&p.name),
                }
            })
            .collect()
    }

    fn project_choices(&self, on: impl Fn(&inline_core::Project) -> bool) -> Vec<Choice> {
        self.projects_cache
            .iter()
            .map(|p| Choice {
                to: Some(Target::Project(p.name.clone())),
                name: p.title(),
                on: on(p),
            })
            .collect()
    }

    /// What the menu lists, in its order.
    pub(super) fn link_choices(&self, of: &MenuFor) -> Vec<Choice> {
        match of {
            MenuFor::EditorProfiles => self
                .project_editor
                .as_ref()
                .map_or_else(Vec::new, |e| self.profile_choices(&e.profiles)),
            MenuFor::Links(Address::Project(name, _)) => {
                let project = self.projects_cache.iter().find(|p| p.name == *name);
                project.map_or_else(Vec::new, |p| self.profile_choices(&p.profiles()))
            }
            MenuFor::Links(Address::Profile(name, _)) => {
                self.project_choices(|p| p.profiles().contains(name))
            }
            MenuFor::Links(Address::Board(slug)) => {
                let board = self.boards.list.iter().find(|b| b.slug == *slug);
                let about = board.and_then(|b| b.about.clone());
                let mut out = vec![Choice {
                    to: None,
                    name: "Nothing".into(),
                    on: about.is_none(),
                }];
                out.extend(self.project_choices(|_| false));
                out.extend(self.profile_choices(&[]));
                for c in &mut out[1..] {
                    c.on = c.to.as_ref().map(|t| t.to_string()) == about;
                }
                out
            }
            _ => Vec::new(),
        }
    }

    /// Whether there's anything to tie this place to.
    pub(super) fn can_link(&self, a: &Address) -> bool {
        match a {
            Address::Project(..) => self.page.switcher.iter().any(|p| p.name != "main"),
            // Every agent reads Main, in every project.
            Address::Profile(name, _) => name != "main" && !self.projects_cache.is_empty(),
            Address::Board(_) => true,
            _ => false,
        }
    }

    /// The line of a place's right-click menu that opens what it's tied to.
    pub(super) fn links_item(&self, of: &MenuFor) -> MenuItem {
        let kind = |a: &Address| match a {
            Address::Project(..) => (assets::PROFILES, "Choose its profiles"),
            Address::Profile(..) => (assets::PROJECTS, "Choose its projects"),
            _ => (assets::PROJECTS, "Choose where it belongs"),
        };
        let (icon, says) = match of {
            MenuFor::Place(a) => kind(a),
            MenuFor::Side(Some(key)) => Address::parse(key).as_ref().map_or(("", ""), kind),
            MenuFor::Tab(i) => {
                let tab = self.shell.tabs.all().get(*i);
                tab.map_or(("", ""), |t| kind(t.here()))
            }
            _ => ("", ""),
        };
        MenuItem::new(icon, says)
    }

    /// Ties it, or unties it when it's tied already.
    pub(super) fn pick_link_choice(&mut self, of: &MenuFor, at: usize, cx: &mut Context<Self>) {
        let Some(choice) = self.link_choices(of).into_iter().nth(at) else {
            return;
        };
        match (of, &choice.to) {
            (MenuFor::EditorProfiles, Some(Target::Profile(name))) => {
                self.editor_profile(name, !choice.on, cx)
            }
            (MenuFor::Links(Address::Project(project, _)), Some(Target::Profile(profile)))
            | (MenuFor::Links(Address::Profile(profile, _)), Some(Target::Project(project))) => {
                let r = self.vault.link_profile(project, profile, !choice.on);
                self.saved(r, cx);
            }
            (MenuFor::Links(Address::Board(slug)), _) => {
                self.link_board(slug, choice.to, choice.on, cx)
            }
            _ => {}
        }
    }

    fn link_board(&mut self, slug: &str, to: Option<Target>, on: bool, cx: &mut Context<Self>) {
        if on {
            return;
        }
        let about = to.as_ref().map(|t| t.to_string());
        match self.vault.link_board(slug, about.as_deref()) {
            Ok((b, op)) => {
                self.reload_from_vault(cx);
                self.reload_boards(cx);
                let mut says = match &to {
                    Some(t) => format!("{} belongs to {}", b.title, self.vault.about_label(t)),
                    None => format!("{} belongs to nothing now", b.title),
                };
                if to.is_some() && !b.shared {
                    says.push_str(". It's private, so agents don't see it");
                }
                self.push_toast(says, Some("Undo".into()), Some(op), cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    /// A small button that opens what a place is tied to, right where it's pressed.
    fn choose_button(&self, id: &'static str, of: Address, cx: &mut Context<Self>) -> AnyElement {
        Button::new(id, "Choose", self.theme_mode.palette())
            .keyboard()
            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                this.keyboard_focus = false;
                this.open_menu_at(MenuFor::Links(of.clone()), ev.position());
                cx.notify();
            }))
            .into_any_element()
    }

    fn few_words(&self, says: &'static str) -> AnyElement {
        use crate::theme::TextStyled;
        div()
            .text_token(theme::BODY)
            .text_color(self.theme_mode.palette().muted)
            .child(says)
            .into_any_element()
    }

    /// On a project: the profiles agents are told to load here.
    pub(super) fn reads_part(
        &self,
        name: &str,
        tiles: Vec<AnyElement>,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let of = Address::Project(name.into(), false);
        let choose = self
            .can_link(&of)
            .then(|| self.choose_button("project-choose-profiles", of, cx));
        let tiles = crate::components::grid(
            tiles,
            theme::PAPER_CARD_PX * 0.8,
            width,
            theme::PAPER_GAP_PX,
            false,
        );
        kept_part(
            "Agents here also read",
            "Main always, and the profiles you choose for this project.",
            choose,
            self.theme_mode.palette(),
            tiles.into_any_element(),
        )
    }

    /// On a project: the boards that belong to it.
    pub(super) fn boards_part(&self, name: &str, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let about = format!("project:{name}");
        let new = {
            let about = about.clone();
            Button::new("project-new-board", "New board", self.theme_mode.palette())
                .keyboard()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.keyboard_focus = false;
                    this.new_board_for(Some(about.clone()), window, cx)
                }))
                .into_any_element()
        };
        let body = self.board_tiles(&about, width, cx).unwrap_or_else(|| {
            self.few_words("None yet. The Board tab makes one with its pictures on it.")
        });
        kept_part(
            "Boards",
            "To give it one you have already, right-click that board.",
            Some(new),
            self.theme_mode.palette(),
            body,
        )
    }

    /// On a profile: the projects whose agents are told to load it.
    pub(super) fn read_in_part(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let name = &self.page.profile_name;
        let of = Address::Profile(name.clone(), ProfileView::Guide);
        if !self.can_link(&of) {
            return None;
        }
        let tiles: Vec<AnyElement> = self
            .projects_cache
            .iter()
            .filter(|p| p.profiles().contains(name))
            .map(|p| {
                let at = Address::Project(p.name.clone(), false);
                let says = p.purpose().unwrap_or_default();
                self.place_card("read-in", at, p.title(), says, cx)
            })
            .collect();
        let body = if tiles.is_empty() {
            self.few_words("None yet. Agents still find it on their own when the work fits.")
        } else {
            crate::components::grid(
                tiles,
                theme::PAPER_CARD_PX,
                guide_width(window),
                theme::PAPER_GAP_PX,
                false,
            )
            .into_any_element()
        };
        Some(kept_part(
            "Projects that read this",
            "Agents working in these are told to load it.",
            Some(self.choose_button("profile-choose-projects", of, cx)),
            self.theme_mode.palette(),
            body,
        ))
    }

    // ---- A project's references ------------------------------------------------------------

    pub(super) fn add_to_project(
        &mut self,
        what: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keyboard_focus = false;
        let (ActivePage::Project(name) | ActivePage::ProjectAgent(name)) = &self.active_page else {
            return;
        };
        let name = name.clone();
        match what {
            0 => self.browse_project_pictures(window, cx),
            1 => self.new_board_for(Some(format!("project:{name}")), window, cx),
            _ => {
                let under = self.profile_add_anchor.get();
                let at = under.map(|b| gpui::point(b.left(), b.bottom()));
                let of = MenuFor::Links(Address::Project(name, false));
                self.open_menu_at(of, at.unwrap_or_default());
                cx.notify();
            }
        }
    }

    pub(super) fn browse_project_pictures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.file_picker_allowed {
            return;
        }
        let page = self.active_page.clone();
        let reply = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Choose files".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = reply.await;
            let _ = this.update_in(cx, |view, window, cx| match picked {
                Ok(Ok(Some(paths))) if view.active_page == page => {
                    if !view.add_project_pictures(&paths, window, cx) {
                        view.push_toast(
                            "Pick a PNG, JPG, GIF or WebP picture. Clips go in a profile's References."
                                .into(),
                            None,
                            None,
                            cx,
                        );
                    }
                }
                Ok(Err(e)) => {
                    view.push_toast(format!("Windows couldn't pick a file: {e}"), None, None, cx)
                }
                _ => {}
            });
        })
        .detach();
    }

    /// Pictures dropped on a project's page or picked for it. False when none of them is one.
    pub(super) fn add_project_pictures(
        &mut self,
        files: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pictures: Vec<(String, ImageInput)> = files
            .iter()
            .filter(|p| is_image_file(p))
            .map(|p| (name_of(p), ImageInput::Path(p.clone())))
            .collect();
        !pictures.is_empty() && self.keep_for_project(pictures, window, cx)
    }

    /// Keeps pictures as this project's references. Agents see them, like a profile's.
    pub(super) fn keep_for_project(
        &mut self,
        pictures: Vec<(String, ImageInput)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (ActivePage::Project(name) | ActivePage::ProjectAgent(name)) = &self.active_page else {
            return false;
        };
        let project = name.clone();
        let title = self.vault.about_label(&Target::Project(project.clone()));
        let vault = self.vault.clone();
        cx.spawn_in(window, async move |this, cx| {
            let made = cx.background_executor().spawn(async move {
                let mut made = Vec::new();
                for (name, image) in pictures {
                    made.push(vault.add_project_reference(&project, &name, image));
                }
                made
            });
            let made = made.await;
            let _ = this.update(cx, |view, cx| {
                view.reload_from_vault(cx);
                view.ensure_saved_thumbs(cx);
                let (kept, failed): (Vec<_>, Vec<_>) = made.into_iter().partition(|r| r.is_ok());
                let mut kept = kept.into_iter().flatten();
                match (kept.next(), kept.count()) {
                    (Some(one), 0) => view.push_toast(
                        format!("Added to {title}"),
                        one.op.as_ref().map(|_| "Undo".to_string()),
                        one.op,
                        cx,
                    ),
                    (Some(_), more) => {
                        view.push_toast(format!("Added {} to {title}", more + 1), None, None, cx)
                    }
                    _ => {}
                }
                if let Some(Err(e)) = failed.into_iter().next() {
                    view.push_toast(e.to_string(), None, None, cx);
                }
            });
        })
        .detach();
        true
    }

    /// Where a project's first picture goes: what references are for, and the button.
    pub(super) fn no_project_pictures(&self, cx: &mut Context<Self>) -> AnyElement {
        use crate::theme::TextStyled;
        let pal = self.theme_mode.palette();
        div()
            .w_full()
            .p(theme::s24())
            .flex()
            .flex_col()
            .items_start()
            .gap(theme::s16())
            .rounded(theme::r_card())
            .bg(pal.well)
            .border_1()
            .border_dashed()
            .border_color(pal.line_strong)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::s4())
                    .child(
                        div()
                            .text_token(theme::BODY_MEDIUM)
                            .text_color(pal.text)
                            .child("Add references"),
                    )
                    .child(
                        div()
                            .text_token(theme::BODY)
                            .text_color(pal.muted)
                            .child(
                                "Pictures of how this project should look. Agents see them when they start here, and they stand for the project in the sidebar instead of its letter. Drop them on this page, paste one, or choose files.",
                            ),
                    ),
            )
            .child(
                Button::new("project-first-pictures", "Choose files", pal)
                    .keyboard()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.keyboard_focus = false;
                        this.browse_project_pictures(window, cx)
                    })),
            )
            .into_any_element()
    }

    pub(super) fn add_pictures_button(&self, cx: &mut Context<Self>) -> AnyElement {
        Button::new(
            "project-add-pictures",
            "Add reference",
            self.theme_mode.palette(),
        )
        .keyboard()
        .kind(ButtonKind::Default)
        .on_click(cx.listener(|this, _, window, cx| {
            this.keyboard_focus = false;
            this.browse_project_pictures(window, cx)
        }))
        .into_any_element()
    }
}
