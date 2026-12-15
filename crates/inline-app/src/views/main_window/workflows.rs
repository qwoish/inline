use std::time::Duration;

use gpui::{AnyElement, AppContext, ClipboardItem, Context, Entity, Window};
use gpui_component::input::InputState;
use inline_core::{ProfileText, ProfileTextKind};

use super::{ActivePage, MainWindow};
use crate::components::saved::{
    PromptRowItem, prompt_sheet, saved_actions, saved_button, saved_button_kind, saved_column,
    saved_error, saved_group, saved_input, saved_multiline, saved_muted, saved_quote,
    saved_surface, saved_text, saved_title, workflow_step,
};
use crate::components::{ButtonKind, empty_state};
use crate::theme;

#[derive(Default)]
pub(super) struct WorkflowsUi {
    entries: Vec<ProfileText>,
    opened: Option<String>,
    edit: Option<WorkflowEdit>,
    confirm_remove: Option<String>,
    load_error: Option<String>,
}

struct WorkflowEdit {
    original: Option<ProfileText>,
    kind: ProfileTextKind,
    profile: String,
    title: Entity<InputState>,
    when: Entity<InputState>,
    body: Entity<InputState>,
    error: Option<String>,
    conflict: bool,
}

impl WorkflowsUi {
    pub(super) fn has_draft(&self) -> bool {
        self.edit.is_some()
    }

    pub(super) fn reset(&mut self) {
        self.entries.clear();
        self.opened = None;
        self.edit = None;
        self.confirm_remove = None;
        self.load_error = None;
    }
}

impl MainWindow {
    pub(super) fn open_workflows(&mut self, cx: &mut Context<Self>) {
        self.active_page = ActivePage::Workflows;
        self.review_mode = false;
        self.menu_open = false;
        self.search_open = false;
        self.inbox_open = false;
        self.profile_add_open = false;
        self.copied = false;
        self.gallery.selected_id = None;
        self.scroll_handle.set_offset(gpui::Point::default());
        self.reload_workflows(cx);
    }

    pub(super) fn reload_workflows(&mut self, cx: &mut Context<Self>) {
        if self.active_page != ActivePage::Workflows {
            return;
        }
        self.workflows.entries.clear();
        let mut problems = Vec::new();
        for kind in [ProfileTextKind::Workflow, ProfileTextKind::Prompt] {
            match self
                .vault
                .profile_texts_with_problems(&self.page.profile_name, kind)
            {
                Ok((items, file_problems)) => {
                    self.workflows.entries.extend(items);
                    problems.extend(file_problems);
                }
                Err(error) => problems.push(error.to_string()),
            }
        }
        self.workflows.load_error = (!problems.is_empty()).then(|| problems.join(" "));
        if let Some(ref open_id) = self.workflows.opened
            && !self.workflows.entries.iter().any(|e| &e.id == open_id)
        {
            self.workflows.opened = None;
        }
        if let Some(ref cid) = self.workflows.confirm_remove
            && !self.workflows.entries.iter().any(|e| &e.id == cid)
        {
            self.workflows.confirm_remove = None;
        }
        cx.notify();
    }

