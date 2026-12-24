//! The Spellbook: words you keep for prompting, with what each one does and pictures of it.
//! The page finds and shows them, as a wall or as a dictionary; each word has a page of its
//! own where you change it. A new word is that same page, empty.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, PathPromptOptions, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::{ImageInput, STARTER_SPELLS, Spell};

use super::gallery::is_image_file;
use super::shell::{MenuFor, MenuPick};
use super::{ActivePage, MainWindow};
use crate::assets;
use crate::clipboard::{CapturedImage, ClipboardTracker};
use crate::components::spells::{
    SpellEvent, SpellFace, SpellHandler, SpellList, SpellPicture, SpellPictures, SpellWall,
    spell_bar, spell_find, spell_head, spell_icon, spell_tag, spell_tag_field, spell_tools,
    spell_top, spell_words, spell_writing, spells_empty, tag_label, wall_order,
};
use crate::components::{Button, ButtonKind, How, PageHeader, Segmented, empty_state, guide_width};
use crate::tabs::Address;

/// How many of your other tags a new one can be picked from.
const TAGS_OFFERED: usize = 6;

#[derive(Default)]
pub(super) struct SpellbookUi {
    all: Vec<Spell>,
    /// The file can't be read.
    problem: Option<String>,
    find: Option<(Entity<InputState>, Subscription)>,
    /// Only the words with this tag.
    tag: Option<String>,
    /// Each picture's height for a width of 1, read once.
    shapes: HashMap<PathBuf, f32>,
    /// The word whose page is open.
    page: WordPage,
    /// A new word that wasn't saved yet when you left it.
    draft: Option<WordPage>,
}

#[derive(Default)]
struct WordPage {
    /// Empty for a new word.
    id: String,
    writing: Option<Writing>,
    tag: Option<(Entity<InputState>, Subscription)>,
    /// The picture that shows large.
    at: usize,
    /// A new word's pictures and tags, until it's saved.
    waiting: Vec<CapturedImage>,
    tags: Vec<String>,
}

struct Writing {
    word: Entity<InputState>,
    means: Entity<InputState>,
    _subs: [Subscription; 2],
}

impl MainWindow {
    // ---- Opening -------------------------------------------------------------------------

