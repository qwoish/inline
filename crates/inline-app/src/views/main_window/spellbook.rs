//! The Spellbook: words you keep for prompting, and what each one does. Typing in its field
//! finds a word and, with Add, keeps a new one. A click on a word copies it.

use std::rc::Rc;

use gpui::{AnyElement, AppContext, Context, Entity, IntoElement, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};
use inline_core::{STARTER_SPELLS, Spell};

use super::shell::{MenuFor, MenuPick};
use super::{ActivePage, MainWindow};
use crate::components::spells::{SpellEvent, SpellLine, spell_fields, spell_lines, spells_empty};
use crate::components::{Button, ButtonKind, PageHeader, empty_state, guide_width};

/// Narrower than this, what a word does goes under it.
const BESIDE_PX: f32 = 620.0;

#[derive(Default)]
pub(super) struct SpellbookUi {
    all: Vec<Spell>,
    /// The file can't be read.
    problem: Option<String>,
    fields: Option<Fields>,
    /// The one being changed, by its id, with fields of its own.
    editing: Option<(String, Fields)>,
}

struct Fields {
    word: Entity<InputState>,
    means: Entity<InputState>,
    _subs: [Subscription; 2],
}

impl MainWindow {
    pub(super) fn open_spellbook(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active_page = ActivePage::Spellbook;
        self.spells.editing = None;
        self.read_spells();
        if self.spells.fields.is_none() {
            self.spells.fields = Some(self.spell_inputs("", "", window, cx));
        }
        cx.notify();
    }

    /// Reads it again, while it's the page you're on.
    pub(super) fn read_spells(&mut self) {
        if self.active_page != ActivePage::Spellbook {
            return;
        }
        match self.vault.spells() {
            Ok(all) => (self.spells.all, self.spells.problem) = (all, None),
            Err(e) => self.spells.problem = Some(e.to_string()),
        }
    }