    pub(super) fn dismiss_workflows(&mut self, cx: &mut Context<Self>) -> bool {
        if self.workflows.edit.take().is_some() {
            cx.notify();
            return true;
        }
        if self.workflows.opened.take().is_some() {
            self.workflows.confirm_remove = None;
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn edit_workflow(
        &mut self,
        kind: ProfileTextKind,
        original: Option<ProfileText>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workflows.edit.is_some() {
            return;
        }
        let make = |value: String, multiline: bool, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                if multiline {
                    input = input.auto_grow(3, 15);
                }
                input.set_value(value, window, cx);
                input
            })
        };
        let title_input = make(
            original
                .as_ref()
                .map(|item| item.title.clone())
                .unwrap_or_default(),
            false,
            window,
            cx,
        );
        title_input.update(cx, |s, cx| s.focus(window, cx));
        self.workflows.edit = Some(WorkflowEdit {
            kind,
            profile: self.page.profile_name.clone(),
            title: title_input,
            when: make(
                original
                    .as_ref()
                    .and_then(|item| item.when.clone())
                    .unwrap_or_default(),
                false,
                window,
                cx,
            ),
            body: make(
                original
                    .as_ref()
                    .map(|item| item.body.clone())
                    .unwrap_or_default(),
                true,
                window,
                cx,
            ),
            original,
            error: None,
            conflict: false,
        });
        cx.notify();
    }

    fn reload_workflow_edit_latest(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.workflows.edit else {
            return;
        };
        let Some(orig_id) = edit.original.as_ref().map(|item| item.id.clone()) else {
            edit.conflict = false;
            edit.error = None;
            cx.notify();
            return;
        };
        let fresh = self
            .vault
            .profile_texts_with_problems(&edit.profile, edit.kind)
            .ok()
            .and_then(|(items, _)| items.into_iter().find(|item| item.id == orig_id));
        if let Some(latest) = fresh {
            edit.original = Some(latest);
            edit.conflict = false;
            edit.error = None;
            self.push_toast(
                "Loaded the latest version. Click Save to apply your changes.".into(),
                None,
                None,
                cx,
            );
        } else {
            edit.original = None;
            edit.conflict = false;
            edit.error = Some(
                "The original file was removed. Click Save to save your draft as a new entry."
                    .into(),
            );
        }
        cx.notify();
    }

    pub(super) fn save_workflow(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = &self.workflows.edit else {
            return;
        };
        let title = edit.title.read(cx).value();
        let when = edit.when.read(cx).value();
        let body = edit.body.read(cx).value();
        let kind = edit.kind;
        match self.vault.save_profile_text(
            &edit.profile,
            kind,
            edit.original.as_ref(),
            &title,
            Some(&when),
            &body,
        ) {
            Ok(saved) => {
                if kind == ProfileTextKind::Prompt {
                    self.workflows.opened = Some(saved.id);
                }
                self.workflows.edit = None;
                self.reload_from_vault(cx);
                self.push_toast(
                    saved.message,
                    saved.op.as_ref().map(|_| "Undo".into()),
                    saved.op,
                    cx,
                );
            }
            Err(inline_core::Error::Conflict(msg)) => {
                if let Some(edit) = &mut self.workflows.edit {
                    edit.error = Some(msg);
                    edit.conflict = true;
                }
                self.reload_workflows(cx);
                cx.notify();
            }
            Err(error) => {
                if let Some(edit) = &mut self.workflows.edit {
                    edit.error = Some(error.to_string());
                    edit.conflict = false;
                }
                cx.notify();
            }
        }
    }

    fn remove_workflow_click(&mut self, item: &ProfileText, cx: &mut Context<Self>) {
        if self.workflows.confirm_remove.as_deref() != Some(item.id.as_str()) {
            let id = item.id.clone();
            self.workflows.confirm_remove = Some(id.clone());
            cx.notify();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(theme::REMOVE_CONFIRM_MS))
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view.workflows.confirm_remove.as_deref() == Some(id.as_str()) {
                        view.workflows.confirm_remove = None;
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        }
        self.workflows.confirm_remove = None;
        match self.vault.remove_profile_text(item) {
            Ok(op) => {
                if self.workflows.opened.as_deref() == Some(item.id.as_str()) {
                    self.workflows.opened = None;
                }
                self.reload_from_vault(cx);
                self.push_toast("Removed.".into(), Some("Undo".into()), Some(op), cx);
            }
            Err(error) => self.push_toast(error.to_string(), None, None, cx),
        }
    }

    pub(super) fn render_workflows_body(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let pal = self.theme_mode.palette();
        let mut out = Vec::new();
        if let Some(error) = &self.workflows.load_error {
            out.push(saved_error(error.clone(), pal));
        }
        if let Some(edit) = &self.workflows.edit {
            let mut controls = vec![
                saved_title(
                    match (edit.kind, edit.original.is_some()) {
                        (ProfileTextKind::Workflow, true) => "Edit workflow".into(),
                        (ProfileTextKind::Workflow, false) => "New workflow".into(),
                        (ProfileTextKind::Prompt, true) => "Edit prompt".into(),
                        (ProfileTextKind::Prompt, false) => "New prompt".into(),
                    },
                    pal,
                ),
                saved_input("Title", &edit.title, pal),
            ];
            if edit.kind == ProfileTextKind::Workflow {
                controls.push(saved_input("When to use it", &edit.when, pal));
            }
            controls.push(saved_multiline(
                if edit.kind == ProfileTextKind::Workflow {
                    "Numbered steps"
                } else {
                    "Prompt text"
                },
                &edit.body,
                pal,
            ));
            if let Some(error) = &edit.error {
                controls.push(saved_error(error.clone(), pal));
            }
            let mut actions = vec![
                saved_button_kind(
                    "save-workflow",
                    "Save",
                    ButtonKind::Main,
                    pal,
                    cx.listener(|this, _, _, cx| this.save_workflow(cx)),
                ),
                saved_button_kind(
                    "cancel-workflow",
                    "Cancel",
                    ButtonKind::Quiet,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.workflows.edit = None;
                        cx.notify();
                    }),
                ),
            ];
            if edit.conflict {
                actions.insert(
                    1,
                    saved_button(
                        "reload-workflow-latest",
                        "Reload latest",
                        pal,
                        cx.listener(|this, _, _, cx| this.reload_workflow_edit_latest(cx)),
                    ),
                );
            }
            controls.push(saved_actions(actions));
            out.push(saved_surface(pal, controls));
        }
        if self.workflows.entries.is_empty() && self.workflows.edit.is_none() {
            out.push(empty_state(
                "This profile has no workflows or prompts yet. Use Add to create one.",
                pal,
            ));
            out.push(saved_actions(vec![
                saved_button(
                    "empty-new-workflow",
                    "Add workflow",
                    pal,
                    cx.listener(|this, _, window, cx| {
                        this.edit_workflow(ProfileTextKind::Workflow, None, window, cx);
                    }),
                ),
                saved_button_kind(
                    "empty-new-prompt",
                    "Add prompt",
                    ButtonKind::Quiet,
                    pal,
                    cx.listener(|this, _, window, cx| {
                        this.edit_workflow(ProfileTextKind::Prompt, None, window, cx);
                    }),
                ),
            ]));
            return out;
        }
        let workflows: Vec<_> = self
            .workflows
            .entries
            .iter()
            .filter(|item| item.kind == ProfileTextKind::Workflow)
            .map(|item| self.render_workflow_card(item, cx))
            .collect();
        if !workflows.is_empty() {
            out.push(saved_group("Workflows", workflows, pal));
        }
        let prompts: Vec<_> = self
            .workflows
            .entries
            .iter()
            .filter(|item| item.kind == ProfileTextKind::Prompt)
            .collect();
        if !prompts.is_empty() {
            let rows = prompts
                .into_iter()
                .map(|item| {
                    let id = item.id.clone();
                    let open = self.workflows.opened.as_deref() == Some(item.id.as_str());
                    let body = open.then(|| self.render_prompt_body(item, cx));
                    PromptRowItem {
                        id: item.id.clone(),
                        title: item.title.clone(),
                        open,
                        on_toggle: Box::new(cx.listener(move |this, _, _, cx| {
                            if this.workflows.opened.as_deref() == Some(id.as_str()) {
                                this.workflows.opened = None;
                            } else {
                                this.workflows.opened = Some(id.clone());
                            }
                            this.workflows.confirm_remove = None;
                            cx.notify();
                        })),
                        body,
                    }
                })
                .collect();
            out.push(saved_group("Prompts", vec![prompt_sheet(pal, rows)], pal));
        }
        out
    }

    fn render_workflow_card(&self, item: &ProfileText, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.theme_mode.palette();
        let original = item.clone();
        let delete = item.clone();
        let confirming = self.workflows.confirm_remove.as_deref() == Some(item.id.as_str());
        let mut detail = vec![saved_title(item.title.clone(), pal)];
        if let Some(when) = &item.when
            && !when.trim().is_empty()
        {
            detail.push(saved_muted(when.clone(), pal));
        }
        if let Some(quote) = item.user_said() {
            detail.push(saved_quote(format!("\u{201c}{quote}\u{201d}"), pal));
        }
        detail.extend(
            item.body
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(|line| workflow_step(line, pal)),
        );
        detail.push(saved_actions(vec![
            saved_button_kind(
                gpui::SharedString::from(format!("edit-workflow-{}", item.id)),
                "Edit",
                ButtonKind::Quiet,
                pal,
                cx.listener(move |this, _, window, cx| {
                    this.edit_workflow(
                        ProfileTextKind::Workflow,
                        Some(original.clone()),
                        window,
                        cx,
                    );
                }),
            ),
            saved_button_kind(
                gpui::SharedString::from(format!("remove-workflow-{}", item.id)),
                if confirming {
                    "Click again to remove"
                } else {
                    "Remove"
                },
                if confirming {
                    ButtonKind::Danger
                } else {
                    ButtonKind::Quiet
                },
                pal,
                cx.listener(move |this, _, _, cx| this.remove_workflow_click(&delete, cx)),
            ),
        ]));
        saved_surface(pal, detail)
    }

    fn render_prompt_body(&self, item: &ProfileText, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.theme_mode.palette();
        let original = item.clone();
        let delete = item.clone();
        let body = item.body.clone();
        let confirming = self.workflows.confirm_remove.as_deref() == Some(item.id.as_str());
        let mut detail = Vec::new();
        if !body.trim().is_empty() {
            detail.push(saved_text(body.clone(), pal));
        }
        let mut buttons = vec![
            saved_button_kind(
                gpui::SharedString::from(format!("edit-prompt-{}", item.id)),
                "Edit",
                ButtonKind::Quiet,
                pal,
                cx.listener(move |this, _, window, cx| {
                    this.edit_workflow(ProfileTextKind::Prompt, Some(original.clone()), window, cx);
                }),
            ),
            saved_button_kind(
                gpui::SharedString::from(format!("remove-prompt-{}", item.id)),
                if confirming {
                    "Click again to remove"
                } else {
                    "Remove"
                },
                if confirming {
                    ButtonKind::Danger
                } else {
                    ButtonKind::Quiet
                },
                pal,
                cx.listener(move |this, _, _, cx| this.remove_workflow_click(&delete, cx)),
            ),
        ];
        if self.clipboard_allowed {
            buttons.insert(
                0,
                saved_button(
                    gpui::SharedString::from(format!("copy-prompt-{}", item.id)),
                    "Copy",
                    pal,
                    cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(body.clone()));
                        this.push_toast("Copied.".into(), None, None, cx);
                    }),
                ),
            );
        }
        detail.push(saved_actions(buttons));
        saved_column(detail)
    }
}