    pub(super) fn open_spellbook(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_new_word();
        self.active_page = ActivePage::Spellbook;
        if self.spells.find.is_none() {
            let input = cx.new(|cx| {
                InputState::new(window, cx).placeholder("Find a word, or say what it looks like")
            });
            let sub =
                cx.subscribe_in(
                    &input,
                    window,
                    |this, _, ev: &InputEvent, window, cx| match ev {
                        InputEvent::PressEnter { .. } => this.enter_spell(window, cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    },
                );
            self.spells.find = Some((input, sub));
        }
        self.read_spells();
        cx.notify();
    }

    /// A word's own page. `false` when it isn't there any more.
    pub(super) fn open_spell(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        self.keep_new_word();
        let Ok(s) = self.vault.spell(id) else {
            return false;
        };
        self.spells.page = WordPage {
            id: s.id.clone(),
            ..WordPage::default()
        };
        self.active_page = ActivePage::Spell(s.id);
        self.read_spells();
        cx.notify();
        true
    }

    /// The page of a word that isn't there yet, with what you have of it so far. What you
    /// were writing the last time is still there.
    pub(super) fn new_spell(
        &mut self,
        word: &str,
        pictures: Vec<CapturedImage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ready_to_leave(window, cx) {
            return;
        }
        self.leave_page_state();
        self.keep_new_word();
        let mut page = self.spells.draft.take().unwrap_or_default();
        if page.writing.is_none() || !word.is_empty() {
            page.writing = Some(self.spell_writing(word, "", window, cx));
        }
        page.tags.extend(self.spells.tag.clone());
        page.tags.dedup();
        page.waiting.extend(pictures);
        if let Some(w) = &page.writing {
            w.word.update(cx, |s, cx| s.focus(window, cx));
        }
        self.spells.page = page;
        self.active_page = ActivePage::Spell(String::new());
        self.read_spells();
        cx.notify();
    }

    /// A new word you go away from waits, so nothing you wrote is gone.
    fn keep_new_word(&mut self) {
        if self.active_page != ActivePage::Spell(String::new()) {
            return;
        }
        let page = std::mem::take(&mut self.spells.page);
        self.spells.draft = Some(page);
    }

    /// A word you were changing is saved when you go, as a rule is. False when it can't be:
    /// then you stay on its page, and it's said why.
    pub(super) fn keep_changed_word(&mut self, cx: &mut Context<Self>) -> bool {
        let page = &self.spells.page;
        if page.id.is_empty() || self.active_page != ActivePage::Spell(page.id.clone()) {
            return true;
        }
        let Some(w) = &page.writing else {
            return true;
        };
        let (word, means) = (w.word.read(cx).value(), w.means.read(cx).value());
        // Gone since: there's nothing left to change.
        let Ok(mut s) = self.vault.spell(&page.id) else {
            return true;
        };
        if s.word != word.trim() || s.means != means.trim() {
            (s.word, s.means) = (word.to_string(), means.to_string());
            if let Err(e) = self.vault.save_spells(vec![s]) {
                self.push_toast(e.to_string(), None, None, cx);
                return false;
            }
        }
        self.spells.page.writing = None;
        true
    }

    /// The new word you haven't saved yet, on its page or waiting.
    fn unsaved_word(&self, cx: &gpui::App) -> Option<(Spell, Vec<ImageInput>)> {
        let open = self.active_page == ActivePage::Spell(String::new());
        let page = match open {
            true => Some(&self.spells.page),
            false => self.spells.draft.as_ref(),
        }?;
        let w = page.writing.as_ref()?;
        let (word, means) = (w.word.read(cx).value(), w.means.read(cx).value());
        if word.trim().is_empty() && means.trim().is_empty() && page.waiting.is_empty() {
            return None;
        }
        let mut s = Spell::new(word, means);
        s.tags = page.tags.clone();
        let pictures = page.waiting.iter();
        let pictures = pictures.map(|p| ImageInput::Bytes(p.to_vec())).collect();
        Some((s, pictures))
    }

    pub(super) fn has_unsaved_word(&self, cx: &gpui::App) -> bool {
        self.unsaved_word(cx).is_some()
    }

    /// Windows is going off, so there's nobody to ask: what has a name is kept.
    pub(super) fn keep_unsaved_word(&mut self, cx: &gpui::App) {
        if let Some((s, pictures)) = self.unsaved_word(cx)
            && !s.word.trim().is_empty()
        {
            let _ = self.vault.learn_word(s, &pictures);
        }
    }

    /// Reads them again, while they're on the page you're on.
    pub(super) fn read_spells(&mut self) {
        if !matches!(
            self.active_page,
            ActivePage::Spellbook | ActivePage::Spell(_)
        ) {
            return;
        }
        match self.vault.spells() {
            Ok(all) => (self.spells.all, self.spells.problem) = (all, None),
            Err(e) => self.spells.problem = Some(e.to_string()),
        }
        for s in &self.spells.all {
            for p in self.vault.spell_pictures(s) {
                self.spells
                    .shapes
                    .entry(p)
                    .or_insert_with_key(|p| crate::thumbs::shape(p));
            }
        }
        // A tag no word has any more would leave an empty page.
        if let Some(t) = &self.spells.tag
            && !self.spells.all.iter().any(|s| s.tags.contains(t))
        {
            self.spells.tag = None;
        }
    }

    fn spell(&self, id: &str) -> Option<&Spell> {
        self.spells.all.iter().find(|s| s.id == id)
    }

    pub(super) fn spell_word(&self, id: &str) -> Option<String> {
        match self.spell(id) {
            Some(s) => Some(s.word.clone()),
            None => self.vault.spell(id).ok().map(|s| s.word),
        }
    }

    pub(super) fn spell_picture(&self, id: &str) -> Option<PathBuf> {
        let s = self.spell(id)?;
        self.vault.spell_pictures(s).into_iter().next()
    }

    fn face(&self, s: &Spell) -> SpellFace {
        SpellFace {
            id: s.id.clone(),
            word: s.word.clone(),
            means: s.means.clone(),
            tags: s.tags.clone(),
            pictures: self
                .vault
                .spell_pictures(s)
                .into_iter()
                .map(|p| {
                    let shape = self.spells.shapes.get(&p).copied().unwrap_or(0.66);
                    (p, shape)
                })
                .collect(),
        }
    }

    /// The tags in use, the most used first.
    fn spell_tags(&self) -> Vec<String> {
        let mut count: Vec<(String, usize)> = Vec::new();
        for t in self.spells.all.iter().flat_map(|s| &s.tags) {
            match count.iter_mut().find(|(n, _)| n == t) {
                Some((_, n)) => *n += 1,
                None => count.push((t.clone(), 1)),
            }
        }
        count.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        count.into_iter().map(|(t, _)| t).collect()
    }

    fn typed_spell(&self, cx: &gpui::App) -> String {
        let find = self.spells.find.as_ref();
        find.map(|(i, _)| i.read(cx).value().trim().to_string())
            .unwrap_or_default()
    }

    /// The words that show: the ones with the tag that's on and what's typed in them, those
    /// whose own name has it first.
    fn shown_spells(&self, typed: &str) -> Vec<&Spell> {
        let mut out: Vec<&Spell> = self
            .spells
            .all
            .iter()
            .filter(|s| self.spells.tag.as_ref().is_none_or(|t| s.tags.contains(t)))
            .filter(|s| s.matches(typed))
            .collect();
        if !typed.is_empty() {
            let typed = typed.to_lowercase();
            out.sort_by_key(|s| {
                let word = s.word.to_lowercase();
                (!word.starts_with(&typed), !word.contains(&typed))
            });
        }
        out
    }

    /// Enter in the field opens the first word found, or starts the one you typed.
    fn enter_spell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.typed_spell(cx);
        if typed.is_empty() {
            return;
        }
        match self.shown_spells(&typed).first().map(|s| s.id.clone()) {
            Some(id) => self.go_to(&Address::Spell(id), How::Here, window, cx),
            None => self.new_spell(&typed, Vec::new(), window, cx),
        }
    }

