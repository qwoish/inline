//! Where a project stands: its newest picture, what agents are told and the
//! profiles they read here, then how a change is proved, where it lives and who commits.
//! What isn't set yet is said once, together, rather than as a row of "Not set" lines.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, svg,
};
use inline_core::CheckState;

use crate::assets;
use crate::components::things::filled_picture;
use crate::components::{
    ClickHandler, FixBox, Link, LinkTone, StrHandler, guide_part, guide_width, keyboard_target,
    motion,
};
use crate::needs::ProjectModel;
use crate::theme::{self, Palette, TextStyled};

/// The newest picture kept about a project: the saved thing's id, its name and the file.
pub struct Hero {
    pub id: String,
    pub name: String,
    pub path: std::path::PathBuf,
    pub shape: f32,
}

/// A box's name and what it says.
pub type HideHandler = Rc<dyn Fn(&(String, String), &mut Window, &mut App)>;

/// The small Hide at a box's end.
fn hide(
    name: &'static str,
    says: &str,
    on: &Option<HideHandler>,
    pal: Palette,
) -> Option<impl IntoElement + use<>> {
    let (on, what) = (on.clone()?, (name.to_string(), says.to_string()));
    Some(
        Link::new(
            SharedString::from(format!("project-hide-{name}")),
            "Hide",
            LinkTone::Muted,
            pal,
        )
        .style(theme::SMALL_MEDIUM)
        .on_click(move |_, w, cx| on(&what, w, cx)),
    )
}

#[derive(IntoElement)]
pub struct ProjectOverview {
    palette: Palette,
    model: ProjectModel,
    hero: Option<Hero>,
    fix_open: bool,
    on_toggle_fix: Option<ClickHandler>,
    on_copy_fix: Option<ClickHandler>,
    on_copy: Option<StrHandler>,
    on_folder: Option<StrHandler>,
    on_hero: Option<StrHandler>,
    /// What it's tied to, under what agents are told: its profiles, then its boards.
    tied: Vec<AnyElement>,
    /// Stands where the newest picture goes until there's one.
    no_pictures: Option<AnyElement>,
    /// What each hidden box said when it was hidden, by box.
    hidden: Vec<(String, String)>,
    on_hide: Option<HideHandler>,
}

impl ProjectOverview {
    pub fn new(palette: Palette, model: ProjectModel, hero: Option<Hero>, fix_open: bool) -> Self {
        Self {
            palette,
            model,
            hero,
            fix_open,
            on_toggle_fix: None,
            on_copy_fix: None,
            on_copy: None,
            on_folder: None,
            on_hero: None,
            tied: Vec::new(),
            no_pictures: None,
            hidden: Vec::new(),
            on_hide: None,
        }
    }

    /// The parts under what agents are told, each [`left_width`] wide.
    pub fn tied(mut self, parts: Vec<AnyElement>) -> Self {
        self.tied = parts;
        self
    }

    pub fn no_pictures(mut self, el: AnyElement) -> Self {
        self.no_pictures = Some(el);
        self
    }

    /// What's hidden here. A box that says something else by now shows again.
    pub fn hidden(mut self, hidden: Vec<(String, String)>) -> Self {
        self.hidden = hidden;
        self
    }

    /// Hides a box, given its name and what it says now.
    pub fn on_hide(mut self, f: HideHandler) -> Self {
        self.on_hide = Some(f);
        self
    }

    pub fn on_toggle_fix(mut self, f: ClickHandler) -> Self {
        self.on_toggle_fix = Some(f);
        self
    }

    pub fn on_copy_fix(mut self, f: ClickHandler) -> Self {
        self.on_copy_fix = Some(f);
        self
    }

    /// Copies one command.
    pub fn on_copy(mut self, f: StrHandler) -> Self {
        self.on_copy = Some(f);
        self
    }

    pub fn on_folder(mut self, f: StrHandler) -> Self {
        self.on_folder = Some(f);
        self
    }

    /// Opens the picture where it's saved.
    pub fn on_hero(mut self, f: StrHandler) -> Self {
        self.on_hero = Some(f);
        self
    }
}

fn line(s: impl Into<SharedString>, strong: bool, pal: Palette) -> AnyElement {
    div()
        .text_token(theme::BODY)
        .text_color(if strong { pal.text } else { pal.muted })
        .child(s.into())
        .into_any_element()
}

fn lines(rows: Vec<AnyElement>) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme::s4())
        .children(rows)
}

/// How wide the left column is in design px, or the one column on a narrow page.
pub fn left_width(window: &Window) -> f32 {
    let room = guide_width(window);
    if room >= theme::STATUS_TWO_FROM_PX {
        room * 0.6
    } else {
        room
    }
}

/// The separate commands in a project's tests line, which is how people write them:
/// `cargo fmt --check, cargo test`. A comma inside a command has no space after it. Whole
/// sentences stay whole: they're words about checking, not commands.
pub fn commands(tests: &str) -> Vec<String> {
    if tests.contains(". ") || tests.trim_end().ends_with('.') {
        return tests
            .split('\n')
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();
    }
    tests
        .split('\n')
        .flat_map(|l| l.split(", "))
        .map(|c| c.trim().trim_matches('`').trim().to_string())
        .filter(|c| !c.is_empty())
        .collect()
}

