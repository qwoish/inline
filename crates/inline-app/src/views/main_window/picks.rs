//! Picking several in Saved and in a profile's References, as in the Clipboard: Select, or
//! Ctrl or Shift with a click, then what's done with all of them in the bar at the foot.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{AnyElement, ClipboardItem, Context, IntoElement, Window};
use inline_core::{ImageInput, Target, count_word};

use super::clips::{clip_file, is_clip_id};
use super::{ActivePage, MainWindow};
use crate::assets;
use crate::components::clip_grid::pick;
use crate::components::{
    Button, ClipAction, ClipBar, ClipHandler, MenuItem, Picking, reference_items,
};

#[derive(Default)]
pub(super) struct PicksUi {
    on: bool,
    /// In the order they were picked: the wall's own ids.
    picked: Vec<String>,
    menu: Option<Offer>,
}

/// What the menu over the bar offers.
enum Offer {
    /// Boards by file name, then a new one.
    Boards(Vec<(String, String)>),
    /// Projects and profiles: to keep a copy in, or a profile to move to.
    References(Vec<(Target, String)>),
}

/// One of the picked things.
struct Picked {
    /// What it's called on a board, and in the vault: the two differ for a rule's picture.
    id: String,
    item: String,
    title: String,
    file: Option<PathBuf>,
    url: Option<String>,
    /// Saved's own, not a profile's.
    saved: bool,
    /// Its picture is a video's frames.
    clip: bool,
}

/// `1 thing`, `three things`.
fn things(n: usize) -> String {
    match n {
        1 => "one thing".into(),
        n => format!("{} things", count_word(n)),
    }
}

impl MainWindow {
    /// The page has things to pick from.
    fn picks_here(&self) -> bool {
        match self.active_page {
            ActivePage::Saved => self.saved.selected_id().is_none() && !self.saved.has_draft(),
            ActivePage::Gallery => {
                self.gallery.selected_id.is_none() && self.place_shown().is_none()
            }
            _ => false,
        }
    }

    pub(super) fn stop_picking(&mut self) {
        self.picks = PicksUi::default();
    }

    /// What's picked, in its order, without what has gone since.
    fn picked(&self) -> Vec<Picked> {
        let gallery = self.active_page == ActivePage::Gallery;
        self.picks
            .picked
            .iter()
            .filter_map(|id| {
                if gallery {
                    let p = self.page.photos.iter().find(|p| &p.id == id)?;
                    return Some(Picked {
                        id: p.id.clone(),
                        item: p.item_id.clone(),
                        title: p.text.clone(),
                        file: Some(p.image_path.clone()),
                        url: None,
                        saved: p.is_saved,
                        clip: p.clip.is_some(),
                    });
                }
                if let Some(file) = clip_file(id) {
                    return Some(Picked {
                        id: id.clone(),
                        item: id.clone(),
                        title: String::new(),
                        file: Some(file),
                        url: None,
                        saved: false,
                        clip: false,
                    });
                }
                Some(Picked {
                    id: id.clone(),
                    item: id.clone(),
                    title: self.saved_name(id)?,
                    file: self.saved_file(id),
                    url: self.saved_url(id),
                    saved: true,
                    clip: false,
                })
            })
            .collect()
    }

    /// For the page's wall: what's picked, and what a click does.
    pub(super) fn picking(&self, cx: &mut Context<Self>) -> Picking {
        let on_pick = cx.listener(|this, (id, upto): &(String, bool), _, cx| {
            let all = if this.active_page == ActivePage::Gallery {
                inline_core::PhotoKind::ORDER
                    .iter()
                    .flat_map(|k| this.page.photos.iter().filter(move |p| p.kind == *k))
                    .map(|p| p.id.clone())
                    .collect()
            } else {
                this.saved_ids()
            };
            pick(&all, &mut this.picks.picked, id, *upto);
            this.picks.on = true;
            this.picks.menu = None;
            cx.notify();
        });
        Picking {
            on: self.picks.on,
            picked: self.picks.picked.clone(),
            pick: Rc::new(move |id, upto, w, cx| on_pick(&(id.to_string(), upto), w, cx)),
        }
    }

    pub(super) fn picking_now(&self) -> bool {
        self.picks.on
    }

