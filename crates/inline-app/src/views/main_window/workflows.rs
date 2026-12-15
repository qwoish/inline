use gpui::{AnyElement, AppContext, ClipboardItem, Context, Entity, IntoElement, Window};
use gpui_component::input::InputState;
use inline_core::{ProfileText, ProfileTextKind};
use std::rc::Rc;

use super::{ActivePage, MainWindow};
use crate::components::saved::{
    saved_actions, saved_button, saved_input, saved_multiline, saved_surface, saved_text,
};
use crate::components::{Button, PageHeader, StrHandler, TitleList, TitleListRow, empty_state};

#[derive(Default)]
pub(super) struct WorkflowsUi {
    entries: Vec<ProfileText>,
    opened: Option<String>,
    edit: Option<WorkflowEdit>,
    error: Option<String>,
}

struct WorkflowEdit {
    original: Option<ProfileText>,
    kind: ProfileTextKind,
    profile: String,
    title: Entity<InputState>,
    when: Entity<InputState>,
    body: Entity<InputState>,
}

impl WorkflowsUi {
    pub(super) fn has_draft(&self) -> bool {
        self.edit.is_some()
    }
}

impl MainWindow {
    pub(super) fn open_workflows(&mut self, cx: &mut Context<Self>) {
        self.active_page = ActivePage::Workflows;
        self.reload_workflows(cx);
    }

    pub(super) fn reload_workflows(&mut self, cx: &mut Context<Self>) {
        if self.active_page != ActivePage::Workflows {
            return;
        }
        self.workflows.entries.clear();
        self.workflows.error = None;
        for kind in [ProfileTextKind::Workflow, ProfileTextKind::Prompt] {
            match self.vault.profile_texts(&self.page.profile_name, kind) {
                Ok(items) => self.workflows.entries.extend(items),
                Err(error) => self.workflows.error = Some(error.to_string()),
            }
        }
        cx.notify();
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
        self.workflows.edit = Some(WorkflowEdit {
            kind,
            profile: self.page.profile_name.clone(),
            title: make(
                original
                    .as_ref()
                    .map(|item| item.title.clone())
                    .unwrap_or_default(),
                false,
                window,
                cx,
            ),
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
        });
        cx.notify();
    }

