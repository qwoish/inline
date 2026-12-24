//! What a right-click offers on somewhere to go, the same in the sidebar, on a tab and on a
//! page, and the box a new name is typed in.

use std::path::PathBuf;

use gpui::{AnyElement, AppContext, Context, Entity, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};

use super::MainWindow;
use super::clips::clip_id;
use super::shell::MenuPick;
use crate::platform;
use crate::tabs::Address;

/// What's being renamed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Named {
    Board(String),
    /// A note, or something saved, by its id.
    Note(String),
    Profile(String),
    Project(String),
    Recording(PathBuf),
    /// A category of the sidebar, by its key.
    Category(String),
}

pub(super) struct Renaming {
    of: Named,
    pub input: Entity<InputState>,
    _sub: Subscription,
}

fn recording(name: &str) -> PathBuf {
    platform::recordings_folder().join(format!("{name}.mp4"))
}

impl MainWindow {
    /// What this place offers besides opening it.
    pub(super) fn place_picks(&self, a: &Address) -> Vec<MenuPick> {
        let mut picks = Vec::new();
        // Home always leads, so it needs no bookmark.
        if *a != Address::Home
            && let Some(key) = a.place_key()
        {
            // A note is pinned instead.
            if !matches!(a, Address::Note(_)) {
                picks.push(MenuPick::Bookmark(!self.settings.bookmarked(&key)));
            }
            picks.push(MenuPick::PutInCategory);
        }

        if matches!(a, Address::Profile(..) | Address::Project(..)) {
            picks.push(MenuPick::NewBoard);
        }
        if self.can_link(a) {
            picks.push(MenuPick::Links);
        }
        match a {
            Address::Note(id) => {
                let pinned = self
                    .vault
                    .find_note(&format!("id:{id}"))
                    .is_ok_and(|n| n.is_pinned());
                picks.extend([
                    MenuPick::Pin(!pinned),
                    MenuPick::Rename,
                    MenuPick::OnBoard,
                    MenuPick::Delete,
                ]);
            }
            Address::Board(slug) => {
                if let Some(b) = self.boards.list.iter().find(|b| &b.slug == slug) {
                    picks.extend([
                        MenuPick::Rename,
                        MenuPick::Share(!b.shared),
                        MenuPick::Remove,
                    ]);
                }
            }
            // Main is the one every agent reads, under that name.
            Address::Profile(name, _) if name != "main" => {
                picks.extend([MenuPick::Rename, MenuPick::Delete]);
            }
            Address::Project(..) => picks.extend([MenuPick::Rename, MenuPick::Delete]),
            Address::Recording(_) => picks.extend([
                MenuPick::CopyPicture,
                MenuPick::ShowInFolder,
                MenuPick::Rename,
                MenuPick::Remove,
            ]),
            _ => {}
        }
        picks
    }