    fn spell_inputs(
        &mut self,
        word: &str,
        means: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Fields {
        let mut one = |text: &str, hint: &'static str| {
            let text = text.to_string();
            cx.new(|cx| {
                let mut s = InputState::new(window, cx).placeholder(hint);
                s.set_value(text, window, cx);
                s
            })
        };
        let word = one(word, "A word or phrase");
        let means = one(means, "What it does");
        let subs = [&word, &means].map(|i| {
            cx.subscribe_in(i, window, |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } => this.keep_spell(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            })
        });
        Fields {
            word,
            means,
            _subs: subs,
        }
    }

    /// Saves the one being changed, else the one that's typed at the top.
    fn keep_spell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (id, f) = match (&self.spells.editing, &self.spells.fields) {
            (Some((id, f)), _) => (id.clone(), f),
            (None, Some(f)) => (String::new(), f),
            _ => return,
        };
        let mut s = Spell::new(f.word.read(cx).value(), f.means.read(cx).value());
        s.id = id.clone();
        match self.vault.save_spells(vec![s]) {
            Ok(_) => {
                self.spells.editing = None;
                if id.is_empty()
                    && let Some(f) = &self.spells.fields
                {
                    f.means.update(cx, |s, cx| s.set_value("", window, cx));
                    f.word.update(cx, |s, cx| {
                        s.set_value("", window, cx);
                        s.focus(window, cx);
                    });
                }
                self.read_spells();
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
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

    pub(super) fn spell_word(&self, id: &str) -> Option<String> {
        let s = self.spells.all.iter().find(|s| s.id == id)?;
        Some(s.word.clone())
    }

    /// Does what was picked in a word's right-click menu.
    pub(super) fn spell_pick(
        &mut self,
        id: &str,
        pick: MenuPick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.spells.all.iter().find(|s| s.id == id).cloned() else {
            return;
        };
        match pick {
            MenuPick::CopyPicture => self.copy_words(s.word, "Copied.", cx),
            MenuPick::CopyWhole => {
                let whole = format!("{}: {}", s.word, s.means);
                self.copy_words(whole, "Copied.", cx)
            }
            MenuPick::Edit => {
                let f = self.spell_inputs(&s.word, &s.means, window, cx);
                f.word.update(cx, |s, cx| s.focus(window, cx));
                self.spells.editing = Some((s.id, f));
            }
            MenuPick::Remove => {
                match self.vault.remove_spell(id) {
                    Ok(op) => self.push_toast(
                        format!("Removed {}.", s.word),
                        Some("Undo".into()),
                        Some(op),
                        cx,
                    ),
                    Err(e) => self.push_toast(e.to_string(), None, None, cx),
                }
                self.read_spells();
            }
            _ => {}
        }
        cx.notify();
    }

    /// What a word offers besides a click.
    pub(super) fn spell_picks(&self, id: &str) -> Vec<MenuPick> {
        let means = self
            .spells
            .all
            .iter()
            .any(|s| s.id == id && !s.means.is_empty());
        let mut picks = vec![MenuPick::CopyPicture];
        if means {
            picks.push(MenuPick::CopyWhole);
        }
        picks.extend([MenuPick::Edit, MenuPick::Remove]);
        picks
    }

    /// Escape stops changing a word. Says whether one was being changed.
    pub(super) fn stop_spell_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.active_page != ActivePage::Spellbook || self.spells.editing.take().is_none() {
            return false;
        }
        self.focus_handle.focus(window);
        cx.notify();
        true
    }

    pub(super) fn render_spellbook(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let pal = self.theme_mode.palette();
        let mut out = vec![PageHeader::new(pal, "Spellbook").into_any_element()];
        if let Some(problem) = &self.spells.problem {
            out.push(empty_state(problem.clone(), pal));
            return out;
        }
        let typed = self
            .spells
            .fields
            .as_ref()
            .map(|f| f.word.read(cx).value().trim().to_string())
            .unwrap_or_default();
        if let Some(f) = &self.spells.fields {
            let add = Button::new("spell-add", "Add", pal)
                .kind(ButtonKind::Main)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.spells.editing = None;
                    this.keep_spell(window, cx)
                }));
            out.push(spell_fields(&f.word, &f.means, vec![add], pal));
        }
        if self.spells.all.is_empty() {
            let start = Button::new("spells-start", "Start with 12 words", pal)
                .on_click(cx.listener(|this, _, _, cx| this.start_spells(cx)));
            out.push(spells_empty(
                "Words that get what you mean out of a prompt, like \u{201c}rim light\u{201d} or \
                 \u{201c}negative space\u{201d}. Click one later to copy it.",
                Some(start),
                pal,
            ));
            return out;
        }
        let me = cx.entity().downgrade();
        let menu_me = me.clone();
        let on: crate::components::spells::SpellHandler = Rc::new(move |ev, window, cx| {
            let _ = me.update(cx, |this, cx| {
                this.keyboard_focus = false;
                match ev {
                    SpellEvent::Copy(id) => this.spell_pick(id, MenuPick::CopyPicture, window, cx),
                    SpellEvent::Edit(id) => this.spell_pick(id, MenuPick::Edit, window, cx),
                }
            });
        });
        let on_menu: crate::components::spells::SpellMenu = Rc::new(move |id, ev, _, cx| {
            let _ = menu_me.update(cx, |this, cx| {
                this.open_menu_at(MenuFor::Spell(id.to_string()), ev.position);
                cx.notify();
            });
        });
        let narrow = guide_width(window) < BESIDE_PX;
        let lines: Vec<AnyElement> = self
            .spells
            .all
            .iter()
            .filter(|s| s.matches(&typed))
            .map(|s| match &self.spells.editing {
                Some((id, f)) if *id == s.id => {
                    let save = Button::new("spell-save", "Save", pal)
                        .kind(ButtonKind::Main)
                        .on_click(cx.listener(|this, _, window, cx| this.keep_spell(window, cx)));
                    let cancel = Button::new("spell-cancel", "Cancel", pal).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.stop_spell_edit(window, cx);
                        },
                    ));
                    spell_fields(&f.word, &f.means, vec![save, cancel], pal)
                }
                _ => SpellLine {
                    palette: pal,
                    id: s.id.clone(),
                    word: s.word.clone(),
                    means: s.means.clone(),
                    narrow,
                    on: on.clone(),
                    on_menu: on_menu.clone(),
                }
                .into_any_element(),
            })
            .collect();
        out.push(if lines.is_empty() {
            spells_empty("You don't have that one yet. Add keeps it.", None, pal)
        } else {
            spell_lines(lines)
        });
        out
    }
}
