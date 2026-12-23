use std::path::PathBuf;

use gpui::{AnyElement, AppContext, Context, IntoElement, PathPromptOptions, SharedString, Window};
use gpui_component::input::InputState;
use inline_core::{Project, ProjectDraft, ProjectEdit, ProjectFacts, ProjectRepository};

use super::{ActivePage, MainWindow};
use crate::components::saved::{
    saved_actions, saved_button, saved_error, saved_heading, saved_input, saved_multiline,
    saved_surface, saved_text,
};
use crate::components::{Button, ButtonKind, PageHeader, back_link};
use crate::tabs::Address;

type Fact = fn(&mut ProjectFacts) -> &mut String;

/// What agents are told besides the name: its label, what stands in an empty field, and where
/// it goes.
const FACTS: [(&str, &str, Fact); 6] = [
    ("For agents", "What every agent should know here", |f| {
        &mut f.notes
    }),
    (
        "Test command",
        "What proves a change, such as npm test",
        |f| &mut f.tests,
    ),
    ("Big files", "Where large files and test output go", |f| {
        &mut f.data
    }),
    ("Account", "The account it's pushed as", |f| &mut f.account),
    ("Commit name", "As in Git", |f| &mut f.commit_name),
    ("Commit email", "As in Git", |f| &mut f.commit_email),
];

enum ProjectSource {
    New(Box<ProjectDraft>),
    Existing(Project),
}

pub(super) struct ProjectEditor {
    source: ProjectSource,
    title: gpui::Entity<InputState>,
    purpose: gpui::Entity<InputState>,
    /// The rest of the file, in the order of `FACTS`.
    facts: Vec<gpui::Entity<InputState>>,
    folders: Vec<PathBuf>,
    profiles: Vec<String>,
    repositories: Vec<ProjectRepository>,
    error: Option<String>,
    conflict: bool,
}

/// What a toast's Undo carries when it brings a hidden box back.
pub(super) const BOX: &str = "box-show:";

impl MainWindow {
    /// The boxes hidden on this project's page, and what each said when it was.
    pub(super) fn boxes_hidden(&self, project: &str) -> Vec<(String, String)> {
        let start = format!("{project}/");
        self.settings
            .boxes_hidden
            .iter()
            .filter_map(|(k, says)| Some((k.strip_prefix(&start)?.to_string(), says.clone())))
            .collect()
    }

    /// What waits for you, without what you hid on a project's page.
    pub(super) fn needs_shown(&self) -> Vec<crate::needs::NeedItem> {
        self.home
            .needs
            .iter()
            .filter(|n| {
                let crate::needs::NeedTarget::Account(name) = &n.target else {
                    return true;
                };
                let Some(says) = self.settings.boxes_hidden.get(&format!("{name}/account")) else {
                    return true;
                };
                let title = self
                    .projects_cache
                    .iter()
                    .find(|p| p.name == *name)
                    .map_or_else(|| name.clone(), |p| p.title());
                let first = says.lines().next().unwrap_or_default();
                crate::needs::account_sentence(&title, first) != n.sentence
            })
            .cloned()
            .collect()
    }

    /// Hides a box until it says something else.
    pub(super) fn hide_box(
        &mut self,
        project: &str,
        name: &str,
        says: &str,
        cx: &mut Context<Self>,
    ) {
        let key = format!("{project}/{name}");
        self.settings
            .boxes_hidden
            .insert(key.clone(), says.to_string());
        self.keep_tabs();
        self.push_toast(
            "Hidden. It's back when it has something else to say.".into(),
            Some("Undo".into()),
            Some(format!("{BOX}{key}")),
            cx,
        );
    }

    /// Whether this toast's Undo brings a hidden box back.
    pub(super) fn unhide_box(&mut self, op: &str, cx: &mut Context<Self>) -> bool {
        let Some(key) = op.strip_prefix(BOX) else {
            return false;
        };
        self.settings.boxes_hidden.remove(key);
        self.keep_tabs();
        cx.notify();
        true
    }

    /// Brings back every box hidden on this project's page.
    pub(super) fn unhide_boxes(&mut self, project: &str, cx: &mut Context<Self>) {
        let start = format!("{project}/");
        self.settings
            .boxes_hidden
            .retain(|k, _| !k.starts_with(&start));
        self.keep_tabs();
        cx.notify();
    }