    /// Ctrl+F on the page goes to its own field.
    pub(super) fn find_spell(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match &self.spells.find {
            Some((input, _)) if self.active_page == ActivePage::Spellbook => {
                input.update(cx, |s, cx| s.focus(window, cx));
                true
            }
            _ => false,
        }
    }

    // ---- Changing one --------------------------------------------------------------------

    fn spell_writing(
        &mut self,
        word: &str,
        means: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Writing {
        let mut one = |text: &str, hint: &'static str| {
            let text = text.to_string();
            cx.new(|cx| {
                let mut s = InputState::new(window, cx).placeholder(hint);
                s.set_value(text, window, cx);
                s
            })
        };
        let word = one(word, "A word or phrase");
        let means = one(means, "What it does, in a few words");
        let subs = [&word, &means].map(|i| {
            cx.subscribe_in(i, window, |this, input, ev: &InputEvent, window, cx| {
                if !matches!(ev, InputEvent::PressEnter { .. }) {
                    return;
                }
                // Enter in a new word goes on to what it does; then it saves.
                match &this.spells.page.writing {
                    Some(w)
                        if this.spells.page.id.is_empty()
                            && *input == w.word
                            && w.means.read(cx).value().trim().is_empty() =>
                    {
                        w.means.update(cx, |s, cx| s.focus(window, cx))
                    }
                    _ => this.save_spell(window, cx),
                }
            })
        });
        Writing {
            word,
            means,
            _subs: subs,
        }
    }

    fn edit_spell(&mut self, on_word: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.spell(&self.spells.page.id).cloned() else {
            return;
        };
        let w = self.spell_writing(&s.word, &s.means, window, cx);
        let at = if on_word { &w.word } else { &w.means };
        at.update(cx, |s, cx| s.focus(window, cx));
        self.spells.page.writing = Some(w);
        cx.notify();
    }