impl RenderOnce for ProjectOverview {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let hair = theme::hairline(window);
        let m = self.model;
        let hidden = self.hidden;
        let is_hidden = |name: &str, says: &str| hidden.iter().any(|(n, s)| n == name && s == says);
        let on_hide = self.on_hide;

        // The account strip: only when the check says something.
        let strip = m.check.as_ref().and_then(|c| {
            let mismatch = match c.state {
                CheckState::Mismatch => true,
                CheckState::Unknown => false,
                CheckState::Ok | CheckState::NotSet => return None,
            };
            let says = c.sentences.join("\n");
            if is_hidden("account", &says) {
                return None;
            }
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
                if let Some(f) = self.on_copy_fix {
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
                    .border(hair)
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
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme::s16())
                                    .children(link)
                                    .children(hide("account", &says, &on_hide, pal)),
                            ),
                    )
                    .when_some(fix, |el, f| el.child(f)),
            )
        });

        // How a change is proved: each command copies with a click.
        let proof = match &m.tests {
            Some(t) => {
                let mut col = div().w_full().flex().flex_col().gap(theme::s8());
                for (i, c) in commands(t).into_iter().enumerate() {
                    let id = ElementId::NamedInteger("project-command".into(), i as u64);
                    let (h, on_hover) = motion::hover(id.clone(), window, cx);
                    let copy = self.on_copy.clone();
                    let words = c.clone();
                    col = col.child(
                        keyboard_target(div().id(id), pal, window)
                            .w_full()
                            .flex()
                            .items_start()
                            .gap(theme::s12())
                            .px(theme::s16())
                            .py(theme::s12())
                            .rounded(theme::r_row())
                            .bg(pal.well)
                            .border(hair)
                            .border_color(theme::mix(pal.line, pal.line_strong, h))
                            .cursor_pointer()
                            .on_hover(on_hover)
                            .when_some(copy, |el, f| {
                                el.on_click(move |_, window, cx| f(&words, window, cx))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_token(theme::CODE)
                                    .text_color(pal.text)
                                    .child(SharedString::from(c)),
                            )
                            .child(
                                svg()
                                    .path(assets::COPY)
                                    .size(theme::icon_small())
                                    .mt(theme::s4())
                                    .flex_shrink_0()
                                    .text_color(theme::mix(pal.muted, pal.text, h)),
                            ),
                    );
                }
                col.into_any_element()
            }
            None => div().into_any_element(),
        };
        let mut unset: Vec<&str> = Vec::new();
        if m.tests.is_none() {
            unset.push("Which command proves a change. Until then, agents find it and say which they used.");
        }

        let mut place = Vec::new();
        for (i, f) in m.folders.iter().enumerate() {
            let open = self.on_folder.clone();
            let path = f.clone();
            place.push(
                div()
                    .w_full()
                    .overflow_hidden()
                    .child(
                        Link::new(
                            ElementId::NamedInteger("project-folder".into(), i as u64),
                            f.clone(),
                            LinkTone::Strong,
                            pal,
                        )
                        .style(theme::BODY)
                        .wraps()
                        .when_some(open, |l, open| {
                            l.on_click(move |_, window, cx| open(&path, window, cx))
                        }),
                    )
                    .into_any_element(),
            );
        }
        if m.folders.is_empty() {
            place.push(line(
                "No folders yet. Agents find this project only by its repo.",
                false,
                pal,
            ));
        }
        for repo in &m.repositories {
            let branch = repo.branch.as_deref().unwrap_or("no branch");
            let folder = repo
                .folder
                .file_name()
                .unwrap_or(repo.folder.as_os_str())
                .to_string_lossy();
            place.push(line(
                match &repo.commit {
                    Some(c) => {
                        format!("{folder} is on {branch}, at {}", &c[..c.len().min(12)])
                    }
                    None => format!("{folder} is on {branch}"),
                },
                false,
                pal,
            ));
        }
        for r in &m.remotes {
            place.push(line(format!("Any copy of {r} counts too."), false, pal));
        }

        let mut account = Vec::new();
        match &m.account {
            Some(a) => account.push(line(format!("Commits and pushes as {a}."), true, pal)),
            None => unset.push("Which account commits and pushes here, so Inline can check it."),
        }
        match (&m.commit_name, &m.commit_email) {
            (Some(n), Some(e)) => account.push(line(
                format!("Commits are authored as {n} <{e}>."),
                false,
                pal,
            )),
            (Some(n), None) => {
                account.push(line(format!("Commits are authored as {n}."), false, pal))
            }
            (None, Some(e)) => {
                account.push(line(format!("Commits are authored with {e}."), false, pal))
            }
            (None, None) => {}
        }
        let data = m.data.as_ref().map(|d| line(d.clone(), true, pal));
        if m.data.is_none() {
            unset.push(
                "Where big files go. Until then, agents keep them out of the project's folder.",
            );
        }
        let told = if m.notes.trim().is_empty() {
            line(
                "Nothing yet. Edit project and write under For agents: they read it when they start here.",
                false,
                pal,
            )
        } else {
            div()
                .w_full()
                .flex()
                .flex_col()
                .children(m.notes.lines().filter(|l| !l.trim().is_empty()).map(|l| {
                    div()
                        .py(theme::s12())
                        .border_t(hair)
                        .border_color(pal.line)
                        .text_token(theme::LEAD)
                        .text_color(pal.ink)
                        .child(SharedString::from(
                            l.trim().trim_start_matches(['-', '*', ' ']).to_string(),
                        ))
                }))
                .into_any_element()
        };

        let room = guide_width(window);
        let two = room >= theme::STATUS_TWO_FROM_PX;
        let hero_w = left_width(window);
        let hero = self.hero.map(|hero| {
            let (h, on_hover) = motion::hover("project-hero", window, cx);
            let open = self.on_hero.clone();
            let id = hero.id.clone();
            let tall = (hero_w * hero.shape).clamp(theme::HERO_MIN_PX, theme::HERO_MAX_PX);
            keyboard_target(div().id("project-hero"), pal, window)
                .w_full()
                .rounded(theme::r_card())
                .border(hair)
                .border_color(theme::mix(pal.line, pal.line_strong, h))
                .bg(pal.surface)
                .cursor_pointer()
                .on_hover(on_hover)
                .when_some(open, |el, f| {
                    el.on_click(move |_, window, cx| f(&id, window, cx))
                })
                .child(
                    div()
                        .relative()
                        .m(theme::s4())
                        .h(theme::r(tall))
                        .child(filled_picture(
                            hero.path,
                            pal.surface,
                            theme::CARD_PX - 4.0,
                            false,
                        )),
                )
                .child(
                    div()
                        .px(theme::s16())
                        .pt(theme::s8())
                        .pb(theme::s12())
                        .text_token(theme::LEAD_STRONG)
                        .text_color(pal.text)
                        .truncate()
                        .child(SharedString::from(hero.name)),
                )
        });
        let stack = |parts: Vec<AnyElement>| {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(theme::s32())
                .children(parts)
        };
        // Left: what this project is and what agents read here. Right: the facts.
        let mut left = Vec::new();
        match hero {
            Some(hero) => left.push(hero.into_any_element()),
            None => left.extend(self.no_pictures),
        }
        left.push(guide_part("What agents are told here", None, pal, told));
        left.extend(self.tied);
        let body_line = theme::BODY.line_px * theme::BODY.size_design() / theme::BODY.size_px;
        let mut right = Vec::new();
        if m.tests.is_some() {
            right.push(guide_part("Proves a change works", None, pal, proof));
        }
        right.push(guide_part("Where it is", None, pal, lines(place)));
        if !account.is_empty() {
            right.push(guide_part("Account", None, pal, lines(account)));
        }
        if let Some(d) = data {
            right.push(guide_part("Big files and tests", None, pal, d));
        }
        let unset_says = unset.join("\n");
        if !unset.is_empty() && !is_hidden("unset", &unset_says) {
            right.push(guide_part(
                "Not set yet",
                None,
                pal,
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(theme::s8())
                    .children(unset.into_iter().map(|u| {
                        div()
                            .relative()
                            .w_full()
                            .min_w_0()
                            .pl(theme::r(17.0))
                            .text_token(theme::BODY)
                            .text_color(pal.muted)
                            .child(
                                div()
                                    .absolute()
                                    .left(theme::r(1.0))
                                    .top(theme::r((body_line - 5.0) / 2.0))
                                    .size(theme::r(5.0))
                                    .rounded_full()
                                    .bg(pal.line_strong),
                            )
                            .child(u)
                    }))
                    .children(
                        hide("unset", &unset_says, &on_hide, pal)
                            .map(|h| div().pl(theme::r(17.0)).child(h)),
                    ),
            ));
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::s32())
            .when_some(strip, |el, s| el.child(s))
            .child(
                div()
                    .w_full()
                    .flex()
                    .when(!two, |el| el.flex_col())
                    .gap(theme::r(theme::GUIDE_GAP_PX))
                    .child(
                        div()
                            .when(two, |el| el.w(theme::r(hero_w)).flex_shrink_0())
                            .when(!two, |el| el.w_full())
                            .flex()
                            .flex_col()
                            .child(stack(left)),
                    )
                    .child(
                        div()
                            .when(two, |el| el.flex_1())
                            .when(!two, |el| el.w_full())
                            .min_w_0()
                            .child(stack(right)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::commands;

    #[test]
    fn a_tests_line_becomes_its_commands() {
        assert_eq!(
            commands("cargo fmt --all -- --check, `cargo test --workspace`"),
            ["cargo fmt --all -- --check", "cargo test --workspace"]
        );
        assert_eq!(
            commands("run --only a,b\n\nnpm test"),
            ["run --only a,b", "npm test"]
        );
        assert!(commands("  ").is_empty());
    }
}