    pub(super) fn browse_project_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.file_picker_allowed || self.project_browse_pending {
            return;
        }
        self.project_browse_pending = true;
        let page = self.active_page.clone();
        let editor = self.project_editor.is_some();
        let choice = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Choose project folders".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = choice.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.project_browse_pending = false;
                if view.active_page != page || view.project_editor.is_some() != editor {
                    return;
                }
                match result {
                    Ok(Ok(Some(folders))) => view.receive_project_folders(folders, window, cx),
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => view.project_problem(error.to_string(), false, cx),
                    Err(_) => view.project_problem("The folder picker closed.".into(), false, cx),
                }
            });
        })
        .detach();
    }

    pub(super) fn receive_project_folders(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        if let Some(editor) = &mut self.project_editor {
            let same_project = match &editor.source {
                ProjectSource::Existing(project) => Some(project.name.as_str()),
                ProjectSource::New(_) => None,
            };
            match self.vault.inspect_project_folders(&paths, same_project) {
                Ok(info) => {
                    append_unique(&mut editor.folders, info.folders);
                    if same_project.is_none() {
                        append_unique(&mut editor.profiles, info.profiles);
                    }
                    append_unique(&mut editor.repositories, info.repositories);
                    editor.error = None;
                    editor.conflict = false;
                    cx.notify();
                }
                Err(error) => self.project_problem(error.to_string(), false, cx),
            }
            return;
        }
        let result = self
            .vault
            .inspect_project_folder(&paths[0])
            .and_then(|draft| {
                let info = self.vault.inspect_project_folders(&paths, None)?;
                let mut defaults = draft.defaults.clone();
                defaults.folders = info.folders;
                append_unique(&mut defaults.profiles, info.profiles);
                Ok((draft, defaults, info.repositories))
            });
        match result {
            Ok((draft, defaults, repositories)) => {
                self.project_editor = Some(ProjectEditor::new(
                    ProjectSource::New(Box::new(draft)),
                    defaults,
                    repositories,
                    window,
                    cx,
                ));
                self.active_page = ActivePage::NewProject;
                self.search_open = false;
                self.inbox_open = false;
                self.profile_add_open = false;
                self.scroll_handle.set_offset(gpui::Point::default());
                cx.notify();
            }
            Err(error) => self.project_problem(error.to_string(), false, cx),
        }
    }

    pub(super) fn begin_project_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project_editor.is_some() {
            return;
        }
        let ActivePage::Project(name) = &self.active_page else {
            return;
        };
        match self.vault.project(name) {
            Ok(project) => {
                let repositories = self.vault.project_repositories(&project);
                let defaults = ProjectEdit {
                    title: project.title(),
                    purpose: project.purpose().unwrap_or_default(),
                    folders: project.folders().into_iter().map(PathBuf::from).collect(),
                    // One that was deleted since isn't offered, and goes when this is saved.
                    profiles: project
                        .profiles()
                        .into_iter()
                        .filter(|p| self.vault.profile_exists(p))
                        .collect(),
                    facts: Some(project.facts()),
                };
                self.project_editor = Some(ProjectEditor::new(
                    ProjectSource::Existing(project),
                    defaults,
                    repositories,
                    window,
                    cx,
                ));
                cx.notify();
            }
            Err(error) => self.project_problem(error.to_string(), false, cx),
        }
    }

    fn reload_project_edit_latest(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.project_editor else {
            return;
        };
        let ProjectSource::Existing(existing) = &editor.source else {
            editor.conflict = false;
            editor.error = None;
            cx.notify();
            return;
        };
        let name = existing.name.clone();
        match self.vault.project(&name) {
            Ok(latest) => {
                editor.source = ProjectSource::Existing(latest);
                editor.conflict = false;
                editor.error = None;
                self.push_toast(
                    "Loaded the latest version. Click Save project to apply your changes.".into(),
                    None,
                    None,
                    cx,
                );
            }
            Err(error) => {
                editor.conflict = false;
                editor.error = Some(error.to_string());
            }
        }
        cx.notify();
    }

    pub(super) fn cancel_project_edit(&mut self, cx: &mut Context<Self>) {
        self.project_editor = None;
        if self.active_page == ActivePage::NewProject {
            self.go_home(cx);
        }
        cx.notify();
    }

    pub(super) fn save_project_editor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.project_editor else {
            return;
        };
        let input = ProjectEdit {
            title: editor.title.read(cx).value().to_string(),
            purpose: editor.purpose.read(cx).value().to_string(),
            folders: editor.folders.clone(),
            profiles: editor.profiles.clone(),
            facts: Some(editor.facts_typed(cx)),
        };
        let new = matches!(editor.source, ProjectSource::New(_));
        let result = match &editor.source {
            ProjectSource::New(draft) => self.vault.create_project(draft, input),
            ProjectSource::Existing(project) => self.vault.edit_project(project, input),
        };
        match result {
            Ok(saved) => {
                self.project_editor = None;
                self.reload_from_vault(cx);
                self.open_project(&saved.id, cx);
                if new {
                    self.made_for_category(&Address::Project(saved.id.clone(), false), cx);
                }
                self.push_toast(
                    saved.message,
                    saved.op.as_ref().map(|_| "Undo".into()),
                    saved.op,
                    cx,
                );
            }
            Err(inline_core::Error::Conflict(msg)) => {
                self.project_problem(msg, true, cx);
                self.reload_from_vault(cx);
            }
            Err(error) => self.project_problem(error.to_string(), false, cx),
        }
    }

    fn project_problem(&mut self, error: String, conflict: bool, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.project_editor {
            editor.error = Some(error);
            editor.conflict = conflict;
            cx.notify();
        } else {
            self.push_toast(error, None, None, cx);
        }
    }

    pub(super) fn render_project_editor(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editor = self.project_editor.as_ref()?;
        let pal = self.theme_mode.palette();
        let new = matches!(editor.source, ProjectSource::New(_));
        let mut content = Vec::new();
        if new {
            content.push(back_link(
                "Home",
                pal,
                Box::new(cx.listener(|this, _, _, cx| this.cancel_project_edit(cx))),
            ));
            content.push(PageHeader::new(pal, "New project").into_any_element());
        }
        content.extend([
            saved_input("Name", &editor.title, pal),
            saved_input("Purpose", &editor.purpose, pal),
            saved_heading("Folders", pal),
        ]);
        for (idx, folder) in editor.folders.iter().enumerate() {
            let remove = Button::new(
                SharedString::from(format!("remove-project-folder-{idx}")),
                "Remove folder",
                pal,
            )
            .keyboard()
            .kind(ButtonKind::Quiet)
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(editor) = &mut this.project_editor
                    && idx < editor.folders.len()
                {
                    editor.folders.remove(idx);
                    cx.notify();
                }
            }));
            content.push(crate::components::saved::project_folder_row(
                folder.display().to_string(),
                remove,
                pal,
            ));
        }
        content.push(saved_actions(vec![
            Button::new("browse-project-folders", "Browse for folders", pal)
                .keyboard()
                .on_click(
                    cx.listener(|this, _, window, cx| this.browse_project_folders(window, cx)),
                )
                .into_any_element(),
        ]));
        let visible_repositories: Vec<_> = editor
            .repositories
            .iter()
            .filter(|repo| {
                let repo_str = repo.folder.to_string_lossy();
                editor.folders.iter().any(|folder| {
                    let folder_str = folder.to_string_lossy();
                    inline_core::folder_contains(&repo_str, folder)
                        || inline_core::folder_contains(&folder_str, &repo.folder)
                })
            })
            .collect();
        if !visible_repositories.is_empty() {
            content.push(saved_heading("Repository", pal));
            for repo in visible_repositories {
                let branch = repo.branch.as_deref().unwrap_or("Detached HEAD");
                let rev = repo.commit.as_deref().map(|id| &id[..id.len().min(12)]);
                let folder = repo
                    .folder
                    .file_name()
                    .unwrap_or(repo.folder.as_os_str())
                    .to_string_lossy();
                let summary = match rev {
                    Some(rev) => format!("{folder} · {branch} · {rev}"),
                    None => format!("{folder} · {branch}"),
                };
                content.push(saved_text(summary, pal));
            }
        }
        for (i, (label, _, _)) in FACTS.iter().enumerate() {
            let field = if i == 0 { saved_multiline } else { saved_input };
            content.push(field(label, &editor.facts[i], pal));
        }
        content.push(saved_heading("Associated profiles", pal));
        let entries = self
            .page
            .switcher
            .iter()
            .filter(|profile| profile.name != "main")
            .map(|profile| {
                let selected = editor.profiles.contains(&profile.name);
                let name = profile.name.clone();
                let label = if selected {
                    format!("✓ {}", profile.title)
                } else {
                    profile.title.clone()
                };
                Button::new(
                    SharedString::from(format!("project-profile-{name}")),
                    SharedString::from(label),
                    pal,
                )
                .keyboard()
                .kind(ButtonKind::Quiet)
                .selected(selected)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(editor) = &mut this.project_editor {
                        if editor.profiles.contains(&name) {
                            editor.profiles.retain(|profile| profile != &name);
                        } else {
                            editor.profiles.push(name.clone());
                        }
                        cx.notify();
                    }
                }))
                .into_any_element()
            })
            .collect();
        content.push(saved_actions(entries));
        if let Some(error) = &editor.error {
            content.push(saved_error(error.clone(), pal));
        }
        let mut actions = vec![
            Button::new("cancel-project-edit", "Cancel", pal)
                .keyboard()
                .kind(ButtonKind::Quiet)
                .on_click(cx.listener(|this, _, _, cx| this.cancel_project_edit(cx)))
                .into_any_element(),
            Button::new("save-project-edit", "Save project", pal)
                .keyboard()
                .kind(ButtonKind::Main)
                .on_click(cx.listener(|this, _, _, cx| this.save_project_editor(cx)))
                .into_any_element(),
        ];
        if editor.conflict {
            actions.insert(
                1,
                saved_button(
                    "reload-project-latest",
                    "Reload latest",
                    pal,
                    cx.listener(|this, _, _, cx| this.reload_project_edit_latest(cx)),
                ),
            );
        }
        if let ProjectSource::Existing(project) = &editor.source {
            let name = project.name.clone();
            actions.push(
                Button::new("delete-project", "Delete project", pal)
                    .keyboard()
                    .kind(ButtonKind::Quiet)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.delete_project(&name, window, cx)
                    }))
                    .into_any_element(),
            );
        }
        content.push(saved_actions(actions));
        Some(saved_surface(pal, content))
    }
}