    fn save_spell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(w) = &self.spells.page.writing else {
            return;
        };
        let (word, means) = (w.word.read(cx).value(), w.means.read(cx).value());
        let id = self.spells.page.id.clone();
        if !id.is_empty() {
            let Some(mut s) = self.spell(&id).cloned() else {
                return;
            };
            (s.word, s.means) = (word.to_string(), means.to_string());
            match self.vault.save_spells(vec![s]) {
                Ok(_) => {
                    self.spells.page.writing = None;
                    self.focus_handle.focus(window);
                }
                Err(e) => self.push_toast(e.to_string(), None, None, cx),
            }
            self.read_spells();
            cx.notify();
            return;
        }
        let mut s = Spell::new(word, means);
        s.tags = self.spells.page.tags.clone();
        let had = self.spells.all.iter().any(|o| {
            let new = s.word.trim();
            o.word.eq_ignore_ascii_case(new)
        });
        let pictures: Vec<ImageInput> = self
            .spells
            .page
            .waiting
            .iter()
            .map(|p| ImageInput::Bytes(p.to_vec()))
            .collect();
        match self.vault.learn_word(s, &pictures) {
            Ok(saved) => {
                // It's saved, so leaving its page keeps nothing of it.
                self.spells.page = WordPage::default();
                self.active_page = ActivePage::Spellbook;
                self.go_to(&Address::Spell(saved.id), How::Here, window, cx);
                if had {
                    self.push_toast(
                        "You had that word already, so this went with it.".into(),
                        None,
                        None,
                        cx,
                    );
                }
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
        cx.notify();
    }

    /// Escape stops what you're doing to a word. Says whether there was something.
    pub(super) fn stop_spell_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let ActivePage::Spell(id) = self.active_page.clone() else {
            return false;
        };
        if self.spells.page.tag.take().is_some() {
            // Only the field for a tag closes.
        } else if id.is_empty() {
            self.go_to(&Address::Spellbook, How::Here, window, cx);
        } else if self.spells.page.writing.take().is_none() {
            return false;
        }
        self.focus_handle.focus(window);
        cx.notify();
        true
    }