    /// The button that starts and ends it, as on the Clipboard's page.
    pub(super) fn select_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new(
            "wall-select",
            if self.picks.on { "Done" } else { "Select" },
            self.theme_mode.palette(),
        )
        .icon(assets::CHECK)
        .selected(self.picks.on)
        .keyboard()
        .on_click(cx.listener(|this, _, _, cx| {
            let on = !this.picks.on;
            this.stop_picking();
            this.picks.on = on;
            this.keyboard_focus = false;
            cx.notify();
        }))
    }

    /// The bar at the foot while picking.
    pub(super) fn render_picks(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.picks.on || !self.picks_here() {
            return None;
        }
        let on: ClipHandler = Rc::new(
            cx.listener(|this, a: &ClipAction, window, cx| this.act_on_picked(a, window, cx)),
        );
        let picked = self.picked();
        let gallery = self.active_page == ActivePage::Gallery;
        let menu = self.picks.menu.as_ref().map(|m| match m {
            Offer::Boards(all) => {
                let mut items: Vec<MenuItem> = all
                    .iter()
                    .map(|(_, t)| MenuItem::new(assets::BOARDS, t.clone()))
                    .collect();
                items.push(MenuItem::new(assets::PLUS, "New board").apart());
                (ClipAction::Boards, items)
            }
            Offer::References(all) => (ClipAction::References, reference_items(all, gallery)),
        });
        // A recording is a file outside Inline: it goes on no board and in no profile. A
        // saved picture shown among the References belongs to Saved, so it doesn't move.
        let inside = !picked.iter().any(|p| is_clip_id(&p.id));
        let keep = if gallery {
            (!picked.iter().any(|p| p.saved)).then_some("Move to")
        } else {
            (inside && picked.iter().all(|p| p.file.is_some())).then_some("Keep as reference")
        };
        Some(
            ClipBar {
                palette: self.theme_mode.palette(),
                picked: picked.len(),
                hint: if gallery {
                    "Click the pictures you want"
                } else {
                    "Click the ones you want"
                },
                board: inside,
                keep,
                remove: "Remove",
                menu,
                on,
            }
            .into_any_element(),
        )
    }

    /// The keys that act on what's picked. True when one was used.
    pub(super) fn picks_key(
        &mut self,
        key: &str,
        control: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.picks_here() {
            return false;
        }
        let act = match (key, control) {
            ("a", true) => {
                self.picks.on = true;
                self.picks.menu = None;
                self.picks.picked = if self.active_page == ActivePage::Gallery {
                    self.page.photos.iter().map(|p| p.id.clone()).collect()
                } else {
                    self.saved_ids()
                };
                cx.notify();
                return true;
            }
            _ if !self.picks.on => return false,
            ("escape", false) if self.picks.menu.is_some() => ClipAction::CloseMenu,
            ("escape", false) => ClipAction::Done,
            ("delete", false) if !self.picks.picked.is_empty() => ClipAction::Remove,
            ("c", true) if !self.picks.picked.is_empty() => ClipAction::Copy,
            _ => return false,
        };
        self.act_on_picked(&act, window, cx);
        true
    }

    fn act_on_picked(&mut self, a: &ClipAction, _window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        match a {
            ClipAction::Done => self.stop_picking(),
            ClipAction::CloseMenu => self.picks.menu = None,
            ClipAction::Boards => {
                self.picks.menu = match self.picks.menu {
                    Some(Offer::Boards(_)) => None,
                    _ => {
                        let mut all = self.vault.boards();
                        all.sort_by_key(|b| std::cmp::Reverse(b.modified));
                        Some(Offer::Boards(
                            all.into_iter().map(|b| (b.slug, b.title)).collect(),
                        ))
                    }
                }
            }
            ClipAction::References => {
                self.picks.menu = match self.picks.menu {
                    Some(Offer::References(_)) => None,
                    _ if self.active_page == ActivePage::Gallery => {
                        let clips = self.picked().iter().any(|p| p.clip);
                        Some(Offer::References(self.move_places(clips)))
                    }
                    _ => Some(Offer::References(self.vault.reference_places())),
                }
            }
            ClipAction::Copy => {
                self.copy_picked(cx);
                self.stop_picking();
            }
            ClipAction::Remove => self.remove_picked(cx),
            ClipAction::Choose(i) => match self.picks.menu.take() {
                Some(Offer::Boards(all)) => self.picked_to_board(all.get(*i).cloned(), cx),
                Some(Offer::References(all)) => {
                    if let Some(to) = all.get(*i) {
                        self.picked_to_references(to, cx);
                    }
                }
                None => {}
            },
            _ => {}
        }
    }

    /// Pictures and recordings as files, or one picture as it's seen; websites as addresses.
    fn copy_picked(&mut self, cx: &mut Context<Self>) {
        let picked = self.picked();
        let files: Vec<PathBuf> = picked.iter().filter_map(|p| p.file.clone()).collect();
        if !files.is_empty() {
            self.copy_from_board(files, cx);
            return;
        }
        let urls: Vec<String> = picked.into_iter().filter_map(|p| p.url).collect();
        if !urls.is_empty() && self.clipboard_allowed {
            cx.write_to_clipboard(ClipboardItem::new_string(urls.join("\n")));
            let said = if urls.len() == 1 {
                "Copied its address."
            } else {
                "Copied their addresses."
            };
            self.push_toast(said.into(), None, None, cx);
        }
    }

    fn picked_to_board(&mut self, board: Option<(String, String)>, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.picked().into_iter().map(|p| p.id).collect();
        let to = match board {
            Some(b) => Ok(b),
            None => self
                .vault
                .new_board("Picked pictures", None, None)
                .map(|b| (b.slug, b.title)),
        };
        let done =
            to.and_then(|(slug, title)| Ok((self.vault.picked_to_board(&ids, &slug)?, title)));
        match done {
            Ok((r, title)) => {
                self.stop_picking();
                self.reload_boards(cx);
                let said = match r.ids.len() {
                    0 => format!("{title} has them already"),
                    n => format!("Added {} to {title}", things(n)),
                };
                self.push_toast(said, r.op.as_ref().map(|_| "Undo".into()), r.op, cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    /// Where a profile's references can go: the other profiles, and as a copy in a project.
    /// Projects keep pictures only, so a video isn't offered one.
    pub(super) fn move_places(&self, clips: bool) -> Vec<(Target, String)> {
        let here = Target::Profile(self.page.profile_name.clone());
        let mut all = self.vault.reference_places();
        all.retain(|(to, _)| *to != here && !(clips && matches!(to, Target::Project(_))));
        // Moving is what the button says, so what moves comes first.
        all.sort_by_key(|(to, _)| matches!(to, Target::Project(_)));
        all
    }

    /// References move to another profile. Anything else stays and is kept there as well.
    fn picked_to_references(&mut self, to: &(Target, String), cx: &mut Context<Self>) {
        let picked = self.picked();
        let n = picked.len();
        let gallery = self.active_page == ActivePage::Gallery;
        let done = if let (true, Target::Profile(profile)) = (gallery, &to.0) {
            let ids: Vec<String> = picked.into_iter().map(|p| p.item).collect();
            self.vault
                .move_items(&ids, profile)
                .map(|s| (format!("Moved {} to {}", things(n), to.1), s.op))
        } else {
            let mut last = None;
            let mut each = picked.iter().filter_map(|p| Some((p, p.file.as_ref()?)));
            each.try_for_each(|(p, file)| {
                last = Some(match &to.0 {
                    // It's in Inline already: it becomes the project's as it is.
                    Target::Project(project) if p.saved => {
                        self.vault.saved_to_project(&p.id, project)?
                    }
                    to => {
                        let image = Some(ImageInput::Path(file.clone()));
                        self.vault.keep_reference(to, &p.title, None, image)?
                    }
                });
                Ok(())
            })
            // Each is a change of its own; Ctrl+Z takes them back one by one.
            .map(|()| {
                let undo = last.filter(|_| n == 1).and_then(|s| s.op);
                (format!("Kept {} in {}", things(n), to.1), undo)
            })
        };
        match done {
            Ok((said, op)) => {
                self.stop_picking();
                self.reload_from_vault(cx);
                self.push_toast(said, op.as_ref().map(|_| "Undo".into()), op, cx);
            }
            Err(e) => {
                self.reload_from_vault(cx);
                self.push_toast(e.to_string(), None, None, cx);
            }
        }
    }

    fn remove_picked(&mut self, cx: &mut Context<Self>) {
        let picked = self.picked();
        let (clips, rest): (Vec<Picked>, Vec<Picked>) =
            picked.into_iter().partition(|p| is_clip_id(&p.id));
        let (notes, items): (Vec<Picked>, Vec<Picked>) = rest.into_iter().partition(|p| p.saved);
        let ids = |all: &[Picked]| all.iter().map(|p| p.item.clone()).collect::<Vec<_>>();
        let n = notes.len() + items.len();
        self.stop_picking();
        for c in &clips {
            self.remove_clip(&c.id, cx);
        }
        if n == 0 {
            return;
        }
        match self.vault.remove_picked(&ids(&notes), &ids(&items)) {
            Ok(op) => {
                self.reload_from_vault(cx);
                self.push_toast(
                    format!("Removed {}", things(n)),
                    Some("Undo".into()),
                    Some(op),
                    cx,
                );
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }
}
