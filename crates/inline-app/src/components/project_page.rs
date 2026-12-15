//! The project page's Overview: the account strip and the sheet.

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use inline_core::CheckState;

use crate::components::{
    ClickHandler, FixBox, Link, LinkTone, Sheet, SheetGroup, StrHandler, motion,
};
use crate::needs::ProjectModel;
use crate::theme::{self, Palette, TextStyled};

#[derive(IntoElement)]
pub struct ProjectOverview {
    palette: Palette,
    model: ProjectModel,
    fix_open: bool,
    on_toggle_fix: Option<ClickHandler>,
    on_copy: Option<ClickHandler>,
    on_open_profile: Option<StrHandler>,
}

impl ProjectOverview {
    pub fn new(palette: Palette, model: ProjectModel, fix_open: bool) -> Self {
        Self {
            palette,
            model,
            fix_open,
            on_toggle_fix: None,
            on_copy: None,
            on_open_profile: None,
        }
    }

    pub fn on_toggle_fix(mut self, f: ClickHandler) -> Self {
        self.on_toggle_fix = Some(f);
        self
    }

    pub fn on_copy(mut self, f: ClickHandler) -> Self {
        self.on_copy = Some(f);
        self
    }

    pub fn on_open_profile(mut self, f: StrHandler) -> Self {
        self.on_open_profile = Some(f);
        self
    }
}

fn text(s: impl Into<SharedString>, pal: Palette) -> gpui::AnyElement {
    div()
        .text_token(theme::BODY)
        .text_color(pal.text)
        .child(s.into())
        .into_any_element()
}

fn muted(s: impl Into<SharedString>, pal: Palette) -> gpui::AnyElement {
    div()
        .text_token(theme::BODY)
        .text_color(pal.muted)
        .child(s.into())
        .into_any_element()
}

/// Rows in a group sit 6 apart.
fn stack(rows: Vec<gpui::AnyElement>) -> Vec<gpui::AnyElement> {
    vec![
        div()
            .flex()
            .flex_col()
            .gap(theme::s4())
            .children(rows)
            .into_any_element(),
    ]
}

impl RenderOnce for ProjectOverview {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let m = self.model;

        // The account strip: only when the check says something.
        let strip = m.check.as_ref().and_then(|c| {
            let mismatch = match c.state {
                CheckState::Mismatch => true,
                CheckState::Unknown => false,
                CheckState::Ok | CheckState::NotSet => return None,
            };
            let label = match (self.fix_open, mismatch) {
                (true, true) => "Hide the fix",
                (false, true) => "Show the fix",
                (true, false) => "Hide the commands",
                (false, false) => "Show the commands",
            };
            let has_cmds = !c.commands.is_empty();
            let link = has_cmds.then(|| {
                Link::new(
                    "project-fix",
                    label,
                    if mismatch {
                        LinkTone::Accent
                    } else {
                        LinkTone::Muted
                    },
                    pal,
                )
                .style(theme::BODY_MEDIUM)
                .on_click_opt(self.on_toggle_fix)
            });
            let fix = (self.fix_open && has_cmds).then(|| {
                let mut b = FixBox::new("project-fix-box", pal, c.commands.clone());
                if !mismatch {
                    b = b.note(
                        "Inline never changes git or gh itself. These make the check certain.",
                    );
                }
                if let Some(f) = self.on_copy {
                    b = b.on_copy(f);
                }
                b
            });
            Some(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(theme::s12())
                    .py(theme::strip_pad_y())
                    .px(theme::strip_pad_x())
                    .rounded(theme::r_panel())
                    .bg(pal.surface)
                    .border(theme::hairline(window))
                    .border_color(pal.edge)
                    .child(
                        // One sentence per line, so a long one wraps inside the strip; the
                        // link sits under them.
                        div()
                            .flex()
                            .flex_col()
                            .gap(theme::s4())
                            .children(c.sentences.iter().map(|s| {
                                div()
                                    .text_token(theme::BODY_MEDIUM)
                                    .text_color(if mismatch { pal.text } else { pal.muted })
                                    .child(SharedString::from(s.clone()))
                            }))
                            .when_some(link, |el, l| el.child(div().flex().child(l))),
                    )
                    .when_some(fix, |el, f| el.child(f)),
            )
        });

