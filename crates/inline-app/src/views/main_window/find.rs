//! Ctrl+F on the page showing: a note and a board go from one to the next, Saved and the
//! Clipboard show only what matches. Anywhere else it's Go to anything.

use std::rc::Rc;

use gpui::{AppContext, Context, Entity, Focusable, Window};
use gpui_component::input::{InputEvent, InputState};

use super::{ActivePage, MainWindow};
use crate::components::find_bar::{FindAction, FindBar};
use crate::tabs::Address;

pub(super) struct Find {
    input: Entity<InputState>,
    _sub: gpui::Subscription,
    /// The page it's open on; it closes when that isn't showing any more.
    page: Option<Address>,
    /// What was looked for last. Enter changes the field without changing its words.
    words: String,
    /// Which one it's at, and how many there are. Counted from 1; 0 of 0 is none.
    at: (usize, usize),
    /// A board's things that match, in reading order.
    nodes: Vec<String>,
}

impl MainWindow {
    /// Ctrl+F. `false` when something over the page has the keys.
    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            self.settings_search.update(cx, |s, cx| s.focus(window, cx));
            return;
        }
        if self.search_open || self.inbox_open || self.boards.viewer.is_some() {
            return;
        }
        if self.find_spell(window, cx) {
            return;
        }
        let hint = match &self.active_page {
            ActivePage::Note(_) if self.note_input().is_some() => "Find in this note",
            ActivePage::Saved => "Find in Saved",
            _ if self.front_slug().is_some() => "Find on this board",
            ActivePage::Plugin(_) => match self.shown_plugin().and_then(|r| r.find("", cx)) {
                Some(_) => "A day or a time, such as 18 Dec",
                None => return self.open_go("", false, window, cx),
            },
            ActivePage::Notes | ActivePage::Note(_) => {
                return self.open_go("!n ", false, window, cx);
            }
            ActivePage::Boards => return self.open_go("!b ", false, window, cx),
            _ => return self.open_go("", false, window, cx),
        };
        if let Some(f) = &self.find {
            f.input.update(cx, |s, cx| s.focus(window, cx));
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let sub = cx.subscribe_in(&input, window, |this, _, ev, window, cx| match ev {
            InputEvent::Change => this.find_changed(window, cx),
            InputEvent::PressEnter { .. } => this.find_step(true, window, cx),
            _ => {}
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        self.find = Some(Find {
            input,
            _sub: sub,
            page: self.address(),
            words: String::new(),
            at: (0, 0),
            nodes: Vec::new(),
        });
        cx.notify();
    }

    fn note_input(&self) -> Option<Entity<InputState>> {
        let ActivePage::Note(id) = &self.active_page else {
            return None;
        };
        self.notes
            .body
            .as_ref()
            .filter(|b| b.id == *id)
            .map(|b| b.input.clone())
    }

    fn find_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.find else { return };
        let words = f.input.read(cx).value().trim().to_string();
        if f.words == words {
            return;
        }
        f.words.clone_from(&words);
        let (mut at, mut nodes) = ((0, 0), Vec::new());
        if let Some(input) = self.note_input() {
            at = input.update(cx, |s, cx| s.find(&words, window, cx));
        } else if self.active_page == ActivePage::Saved {
            self.saved.words = words.clone();
            let n = self.saved_ids().len();
            at = (n.min(1), n);
            self.scroll_handle.set_offset(gpui::Point::default());
        } else if let Some(board) = self.front_board() {
            nodes = board.update(cx, |b, _| b.find(&words));
            at = (nodes.len().min(1), nodes.len());
            if let Some(id) = nodes.first() {
                board.update(cx, |b, cx| b.show_node(id, window, cx));
            }
        } else if let Some(r) = self.shown_plugin() {
            let n = r.find(&words, cx).unwrap_or(0);
            at = (n.min(1), n);
        }
        if let Some(f) = &mut self.find {
            f.at = at;
            f.nodes = nodes;
        }
        cx.notify();
    }

    fn find_step(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let note = self.note_input();
        let board = self.front_board();
        let Some(f) = &mut self.find else { return };
        if let Some(input) = note {
            f.at = input.update(cx, |s, cx| s.find_step(on, cx));
        } else if let Some(board) = board
            && !f.nodes.is_empty()
        {
            let n = f.nodes.len();
            f.at.0 = (f.at.0 - 1 + if on { 1 } else { n - 1 }) % n + 1;
            let id = f.nodes[f.at.0 - 1].clone();
            board.update(cx, |b, cx| b.show_node(&id, window, cx));
        }
        cx.notify();
    }

    /// Puts the bar away and gives the page its keys back.
    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = self.find.take() else { return };
        self.saved.words.clear();
        if let Some(input) = self.note_input() {
            input.update(cx, |s, cx| s.find_end(window, cx));
        } else {
            if let Some(Address::Plugin(id)) = &f.page
                && let Some(r) = self.tier2.iter().find(|r| r.info().id == id.as_str())
            {
                r.find("", cx);
            }
            self.focus_handle.focus(window);
        }
        cx.notify();
    }

    /// The bar's own keys. Says whether it took this one.
    pub(super) fn find_key(
        &mut self,
        ev: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(f) = &self.find else { return false };
        let key = ev.keystroke.key.as_str();
        let m = ev.keystroke.modifiers;
        if key == "escape" && !self.search_open && !self.settings_open {
            self.close_find(window, cx);
            cx.stop_propagation();
            return true;
        }
        if !f.input.read(cx).focus_handle(cx).is_focused(window) || m.control || m.alt {
            return false;
        }
        match key {
            "down" => self.find_step(true, window, cx),
            "up" => self.find_step(false, window, cx),
            "enter" if m.shift => self.find_step(false, window, cx),
            _ => {}
        }
        // The rest is typing: a letter in the field isn't a tool on the board under it.
        true
    }

    /// The bar, once its page is known to be the one showing.
    pub(super) fn render_find(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<FindBar> {
        let here = self.address();
        let f = self.find.as_ref()?;
        if f.page != here {
            // Its page is left: what it showed only part of is whole again.
            let page = f.page.clone();
            self.find = None;
            self.saved.words.clear();
            if let Some(Address::Plugin(id)) = page
                && let Some(r) = self.tier2.iter().find(|r| r.info().id == id.as_str())
            {
                r.find("", cx);
            }
            if let Some(b) = &self.notes.body {
                b.input.update(cx, |s, cx| s.find_end(window, cx));
            }
            return None;
        }
        let steps = self.note_input().is_some() || self.front_slug().is_some();
        let f = self.find.as_ref()?;
        let typed = !f.input.read(cx).value().trim().is_empty();
        let count = match f.at {
            _ if !typed => String::new(),
            (_, 0) => "None".into(),
            (at, n) if steps => format!("{at} of {n}"),
            (_, n) => n.to_string(),
        };
        Some(FindBar {
            palette: self.theme_mode.palette(),
            input: f.input.clone(),
            count: count.into(),
            steps,
            on: Rc::new(cx.listener(|this, a: &FindAction, window, cx| match a {
                FindAction::Next => this.find_step(true, window, cx),
                FindAction::Before => this.find_step(false, window, cx),
                FindAction::Close => this.close_find(window, cx),
            })),
        })
    }
}
