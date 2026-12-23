//! The categories you make in the sidebar: naming one, what its + offers, and putting things
//! in it. Which rows stand under it is the sidebar's order (side.rs).

use std::collections::HashMap;

use gpui::{Context, Window};

use super::MainWindow;
use super::places::Named;
use crate::components::{Head, Make};
use crate::side;
use crate::tabs::Address;

/// A new category's name until you type one.
const NEW: &str = "New category";

#[derive(Default)]
pub(super) struct Categories {
    /// What's made or found next goes in this category, by its key.
    pub adding_to: Option<String>,
    /// What notes in the sidebar are called, until a note changes.
    notes: std::cell::RefCell<HashMap<String, Option<String>>>,
}

impl Categories {
    pub fn notes_changed(&self) {
        self.notes.borrow_mut().clear();
    }
}

impl MainWindow {
    /// The heading with this key: one of the three every sidebar has, or your own.
    pub(super) fn head_of(&self, key: &str) -> Option<Head> {
        Head::parse(key).or_else(|| {
            let own = self.settings.own_head(key)?;
            Some(Head::Own(own.key.clone().into(), own.name.clone().into()))
        })
    }

    /// The notes you put in the sidebar, with their names.
    pub(super) fn side_notes(&self) -> Vec<(Address, String)> {
        let mut known = self.shell.own.notes.borrow_mut();
        self.settings
            .sidebar_added
            .iter()
            .filter_map(|k| {
                let id = k.strip_prefix("note:")?;
                let title = known.entry(id.to_string()).or_insert_with(|| {
                    let n = self.vault.find_note(&format!("id:{id}")).ok()?;
                    Some(n.title())
                });
                Some((Address::Note(id.into()), title.clone()?))
            })
            .collect()
    }

    /// Makes a category at the top of the sidebar, under Home, with its name ready to type.
    pub(super) fn new_category(&mut self, window: &mut Window, cx: &mut Context<Self>) -> String {
        let was = self.settings.arranged();
        let mut order = self.side_order(&self.side_places());
        let key = self.settings.add_own_head(NEW);
        let at = order.iter().position(|k| side::is_heading(k));
        order.insert(at.unwrap_or(order.len()), key.clone());
        self.settings.sidebar_order = order;
        self.settings.sidebar_names = true;
        self.arranged(was, "Made a category", cx);
        self.start_rename(Named::Category(key.clone()), window, cx);
        if let Some(r) = &self.renaming {
            r.input.update(cx, |s, cx| {
                s.set_value("", window, cx);
                s.set_placeholder("Name it, like Game art", window, cx);
            });
        }
        cx.notify();
        key
    }

    pub(super) fn name_category(&mut self, key: &str, name: &str, cx: &mut Context<Self>) {
        let was = self.settings.arranged();
        let mut own = self.settings.sidebar_own.iter_mut();
        let Some(h) = own.find(|h| h.key == key) else {
            return;
        };
        let old = std::mem::replace(&mut h.name, name.to_string());
        if old == NEW {
            self.arranged_with_last(format!("Made the category {name}"), cx);
        } else {
            self.arranged(was, format!("Renamed the category {old}"), cx);
        }
    }

    pub(super) fn remove_category(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(name) = self.settings.own_head(key).map(|h| h.name.clone()) else {
            return;
        };
        let was = self.settings.arranged();
        self.settings.remove_own_head(key);
        let op = self.arranged(was, format!("Removed the category {name}"), cx);
        self.push_toast(
            format!("Removed {name}. What was in it is still in Inline."),
            Some("Undo".into()),
            op,
            cx,
        );
    }

    /// Puts a place last in a category, and opens the category.
    pub(super) fn put_in_category(&mut self, a: &Address, head: &str, cx: &mut Context<Self>) {
        let Some(key) = a.place_key() else {
            return;
        };
        let was = self.settings.arranged();
        let s = &mut self.settings;
        // The rest have a row in the sidebar anyway.
        if matches!(
            a,
            Address::Board(_) | Address::Note(_) | Address::Plugin(_) | Address::Tool(_)
        ) && !s.in_sidebar(&key)
        {
            s.sidebar_added.push(key.clone());
        }
        s.set_hidden(&key, false);
        let order = self.side_order(&self.side_places());
        self.settings.sidebar_order = side::put_under(&order, &key, head);
        if let Some(h) = self.head_of(head) {
            self.settings.sidebar_folded.retain(|f| f != h.fold_key());
        }
        let said = format!("Put {} in a category", self.title_of(a));
        self.arranged(was, said, cx);
    }

    /// Makes one from a category's +, and puts it there once it's made.
    pub(super) fn make_in_category(
        &mut self,
        what: Make,
        name: Option<String>,
        head: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was = self.address();
        self.make_new(what, name, window, cx);
        let made = self.address().filter(|a| {
            Some(a) != was.as_ref()
                && matches!(
                    (what, a),
                    (Make::Note, Address::Note(_))
                        | (Make::Board, Address::Board(_))
                        | (Make::Profile, Address::Profile(..))
                )
        });
        match made {
            Some(a) => self.put_in_category(&a, &head, cx),
            // It's still being named, or its folder picked.
            None => self.shell.own.adding_to = Some(head),
        }
    }

    /// What was just made goes in the category it was made from.
    pub(super) fn made_for_category(&mut self, a: &Address, cx: &mut Context<Self>) {
        if let Some(head) = self.shell.own.adding_to.take() {
            self.put_in_category(a, &head, cx);
        }
    }

    /// The first order again: your categories stay under the rest, with what's in them.
    pub(super) fn first_order(&mut self, cx: &mut Context<Self>) {
        let before = self.settings.arranged();
        let was = std::mem::take(&mut self.settings.sidebar_order);
        let mut order = self.side_order(&self.side_places());
        for own in &self.settings.sidebar_own {
            for key in side::under(&was, &own.key) {
                order = side::put_under(&order, key, &own.key);
            }
        }
        if !self.settings.sidebar_own.is_empty() {
            self.settings.sidebar_order = order;
        }
        self.arranged(before, "Put the sidebar back in its first order", cx);
    }
}