        let mut folders: Vec<gpui::AnyElement> =
            m.folders.iter().map(|f| text(f.clone(), pal)).collect();
        if m.folders.is_empty() {
            folders.push(muted(
                "No folders yet. Agents find this project only by its repo.",
                pal,
            ));
        }
        for r in &m.remotes {
            folders.push(muted(
                format!("Also matches the repo {r}, so a worktree anywhere finds this project."),
                pal,
            ));
        }

        for repo in &m.repositories {
            let branch = repo.branch.as_deref().unwrap_or("Detached HEAD");
            let folder = repo
                .folder
                .file_name()
                .unwrap_or(repo.folder.as_os_str())
                .to_string_lossy();
            let context = match &repo.commit {
                Some(commit) => {
                    format!("{folder} · {branch} · {}", &commit[..commit.len().min(12)])
                }
                None => format!("{folder} · {branch}"),
            };
            folders.push(muted(context, pal));
        }

        let mut account = vec![match &m.account {
            Some(a) => text(format!("Commits and pushes as {a}."), pal),
            None => muted(
                "Not set. Inline can't check which account commits and pushes here.",
                pal,
            ),
        }];
        match (&m.commit_name, &m.commit_email) {
            (Some(n), Some(e)) => {
                account.push(muted(format!("Commits are authored as {n} <{e}>."), pal))
            }
            (Some(n), None) => account.push(muted(format!("Commits are authored as {n}."), pal)),
            (None, Some(e)) => account.push(muted(format!("Commits are authored with {e}."), pal)),
            (None, None) => {}
        }

        let mut profiles = Vec::new();
        for (i, p) in m.profiles.iter().enumerate() {
            let id = ElementId::NamedInteger("project-profile".into(), i as u64);
            let (h, on_hover) = motion::hover(id.clone(), window, cx);
            let cb = self.on_open_profile.clone().filter(|_| p.exists);
            let name = p.name.clone();
            profiles.push(
                div()
                    .id(id)
                    .mx(-theme::row_pad_x())
                    .px(theme::row_pad_x())
                    .py(theme::row_pad_y())
                    .rounded(theme::r_row())
                    .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
                    .flex()
                    .items_baseline()
                    .gap(theme::s12())
                    .when(cb.is_some(), |el| el.cursor_pointer())
                    .on_hover(on_hover)
                    .when_some(cb, |el, cb| {
                        el.on_click(move |_, window, cx| cb(&name, window, cx))
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_token(theme::BODY_MEDIUM)
                            .text_color(pal.text)
                            .child(SharedString::from(p.title.clone())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_token(theme::BODY)
                            .text_color(pal.muted)
                            .child(SharedString::from(p.when.clone())),
                    )
                    .into_any_element(),
            );
        }
        if profiles.is_empty() {
            profiles.push(muted(
                "None listed. Agents load profiles by their own areas.",
                pal,
            ));
        }

        let tests = vec![match &m.tests {
            Some(t) => text(t.clone(), pal),
            None => muted(
                "Not set. Agents ask you which command proves a change.",
                pal,
            ),
        }];
        let data = vec![match &m.data {
            Some(d) => text(d.clone(), pal),
            None => muted(
                "Not set. Agents ask you before writing large files or test output.",
                pal,
            ),
        }];
        let notes: Vec<gpui::AnyElement> = if m.notes.is_empty() {
            vec![muted(
                "Nothing yet. What you write here, agents read after the lines above.",
                pal,
            )]
        } else {
            m.notes
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| text(l.to_string(), pal))
                .collect()
        };

        let sheet = Sheet::new(pal)
            .group(SheetGroup::new("Folders", stack(folders)))
            .group(SheetGroup::new("Account", stack(account)))
            .group(SheetGroup::new("Associated profiles", profiles))
            .group(SheetGroup::new("Tests", tests))
            .group(SheetGroup::new("Data", data))
            .group(SheetGroup::new("For agents", stack(notes)));

        div()
            .flex()
            .flex_col()
            .gap(theme::s16())
            .when_some(strip, |el, s| el.child(s))
            .child(sheet)
    }
}