fn append_unique<T: PartialEq>(values: &mut Vec<T>, next: Vec<T>) {
    for value in next {
        if !values.contains(&value) {
            values.push(value);
        }
    }
}

impl ProjectEditor {
    fn facts_typed(&self, cx: &gpui::App) -> ProjectFacts {
        let mut facts = ProjectFacts::default();
        for ((_, _, put), input) in FACTS.iter().zip(&self.facts) {
            *put(&mut facts) = input.read(cx).value().to_string();
        }
        facts
    }

    fn new(
        source: ProjectSource,
        defaults: ProjectEdit,
        repositories: Vec<ProjectRepository>,
        window: &mut Window,
        cx: &mut Context<MainWindow>,
    ) -> Self {
        let title = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(defaults.title, window, cx);
            state
        });
        let purpose = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(defaults.purpose, window, cx);
            state
        });
        // A new one has what its folder says already.
        let mut said = defaults.facts.unwrap_or_else(|| match &source {
            ProjectSource::New(draft) => draft.facts(),
            ProjectSource::Existing(project) => project.facts(),
        });
        let facts = FACTS
            .iter()
            .enumerate()
            .map(|(i, (_, hint, of))| {
                let value = std::mem::take(of(&mut said));
                cx.new(|cx| {
                    let state = InputState::new(window, cx).placeholder(*hint);
                    let mut state = if i == 0 {
                        state.auto_grow(3, 12)
                    } else {
                        state
                    };
                    state.set_value(value, window, cx);
                    state
                })
            })
            .collect();
        Self {
            source,
            facts,
            title,
            purpose,
            folders: defaults.folders,
            profiles: defaults.profiles,
            repositories,
            error: None,
            conflict: false,
        }
    }
}