    /// Does what was picked. `at` is where the menu was.
    pub(super) fn place_pick(
        &mut self,
        a: &Address,
        pick: MenuPick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (a, pick) {
            (_, MenuPick::Bookmark(on)) => self.set_bookmark(a, on, cx),
            (Address::Profile(..) | Address::Project(..), MenuPick::NewBoard) => {
                self.new_board_for(a.place_key(), window, cx)
            }
            (Address::Note(id), MenuPick::Pin(on)) => {
                let r = self.vault.pin_note(&format!("id:{id}"), on);
                self.saved(r, cx);
            }
            (Address::Note(id), MenuPick::Rename) => {
                self.start_rename(Named::Note(id.clone()), window, cx)
            }
            (Address::Note(id), MenuPick::Delete) => self.delete_note(id, window, cx),
            (Address::Board(slug), pick) => self.board_pick(slug, pick, window, cx),
            (Address::Profile(name, _), MenuPick::Rename) => {
                self.start_rename(Named::Profile(name.clone()), window, cx)
            }
            (Address::Profile(name, _), MenuPick::Delete) => self.delete_profile(name, window, cx),
            (Address::Project(name, _), MenuPick::Rename) => {
                self.start_rename(Named::Project(name.clone()), window, cx)
            }
            (Address::Project(name, _), MenuPick::Delete) => self.delete_project(name, window, cx),
            (Address::Recording(name), pick) => {
                let id = clip_id(&recording(name));
                match pick {
                    MenuPick::CopyPicture => self.copy_item(&id, cx),
                    MenuPick::ShowInFolder => self.show_item(&id, cx),
                    MenuPick::Rename => {
                        self.start_rename(Named::Recording(recording(name)), window, cx)
                    }
                    MenuPick::Remove => {
                        self.let_go_of(a, window, cx);
                        self.remove_clip(&id, cx);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// A place that's going leaves every tab first.
    fn let_go_of(&mut self, a: &Address, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(a, Address::Recording(_)) {
            // It's played from the file, which can't be moved while it's open.
            self.player = None;
        }
        let here = self.address().is_some_and(|h| h.same_place(a));
        let tabs = self.shell.tabs.all().len();
        self.shell.tabs.forget(a);
        if here || self.shell.tabs.all().len() != tabs {
            self.show_tab(window, cx);
        }
        self.keep_tabs();
    }

    pub(super) fn delete_project(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.vault.delete_project(name) {
            Ok(saved) => {
                self.project_editor = None;
                self.reload_from_vault(cx);
                self.let_go_of(&Address::Project(name.into(), false), window, cx);
                self.saved(Ok(saved), cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    fn delete_profile(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let under = format!("{name}/");
        let names: Vec<String> = self
            .profiles_cache
            .iter()
            .map(|p| p.name.clone())
            .filter(|n| n == name || n.starts_with(&under))
            .collect();
        match self.vault.delete_profile(name) {
            Ok(saved) => {
                // The page may be showing one of them.
                if names.contains(&self.page.profile_name) {
                    self.open_item_id = None;
                    self.edit_target = None;
                }
                self.reload_from_vault(cx);
                for n in names {
                    self.let_go_of(
                        &Address::Profile(n, crate::tabs::ProfileView::Guide),
                        window,
                        cx,
                    );
                }
                self.saved(Ok(saved), cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    /// Opens the Name box over the window, with the name selected.
    pub(super) fn start_rename(&mut self, of: Named, window: &mut Window, cx: &mut Context<Self>) {
        let title = match &of {
            Named::Board(slug) => self
                .boards
                .list
                .iter()
                .find(|b| &b.slug == slug)
                .map(|b| b.title.clone()),
            Named::Note(id) => self
                .vault
                .find_note(&format!("id:{id}"))
                .ok()
                .map(|n| n.title()),
            Named::Profile(n) => Some(self.vault.profile_title(n)),
            Named::Project(n) => self.vault.project(n).ok().map(|p| p.title()),
            Named::Category(key) => self.settings.own_head(key).map(|h| h.name.clone()),
            Named::Recording(p) => p.file_stem().map(|s| s.to_string_lossy().into_owned()),
        };
        let Some(title) = title else { return };
        self.close_floats();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Name"));
        input.update(cx, |s, cx| {
            s.set_value(title, window, cx);
            s.focus(window, cx);
        });
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.finish_rename(true, window, cx);
            }
        });
        self.renaming = Some(Renaming {
            of,
            input,
            _sub: sub,
        });
        cx.notify();
    }

    /// Keeps the typed name, or leaves the old one.
    pub(super) fn finish_rename(
        &mut self,
        keep: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(r) = self.renaming.take() else {
            return;
        };
        let name = r.input.read(cx).value().trim().to_string();
        self.focus_handle.focus(window);
        cx.notify();
        if !keep || name.is_empty() {
            return;
        }
        let (address, done) = match &r.of {
            Named::Board(slug) => {
                match self.vault.set_board(slug, Some(&name), None) {
                    Ok(b) => {
                        self.reload_boards(cx);
                        self.shell
                            .tabs
                            .retitle(&Address::Board(slug.clone()), &b.title);
                        self.keep_tabs();
                    }
                    Err(e) => self.push_toast(e.to_string(), None, None, cx),
                }
                return;
            }
            Named::Category(key) => {
                self.name_category(key, &name, cx);
                return;
            }
            Named::Recording(file) => {
                self.rename_clip(file, &name, window, cx);
                return;
            }
            Named::Note(id) => (
                Address::Note(id.clone()),
                self.vault.set_note_title(&format!("id:{id}"), &name),
            ),
            Named::Profile(n) => (
                Address::Profile(n.clone(), crate::tabs::ProfileView::Guide),
                self.vault.rename_profile(n, &name),
            ),
            Named::Project(n) => (
                Address::Project(n.clone(), false),
                self.vault.rename_project(n, &name),
            ),
        };
        if done.is_ok() {
            self.shell.tabs.retitle(&address, &name);
            self.keep_tabs();
        }
        self.saved(done, cx);
    }

    pub(super) fn render_rename(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        Some(crate::components::name_panel(
            self.theme_mode.palette(),
            &self.renaming.as_ref()?.input,
            cx.listener(|this, _, window, cx| this.finish_rename(false, window, cx)),
            window,
        ))
    }
}