    fn drop_new_spell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.spells.page = WordPage::default();
        self.active_page = ActivePage::Spellbook;
        self.open_spellbook(window, cx);
        self.spells.draft = None;
        self.focus_handle.focus(window);
    }

    fn start_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("New tag"));
        let sub = cx.subscribe_in(
            &input,
            window,
            |this, input, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } => {
                    let tag = input.read(cx).value().to_string();
                    this.set_spell_tag(&tag, true, cx);
                    this.spells.page.tag = None;
                    this.focus_handle.focus(window);
                    cx.notify();
                }
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        );
        input.update(cx, |s, cx| s.focus(window, cx));
        self.spells.page.tag = Some((input, sub));
        cx.notify();
    }

    fn set_spell_tag(&mut self, tag: &str, on: bool, cx: &mut Context<Self>) {
        let tag = tag.trim().trim_start_matches('#').to_lowercase();
        if tag.is_empty() {
            return;
        }
        let change = |tags: &mut Vec<String>| {
            tags.retain(|t| *t != tag);
            if on {
                tags.push(tag.clone());
            }
        };
        let id = self.spells.page.id.clone();
        if id.is_empty() {
            change(&mut self.spells.page.tags);
        } else if let Some(mut s) = self.spell(&id).cloned() {
            change(&mut s.tags);
            if let Err(e) = self.vault.save_spells(vec![s]) {
                self.push_toast(e.to_string(), None, None, cx);
            }
            self.read_spells();
        }
        cx.notify();
    }

    fn start_spells(&mut self, cx: &mut Context<Self>) {
        let all = STARTER_SPELLS.map(|(w, m)| Spell::new(w, m)).into();
        match self.vault.save_spells(all) {
            Ok(op) => self.push_toast(
                format!("Added {} words.", STARTER_SPELLS.len()),
                Some("Undo".into()),
                Some(op),
                cx,
            ),
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
        self.read_spells();
        cx.notify();
    }

    fn remove_spell(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.spell_word(id).unwrap_or_default();
        match self.vault.remove_spell(id) {
            Ok(op) => {
                if self.active_page == ActivePage::Spell(id.to_string()) {
                    self.shell.tabs.forget(&Address::Spell(id.to_string()));
                    self.spells.page = WordPage::default();
                    self.active_page = ActivePage::Spellbook;
                    self.open_spellbook(window, cx);
                }
                self.push_toast(
                    format!("Removed {name}."),
                    Some("Undo".into()),
                    Some(op),
                    cx,
                );
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
        self.read_spells();
        cx.notify();
    }

    // ---- Pictures ------------------------------------------------------------------------

    /// Pictures dropped, pasted or picked: on a word they go with it, on the wall they start
    /// a new one.
    fn give_spell_pictures(
        &mut self,
        pictures: Vec<CapturedImage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if pictures.is_empty() {
            return;
        }
        match self.active_page.clone() {
            ActivePage::Spell(id) if id.is_empty() => {
                self.spells.page.waiting.extend(pictures);
            }
            ActivePage::Spell(id) => {
                let there = self
                    .spell(&id)
                    .map_or(0, |s| self.vault.spell_pictures(s).len());
                let new: Vec<ImageInput> = pictures
                    .iter()
                    .map(|p| ImageInput::Bytes(p.to_vec()))
                    .collect();
                match self.vault.add_spell_pictures(&id, &new) {
                    Ok(op) => {
                        self.spells.page.at = there;
                        self.read_spells();
                        self.push_toast(
                            if new.len() == 1 {
                                "Added the picture.".into()
                            } else {
                                format!("Added {} pictures.", new.len())
                            },
                            Some("Undo".into()),
                            Some(op),
                            cx,
                        );
                    }
                    Err(e) => self.push_toast(e.to_string(), None, None, cx),
                }
            }
            _ => self.new_spell("", pictures, window, cx),
        }
        cx.notify();
    }

    /// Files dropped on the Spellbook. `false` when it isn't the page you're on.
    pub(super) fn drop_on_spells(
        &mut self,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(
            self.active_page,
            ActivePage::Spellbook | ActivePage::Spell(_)
        ) {
            return false;
        }
        let pictures: Vec<CapturedImage> = paths
            .iter()
            .filter(|p| is_image_file(p))
            .filter_map(|p| ClipboardTracker::from_file(p))
            .collect();
        if pictures.is_empty() {
            self.push_toast(
                "Drop a picture here: PNG, JPG, GIF or WebP.".into(),
                None,
                None,
                cx,
            );
        }
        self.give_spell_pictures(pictures, window, cx);
        true
    }

    /// Ctrl+V with a picture copied. `false` when it isn't the page you're on.
    pub(super) fn paste_on_spells(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let page = self.active_page.clone();
        if !matches!(page, ActivePage::Spellbook | ActivePage::Spell(_)) {
            return false;
        }
        cx.spawn_in(window, async move |this, cx| {
            let image = cx
                .background_executor()
                .spawn(async { crate::clipboard::read_pasted_image() })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.active_page == page {
                    this.give_spell_pictures(image.into_iter().collect(), window, cx);
                }
            });
        })
        .detach();
        true
    }

    fn browse_spell_pictures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.file_picker_allowed {
            return;
        }
        let page = self.active_page.clone();
        let reply = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Choose pictures".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = reply.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.active_page == page {
                    this.drop_on_spells(&paths, window, cx);
                }
            });
        })
        .detach();
    }

    /// A picture that's in Inline already, as the start of a new word.
    pub(super) fn item_to_spells(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(image) = ClipboardTracker::from_file(&path) {
            self.new_spell("", vec![image], window, cx);
        }
    }

    /// What a right-click on one of a word's pictures offers.
    pub(super) fn spell_picture_picks(&self, at: usize) -> Vec<MenuPick> {
        if self.spells.page.id.is_empty() {
            return vec![MenuPick::Remove];
        }
        let mut picks = vec![MenuPick::CopyPicture, MenuPick::ShowInFolder];
        if at > 0 {
            picks.push(MenuPick::ShowFirst);
        }
        picks.push(MenuPick::Remove);
        picks
    }

    pub(super) fn spell_picture_pick(&mut self, at: usize, pick: MenuPick, cx: &mut Context<Self>) {
        let id = self.spells.page.id.clone();
        if id.is_empty() {
            if pick == MenuPick::Remove && at < self.spells.page.waiting.len() {
                self.spells.page.waiting.remove(at);
                self.spells.page.at = 0;
            }
            cx.notify();
            return;
        }
        let file = self
            .spell(&id)
            .and_then(|s| self.vault.spell_pictures(s).into_iter().nth(at));
        let Some(file) = file else {
            return;
        };
        match pick {
            MenuPick::CopyPicture => {
                if self.clipboard_allowed
                    && let Some(image) = ClipboardTracker::from_file(&file)
                {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image.preview()));
                    self.push_toast("Copied picture.".into(), None, None, cx);
                }
            }
            MenuPick::ShowInFolder => {
                if self.file_picker_allowed
                    && let Err(e) = crate::platform::select_in_explorer(&file)
                {
                    self.push_toast(e, None, None, cx);
                }
            }
            MenuPick::ShowFirst => {
                match self.vault.front_spell_picture(&id, at) {
                    Ok(_) => self.spells.page.at = 0,
                    Err(e) => self.push_toast(e.to_string(), None, None, cx),
                }
                self.read_spells();
            }
            MenuPick::Remove => {
                match self.vault.remove_spell_picture(&id, at) {
                    Ok(op) => {
                        self.spells.page.at = 0;
                        self.push_toast(
                            "Removed the picture.".into(),
                            Some("Undo".into()),
                            Some(op),
                            cx,
                        );
                    }
                    Err(e) => self.push_toast(e.to_string(), None, None, cx),
                }
                self.read_spells();
            }
            _ => {}
        }
        cx.notify();
    }

    // ---- The menu ------------------------------------------------------------------------

    /// Does what was picked in a word's menu.
    pub(super) fn spell_pick(
        &mut self,
        id: &str,
        pick: MenuPick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.spell(id).cloned() else {
            return;
        };
        match pick {
            MenuPick::CopyPicture => self.copy_words(s.word, "Copied.", cx),
            MenuPick::CopyWhole => {
                let whole = format!("{}: {}", s.word, s.means);
                self.copy_words(whole, "Copied.", cx)
            }
            MenuPick::OpenInTab => self.go_to(&Address::Spell(id.into()), How::NewTab, window, cx),
            MenuPick::Edit => {
                self.go_to(&Address::Spell(id.into()), How::Here, window, cx);
                self.edit_spell(true, window, cx);
            }
            MenuPick::Remove => self.remove_spell(id, window, cx),
            _ => {}
        }
        cx.notify();
    }

    /// What a word offers besides a click.
    pub(super) fn spell_picks(&self, id: &str) -> Vec<MenuPick> {
        let mut picks = vec![MenuPick::OpenInTab, MenuPick::CopyPicture];
        if self.spell(id).is_some_and(|s| !s.means.is_empty()) {
            picks.push(MenuPick::CopyWhole);
        }
        picks.extend([MenuPick::Edit, MenuPick::Remove]);
        picks
    }

    // ---- Drawing -------------------------------------------------------------------------

    pub(super) fn render_spellbook(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        vec![spell_head(self.spellbook_parts(window, cx))]
    }

    fn spellbook_parts(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let pal = self.theme_mode.palette();
        let add = Button::new("spell-add", "Add a word", pal)
            .icon(assets::PLUS)
            .kind(ButtonKind::Main)
            .keyboard()
            .on_click(
                cx.listener(|this, _, window, cx| this.new_spell("", Vec::new(), window, cx)),
            );
        let mut out = vec![
            PageHeader::new(pal, "Spellbook")
                .trailing(add)
                .into_any_element(),
        ];
        if let Some(problem) = &self.spells.problem {
            out.push(empty_state(problem.clone(), pal));
            return out;
        }
        if self.spells.all.is_empty() {
            let start = Button::new("spells-start", "Add 12 to begin with", pal)
                .on_click(cx.listener(|this, _, _, cx| this.start_spells(cx)));
            out.push(spells_empty(
                "Words that get what you mean",
                "Keep the word for a look, a light or a move, with what it does and a picture \
                 of it. Then copy it into a prompt, or let an agent look it up. Drop or paste a \
                 picture here to start with that.",
                vec![start],
                pal,
            ));
            return out;
        }
        if let Some((input, _)) = &self.spells.find {
            out.push(spell_find(input, pal, window));
        }
        let mut tags = vec![
            Button::new("spell-tag-all", "All", pal)
                .kind(self.tag_kind(None))
                .keyboard()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.spells.tag = None;
                    cx.notify();
                })),
        ];
        for t in self.spell_tags() {
            let id = gpui::SharedString::from(format!("spell-tag-{t}"));
            tags.push(
                Button::new(id, tag_label(&t), pal)
                    .kind(self.tag_kind(Some(&t)))
                    .keyboard()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let on = this.spells.tag.as_ref() == Some(&t);
                        this.spells.tag = (!on).then(|| t.clone());
                        cx.notify();
                    })),
            );
        }
        let look = Segmented::new(
            "spell-look",
            vec!["Wall".into(), "Dictionary".into()],
            usize::from(self.settings.spells_listed),
            pal,
        )
        .keyboard()
        .on_select(cx.listener(|this, i: &usize, _, cx| {
            this.settings.spells_listed = *i == 1;
            this.keep_tabs();
            cx.notify();
        }));
        out.push(spell_bar(tags, look));

        let typed = self.typed_spell(cx);
        let faces: Vec<SpellFace> = self
            .shown_spells(&typed)
            .into_iter()
            .map(|s| self.face(s))
            .collect();
        if faces.is_empty() {
            let word = typed.clone();
            let add = Button::new("spell-add-typed", "Add it", pal)
                .icon(assets::PLUS)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.new_spell(&word, Vec::new(), window, cx)
                }));
            out.push(spells_empty(
                format!("\u{201c}{typed}\u{201d} isn't in here yet"),
                "Try another word for it, or add it. Enter does that too.",
                vec![add],
                pal,
            ));
            return out;
        }
        let on = self.spell_handler(cx);
        let room_px = guide_width(window);
        out.push(if self.settings.spells_listed {
            SpellList {
                palette: pal,
                faces,
                room_px,
                on,
            }
            .into_any_element()
        } else {
            SpellWall {
                palette: pal,
                faces: wall_order(faces),
                room_px,
                on,
            }
            .into_any_element()
        });
        out
    }

    fn tag_kind(&self, tag: Option<&str>) -> ButtonKind {
        if self.spells.tag.as_deref() == tag {
            ButtonKind::Default
        } else {
            ButtonKind::Quiet
        }
    }

    fn spell_handler(&self, cx: &mut Context<Self>) -> SpellHandler {
        let me = cx.entity().downgrade();
        Rc::new(move |ev, window, cx| {
            let _ = me.update(cx, |this, cx| {
                this.keyboard_focus = false;
                match ev {
                    SpellEvent::Open(id, how) => {
                        this.go_to(&Address::Spell(id.clone()), *how, window, cx)
                    }
                    SpellEvent::Copy(id) => this.spell_pick(id, MenuPick::CopyPicture, window, cx),
                    SpellEvent::Menu(id, at) => {
                        this.open_menu_at(MenuFor::Spell(id.clone()), *at);
                        cx.notify();
                    }
                }
            });
        })
    }

    /// A word's own page, or the page of one you're adding.
    pub(super) fn render_spell(
        &self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let pal = self.theme_mode.palette();
        let page = &self.spells.page;
        let new = id.is_empty();
        let back = Button::new("spell-back", "Spellbook", pal)
            .kind(ButtonKind::Quiet)
            .icon(assets::CHEVRON_LEFT)
            .flush(true)
            .keyboard()
            .on_click(cx.listener(|this, _, window, cx| {
                this.go_to(&Address::Spellbook, How::Here, window, cx)
            }));
        let s = self.spell(id).cloned();
        if !new && s.is_none() {
            return vec![
                spell_top(back, vec![]),
                empty_state("That word isn't there any more.", pal),
            ];
        }
        let s = s.unwrap_or_default();
        let mut hands = Vec::new();
        if !new && page.writing.is_none() {
            let edit = cx.listener(|this, _, window, cx| this.edit_spell(true, window, cx));
            hands.push(spell_icon(
                "spell-edit",
                assets::RENAME,
                "Edit",
                pal,
                window,
                cx,
                edit,
            ));
            let gone = s.id.clone();
            let remove = cx.listener(move |this, _, window, cx| {
                this.remove_spell(&gone, window, cx);
            });
            hands.push(spell_icon(
                "spell-remove",
                assets::TRASH,
                "Remove",
                pal,
                window,
                cx,
                remove,
            ));
        }
        let mut top = vec![spell_top(back, hands)];

        top.push(match &page.writing {
            Some(w) => spell_writing(&w.word, &w.means, pal, window),
            None => spell_words(
                &s.word,
                &s.means,
                pal,
                cx.listener(|this, _, window, cx| this.edit_spell(true, window, cx)),
                cx.listener(|this, _, window, cx| this.edit_spell(false, window, cx)),
            ),
        });

        let mut tools = Vec::new();
        if page.writing.is_some() {
            tools.push(
                Button::new("spell-save", if new { "Add it" } else { "Save" }, pal)
                    .kind(ButtonKind::Main)
                    .keyboard()
                    .on_click(cx.listener(|this, _, window, cx| this.save_spell(window, cx)))
                    .into_any_element(),
            );
            let says = if new { "Throw away" } else { "Cancel" };
            tools.push(
                Button::new("spell-cancel", says, pal)
                    .kind(ButtonKind::Quiet)
                    .keyboard()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if new {
                            this.drop_new_spell(window, cx)
                        } else {
                            this.stop_spell_edit(window, cx);
                        }
                    }))
                    .into_any_element(),
            );
        } else {
            let word = s.word.clone();
            tools.push(
                Button::new("spell-copy", "Copy", pal)
                    .kind(ButtonKind::Main)
                    .icon(assets::COPY)
                    .keyboard()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.copy_words(word.clone(), "Copied.", cx)
                    }))
                    .into_any_element(),
            );
        }
        let mine = if new { &page.tags } else { &s.tags };
        for t in mine {
            let (show, off) = (t.clone(), t.clone());
            let show = cx.listener(move |this, _, window, cx| {
                this.spells.tag = Some(show.clone());
                this.go_to(&Address::Spellbook, How::Here, window, cx);
            });
            let off = cx.listener(move |this, _, _, cx| this.set_spell_tag(&off, false, cx));
            tools.push(spell_tag(t, pal, window, cx, show, off));
        }
        match &page.tag {
            Some((input, _)) => {
                tools.push(spell_tag_field(input, pal, window));
                let typed = input.read(cx).value().trim().to_lowercase();
                let others = self.spell_tags().into_iter().filter(|t| {
                    !mine.contains(t) && (typed.is_empty() || t.contains(typed.as_str()))
                });
                for t in others.take(TAGS_OFFERED) {
                    let id = gpui::SharedString::from(format!("spell-give-{t}"));
                    tools.push(
                        Button::new(id, tag_label(&t), pal)
                            .kind(ButtonKind::Quiet)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_spell_tag(&t, true, cx);
                                this.spells.page.tag = None;
                                this.focus_handle.focus(window);
                            }))
                            .into_any_element(),
                    );
                }
            }
            None => tools.push(
                Button::new("spell-tag-new", "Tag", pal)
                    .kind(ButtonKind::Quiet)
                    .icon(assets::PLUS)
                    .keyboard()
                    .on_click(cx.listener(|this, _, window, cx| this.start_tag(window, cx)))
                    .into_any_element(),
            ),
        }
        top.push(spell_tools(tools));

        let pictures: Vec<SpellPicture> = if new {
            let waiting = page.waiting.iter();
            waiting
                .map(|p| SpellPicture::Waiting(p.preview()))
                .collect()
        } else {
            let face = self.face(&s);
            face.pictures
                .into_iter()
                .map(|(p, shape)| SpellPicture::File(p, shape))
                .collect()
        };
        let menu = cx.entity().downgrade();
        let pick = menu.clone();
        let add = menu.clone();
        top.push(
            SpellPictures {
                palette: pal,
                pictures,
                at: page.at,
                room_px: guide_width(window),
                on_pick: Rc::new(move |i, _, cx| {
                    let _ = pick.update(cx, |this, cx| {
                        this.spells.page.at = *i;
                        cx.notify();
                    });
                }),
                on_menu: Rc::new(move |i, at, _, cx| {
                    let _ = menu.update(cx, |this, cx| {
                        this.open_menu_at(MenuFor::SpellPicture(*i), at);
                        cx.notify();
                    });
                }),
                on_add: Rc::new(move |window, cx| {
                    let _ = add.update(cx, |this, cx| this.browse_spell_pictures(window, cx));
                }),
            }
            .into_any_element(),
        );
        if let Some(by) = &s.by {
            top.push(crate::components::saved::saved_muted(
                format!("Added by {}", by),
                pal,
            ));
        }
        vec![spell_head(top)]
    }
}
