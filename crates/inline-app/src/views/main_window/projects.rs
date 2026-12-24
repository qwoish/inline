use std::path::PathBuf;

use gpui::{AnyElement, AppContext, Context, IntoElement, PathPromptOptions, SharedString, Window};
use gpui_component::input::InputState;
use inline_core::{Project, ProjectDraft, ProjectEdit, ProjectFacts, ProjectRepository};

use super::shell::MenuFor;
use super::{ActivePage, MainWindow};
use crate::assets;
use crate::components::saved::{saved_input, saved_multiline, saved_muted};
use crate::components::{
    Button, ButtonKind, FormPart, PageHeader, ProjectForm, back_link, form_fields, form_list,
};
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
    pub(super) profiles: Vec<String>,
    repositories: Vec<ProjectRepository>,
    error: Option<String>,
    conflict: bool,
}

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
        let was = self.settings.arranged();
        self.settings
            .boxes_hidden
            .insert(format!("{project}/{name}"), says.to_string());
        let op = self.arranged(was, "Hid a box on a project", cx);
        self.push_toast(
            "Hidden. It's back when it has something else to say.".into(),
            Some("Undo".into()),
            op,
            cx,
        );
    }

    /// Brings back every box hidden on this project's page.
    pub(super) fn unhide_boxes(&mut self, project: &str, cx: &mut Context<Self>) {
        let was = self.settings.arranged();
        let start = format!("{project}/");
        self.settings
            .boxes_hidden
            .retain(|k, _| !k.starts_with(&start));
        self.arranged(was, "Showed the hidden boxes", cx);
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

    /// Has agents load a profile in the project being edited, or not. Kept when it's saved.
    pub(super) fn editor_profile(&mut self, name: &str, on: bool, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.project_editor {
            editor.profiles.retain(|p| p != name);
            if on {
                editor.profiles.push(name.to_string());
            }
            cx.notify();
        }
    }

    fn drop_editor_folder(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.project_editor
            && at < editor.folders.len()
        {
            editor.folders.remove(at);
            cx.notify();
        }
    }

    /// Cancel and Save, which stand on the cover as well as under the fields.
    pub(super) fn project_editor_buttons(
        &self,
        at: &'static str,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let pal = self.theme_mode.palette();
        let Some(editor) = &self.project_editor else {
            return Vec::new();
        };
        let new = matches!(editor.source, ProjectSource::New(_));
        let id = |what: &str| SharedString::from(format!("{at}-{what}"));
        let mut out = vec![
            Button::new(id("cancel"), "Cancel", pal)
                .keyboard()
                .kind(ButtonKind::Quiet)
                .on_click(cx.listener(|this, _, _, cx| this.cancel_project_edit(cx)))
                .into_any_element(),
        ];
        if editor.conflict {
            out.push(
                Button::new(id("reload"), "Reload latest", pal)
                    .keyboard()
                    .on_click(cx.listener(|this, _, _, cx| this.reload_project_edit_latest(cx)))
                    .into_any_element(),
            );
        }
        out.push(
            Button::new(id("save"), if new { "Make project" } else { "Save" }, pal)
                .keyboard()
                .kind(ButtonKind::Main)
                .on_click(cx.listener(|this, _, _, cx| this.save_project_editor(cx)))
                .into_any_element(),
        );
        out
    }

    pub(super) fn render_project_editor(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(editor) = self.project_editor.as_ref() else {
            return Vec::new();
        };
        let pal = self.theme_mode.palette();
        let mut page = Vec::new();
        if matches!(editor.source, ProjectSource::New(_)) {
            page.push(back_link(
                "Home",
                pal,
                Box::new(cx.listener(|this, _, _, cx| this.cancel_project_edit(cx))),
            ));
            page.push(PageHeader::new(pal, "New project").into_any_element());
        }
        // The fields in the order of `FACTS`, one line each but the first.
        let fact = |i: usize| {
            let field = if i == 0 { saved_multiline } else { saved_input };
            field(FACTS[i].0, &editor.facts[i], pal)
        };
        let remove = |id: String| {
            Button::new(SharedString::from(id), "Remove", pal)
                .keyboard()
                .kind(ButtonKind::Quiet)
        };

        let profiles = editor
            .profiles
            .iter()
            .map(|name| {
                let on = name.clone();
                (
                    self.vault.profile_title(name),
                    remove(format!("project-drop-profile-{name}")).on_click(
                        cx.listener(move |this, _, _, cx| this.editor_profile(&on, false, cx)),
                    ),
                )
            })
            .collect();
        let choose = Button::new("project-choose", "Choose profiles", pal)
            .keyboard()
            .on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                this.open_menu_at(MenuFor::EditorProfiles, ev.position());
                cx.notify();
            }));

        let folders = editor
            .folders
            .iter()
            .enumerate()
            .map(|(i, folder)| {
                (
                    folder.display().to_string(),
                    remove(format!("remove-project-folder-{i}")).on_click(
                        cx.listener(move |this, _, _, cx| this.drop_editor_folder(i, cx)),
                    ),
                )
            })
            .collect();
        let browse = Button::new("browse-project-folders", "Add a folder", pal)
            .keyboard()
            .on_click(cx.listener(|this, _, window, cx| this.browse_project_folders(window, cx)));
        let mut place = vec![form_list(
            assets::PROJECTS,
            folders,
            "No folder yet. It needs one.",
            browse,
            pal,
            window,
        )];
        place.extend(editor.repositories_shown().map(|repo| {
            let folder = repo.folder.file_name().unwrap_or(repo.folder.as_os_str());
            let on = repo.branch.as_deref().unwrap_or("no branch");
            let says = format!("{} is a Git repo, on {on}.", folder.to_string_lossy());
            saved_muted(says, pal)
        }));

        let parts = vec![
            FormPart {
                name: "What it is",
                says: "Its name, and one line on what it's for.",
                fields: vec![
                    saved_input("Name", &editor.title, pal),
                    saved_input("Purpose", &editor.purpose, pal),
                ],
            },
            FormPart {
                name: "What agents read",
                says: "They get your words here and are told to load these profiles. Main is always read.",
                fields: vec![
                    form_list(
                        assets::PROFILES,
                        profiles,
                        "Only Main so far.",
                        choose,
                        pal,
                        window,
                    ),
                    fact(0),
                ],
            },
            FormPart {
                name: "Where it is",
                says: "An agent that starts in one of these folders is in this project.",
                fields: place,
            },
            FormPart {
                name: "How it's checked",
                says: "Leave these empty and agents find out themselves.",
                fields: vec![fact(1), fact(2)],
            },
            FormPart {
                name: "Who it's pushed as",
                says: "Inline warns you when Git is about to use another account.",
                fields: vec![fact(3), form_fields(vec![fact(4), fact(5)], window)],
            },
        ];
        let away = match &editor.source {
            ProjectSource::Existing(project) => {
                let name = project.name.clone();
                Some(
                    Button::new("delete-project", "Delete project", pal)
                        .keyboard()
                        .kind(ButtonKind::Quiet)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.delete_project(&name, window, cx)
                        }))
                        .into_any_element(),
                )
            }
            ProjectSource::New(_) => None,
        };
        page.push(
            ProjectForm::new(pal, parts)
                .error(editor.error.clone())
                .away(away)
                .done(self.project_editor_buttons("project-form", cx))
                .into_any_element(),
        );
        page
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
    /// The repos of the folders it still has.
    fn repositories_shown(&self) -> impl Iterator<Item = &ProjectRepository> {
        self.repositories.iter().filter(|repo| {
            let top = repo.folder.to_string_lossy();
            self.folders.iter().any(|folder| {
                inline_core::folder_contains(&top, folder)
                    || inline_core::folder_contains(&folder.to_string_lossy(), &repo.folder)
            })
        })
    }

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