    fn save_workflow(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = &self.workflows.edit else {
            return;
        };
        let title = edit.title.read(cx).value();
        let when = edit.when.read(cx).value();
        let body = edit.body.read(cx).value();
        match self.vault.save_profile_text(
            &edit.profile,
            edit.kind,
            edit.original.as_ref(),
            &title,
            Some(&when),
            &body,
        ) {
            Ok(saved) => {
                self.workflows.opened = Some(saved.id);
                self.workflows.edit = None;
                self.reload_workflows(cx);
                self.push_toast(
                    saved.message,
                    saved.op.as_ref().map(|_| "Undo".into()),
                    saved.op,
                    cx,
                );
            }
            Err(error) => {
                self.workflows.error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    pub(super) fn render_workflows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let pal = self.theme_mode.palette();
        let mut out = vec![
            PageHeader::new(pal, self.page.title.clone())
                .when("Workflows and reusable prompts")
                .trailing(
                    Button::new("back-from-workflows", "Rules", pal)
                        .keyboard()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.active_page = ActivePage::Profile;
                            cx.notify();
                        })),
                )
                .trailing(saved_button(
                    "new-workflow",
                    "Add workflow",
                    pal,
                    cx.listener(|this, _, window, cx| {
                        this.edit_workflow(ProfileTextKind::Workflow, None, window, cx);
                    }),
                ))
                .trailing(saved_button(
                    "new-prompt",
                    "Add prompt",
                    pal,
                    cx.listener(|this, _, window, cx| {
                        this.edit_workflow(ProfileTextKind::Prompt, None, window, cx);
                    }),
                ))
                .into_any_element(),
        ];
        if let Some(error) = &self.workflows.error {
            out.push(saved_text(error.clone(), pal));
        }
        if let Some(edit) = &self.workflows.edit {
            let mut controls = vec![saved_input("Title", &edit.title, pal)];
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
            controls.push(saved_actions(vec![
                saved_button(
                    "save-workflow",
                    "Save",
                    pal,
                    cx.listener(|this, _, _, cx| this.save_workflow(cx)),
                ),
                saved_button(
                    "cancel-workflow",
                    "Cancel",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.workflows.edit = None;
                        this.workflows.error = None;
                        cx.notify();
                    }),
                ),
            ]));
            out.push(saved_surface(pal, controls));
        }
        if self.workflows.entries.is_empty() {
            out.push(empty_state(
                "This profile has no workflows or prompts yet.",
                pal,
            ));
        }
        let workflows: Vec<_> = self
            .workflows
            .entries
            .iter()
            .filter(|item| item.kind == ProfileTextKind::Workflow)
            .map(|item| self.render_workflow_item(item, cx))
            .collect();
        if !workflows.is_empty() {
            out.push(crate::components::saved::saved_group(
                "Workflows",
                workflows,
                pal,
            ));
        }
        let prompts: Vec<_> = self
            .workflows
            .entries
            .iter()
            .filter(|item| item.kind == ProfileTextKind::Prompt)
            .collect();
        if !prompts.is_empty() {
            let open: StrHandler = Rc::new(cx.listener(|this, id: &str, _, cx| {
                this.workflows.opened = Some(id.to_owned());
                cx.notify();
            }));
            let rows = prompts
                .iter()
                .map(|item| TitleListRow::plain(&item.id, &item.title))
                .collect();
            out.push(
                TitleList::new("prompt-list", pal, rows)
                    .keyboard()
                    .heading("Prompts")
                    .on_open(open)
                    .into_any_element(),
            );
            if let Some(item) = prompts
                .into_iter()
                .find(|item| Some(item.id.as_str()) == self.workflows.opened.as_deref())
            {
                out.push(self.render_workflow_item(item, cx));
            }
        }
        out
    }

    fn render_workflow_item(&self, item: &ProfileText, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.theme_mode.palette();
        let kind = item.kind;
        let original = item.clone();
        let delete = item.clone();
        let body = item.body.clone();
        let mut detail = vec![saved_text(item.title.clone(), pal)];
        if let Some(when) = &item.when {
            detail.push(saved_text(when.clone(), pal));
        }
        if let Some(quote) = item.user_said() {
            detail.push(saved_text(format!("“{quote}”"), pal));
        }
        if kind == ProfileTextKind::Workflow {
            detail.extend(
                body.lines()
                    .filter(|line| !line.trim().is_empty())
                    .map(|line| crate::components::saved::workflow_step(line, pal)),
            );
        } else {
            detail.push(saved_text(body.clone(), pal));
        }
        let mut buttons = vec![
            saved_button(
                gpui::SharedString::from(format!("edit-workflow-{}", item.id)),
                "Edit",
                pal,
                cx.listener(move |this, _, window, cx| {
                    this.edit_workflow(kind, Some(original.clone()), window, cx);
                }),
            ),
            saved_button(
                gpui::SharedString::from(format!("remove-workflow-{}", item.id)),
                "Remove",
                pal,
                cx.listener(
                    move |this, _, _, cx| match this.vault.remove_profile_text(&delete) {
                        Ok(op) => {
                            this.workflows.opened = None;
                            this.reload_workflows(cx);
                            this.push_toast("Removed.".into(), Some("Undo".into()), Some(op), cx);
                        }
                        Err(error) => this.push_toast(error.to_string(), None, None, cx),
                    },
                ),
            ),
        ];
        if kind == ProfileTextKind::Prompt && self.clipboard_allowed {
            buttons.insert(
                0,
                saved_button(
                    "copy-prompt",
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
        saved_surface(pal, detail)
    }
}
