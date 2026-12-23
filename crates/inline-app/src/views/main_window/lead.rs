//! A project's orchestrator on its page: the key on the cover and what it opens.

use std::rc::Rc;

use gpui::{AnyElement, AppContext, Context, Entity, IntoElement, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};

use super::MainWindow;
use crate::components::lead::{LeadPanel, LeadPick, lead_key};
use crate::components::notes::Anchor;
use crate::components::{FloatAlign, How, anchored, dismiss_layer, float_at};
use crate::tabs::Address;

#[derive(Default)]
pub(super) struct LeadUi {
    open: bool,
    naming: Option<(Entity<InputState>, Subscription)>,
    anchor: Anchor,
}

impl LeadUi {
    pub(super) fn close(&mut self) {
        self.open = false;
        self.naming = None;
    }
}

impl MainWindow {
    /// The key on a project's cover.
    pub(super) fn lead_key(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let name = self
            .project
            .as_ref()
            .and_then(|m| m.lead.as_ref())
            .map(|d| d.name.clone());
        let on = cx.listener(|this, _, window, cx| {
            this.keyboard_focus = false;
            this.lead.open = true;
            this.lead.naming = None;
            let none = this.project.as_ref().is_none_or(|m| m.lead.is_none());
            if none {
                this.name_lead(window, cx);
            }
            cx.notify();
        });
        let key = lead_key(
            name.as_deref(),
            self.theme_mode.palette(),
            window,
            cx,
            Box::new(on),
        );
        anchored(self.lead.anchor.clone(), key)
    }

    fn name_lead(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self
            .project
            .as_ref()
            .and_then(|m| m.lead.as_ref())
            .map(|d| d.name.clone())
            .unwrap_or_default();
        let input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("A name");
            s.set_value(now, window, cx);
            s.focus(window, cx);
            s
        });
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.lead_pick(&LeadPick::Save, window, cx);
            }
        });
        self.lead.naming = Some((input, sub));
        cx.notify();
    }

    /// Closes what's open about it. Says whether something was.
    pub(super) fn close_lead(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.lead.open {
            return false;
        }
        self.lead.close();
        self.focus_handle.focus(window);
        cx.notify();
        true
    }

    fn set_lead(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.as_ref().map(|m| m.name.clone()) else {
            return;
        };
        match self.vault.set_lead(&project, name, None) {
            Ok(op) => {
                self.close_lead(window, cx);
                self.reload_from_vault(cx);
                let says = if name.is_empty() {
                    "Nobody leads this project now.".to_string()
                } else {
                    format!("{name} leads this project. The next chat here takes the name.")
                };
                self.push_toast(says, Some("Undo".into()), Some(op), cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    fn lead_pick(&mut self, pick: &LeadPick, window: &mut Window, cx: &mut Context<Self>) {
        match pick {
            LeadPick::File(path) => {
                if self.file_picker_allowed
                    && let Err(e) = crate::platform::open_in_external_editor(path)
                {
                    self.push_toast(e, None, None, cx);
                }
            }
            LeadPick::Messages => {
                let name = self
                    .project
                    .as_ref()
                    .and_then(|m| m.lead.as_ref())
                    .map(|d| d.name.clone());
                self.close_lead(window, cx);
                if let Some(name) = name {
                    self.go_to(&Address::Agent(name), How::Here, window, cx);
                }
            }
            LeadPick::Rename => self.name_lead(window, cx),
            LeadPick::Off => self.set_lead("", window, cx),
            LeadPick::Save => {
                let typed = self.lead.naming.as_ref();
                let name = typed.map(|(i, _)| i.read(cx).value().trim().to_string());
                if let Some(name) = name.filter(|n| !n.is_empty()) {
                    self.set_lead(&name, window, cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn render_lead(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.lead.open {
            return None;
        }
        let panel = LeadPanel {
            palette: self.theme_mode.palette(),
            desk: self.project.as_ref()?.lead.clone(),
            now: crate::model::now_unix_secs(),
            naming: self.lead.naming.as_ref().map(|(i, _)| i.clone()),
            on_pick: Rc::new(
                cx.listener(|this, pick: &LeadPick, window, cx| this.lead_pick(pick, window, cx)),
            ),
        };
        let placed = float_at(
            "lead-float",
            self.lead.anchor.get(),
            FloatAlign::Right,
            panel.into_any_element(),
            window,
            cx,
        );
        Some(dismiss_layer(
            "lead-layer",
            placed,
            cx.listener(|this, _, window, cx| {
                this.close_lead(window, cx);
            }),
        ))
    }
}
