//! The Skills page: the groups at the left, the skills of one of them,
//! and what the open one is for in a raised piece beside them. A narrow page shows fewer of
//! the three at once.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, Entity, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, UniformListScrollHandle,
    Window, div, prelude::FluentBuilder, svg, uniform_list,
};
use gpui_component::input::InputState;
use inline_core::Skill;

use crate::assets;
use crate::components::notes::Anchor;
use crate::components::shelves::{self, room_for};
use crate::components::written::Written;
use crate::components::{
    Button, ButtonKind, anchored, empty_state, icon_button, plain_input, raised,
};
use crate::theme::{self, Palette, TextStyled};

/// The search in the page's top.
const FIND_PX: f32 = 340.0;

/// What the list shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shelf {
    /// New, or changed since you last looked.
    News,
    Linked,
    All,
    Group(String),
}

impl Shelf {
    pub fn holds(&self, s: &Skill) -> bool {
        match self {
            // Which those are isn't in the skill itself: the page knows.
            Shelf::News => false,
            Shelf::Linked => !s.profiles.is_empty(),
            Shelf::All => true,
            Shelf::Group(g) => s.group == *g,
        }
    }

    pub fn title(&self) -> String {
        match self {
            Shelf::News => "New or changed".into(),
            Shelf::Linked => "Linked to profiles".into(),
            Shelf::All => "Everything".into(),
            Shelf::Group(g) => g.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillEvent {
    Show(Shelf),
    Open(String),
    /// Back to the list, on a page too narrow for both.
    Close,
    Copy,
    OpenFile,
    Profile(String),
    Unlink(String),
    /// The menus: profiles to link to, groups to move to, and what to show.
    LinkMenu,
    GroupMenu,
    ShelfMenu,
    /// You've seen what's new about this one, or about all of them.
    Seen(Option<String>),
}

pub type SkillHandler = Rc<dyn Fn(&SkillEvent, &mut Window, &mut App) + 'static>;

/// The open skill.
#[derive(Clone)]
pub struct OpenSkill {
    pub skill: Skill,
    /// What its file says, as much as is shown.
    pub body: String,
    pub more: bool,
    /// The profiles it's in: their names and titles.
    pub linked: Vec<(String, String)>,
    /// `New since you last looked`, when it is.
    pub news: Option<&'static str>,
    /// What's in its folder, once that's counted, and what's unusual about it.
    pub inside: Option<(String, Option<String>)>,
    pub note: Entity<InputState>,
    pub link_at: Anchor,
    pub group_at: Anchor,
    pub scroll: ScrollHandle,
}

/// The search in the page's top, which the whole page follows.
pub fn skill_find(input: &Entity<InputState>, pal: Palette, window: &Window) -> AnyElement {
    div()
        .w(theme::r(FIND_PX))
        .h(theme::r(40.0))
        .px(theme::s16())
        .flex()
        .items_center()
        .gap(theme::s12())
        .rounded(theme::r_row())
        .bg(pal.well)
        .border(theme::hairline(window))
        .border_color(pal.line_strong)
        .child(
            svg()
                .path(assets::SEARCH)
                .size(theme::icon_small())
                .flex_shrink_0()
                .text_color(pal.muted),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_token(theme::BODY)
                .text_color(pal.text)
                .child(plain_input(input, theme::BODY)),
        )
        .into_any_element()
}

/// How many there are, beside the page's name.
pub fn skill_count(n: usize, pal: Palette) -> AnyElement {
    div()
        .pt(theme::s4())
        .text_token(theme::BODY)
        .text_color(pal.muted)
        .child(SharedString::from(format!("{n} on this PC")))
        .into_any_element()
}

/// What the page says when there's nothing to show.
pub fn skill_none(sentence: impl Into<SharedString>, pal: Palette) -> AnyElement {
    div()
        .px(theme::r(theme::PAGE_EDGE_PX))
        .child(empty_state(sentence, pal))
        .into_any_element()
}

#[derive(IntoElement)]
pub struct SkillShelf {
    pub palette: Palette,
    pub shelves: Vec<(Shelf, usize)>,
    pub now: Shelf,
    /// The ones it shows, in order.
    pub rows: Rc<Vec<SkillRow>>,
    /// What's said in place of rows, when there are none.
    pub none: String,
    pub open: Option<OpenSkill>,
    pub list: UniformListScrollHandle,
    pub shelf_at: Anchor,
    pub width_px: f32,
    pub on: SkillHandler,
}

/// One line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRow {
    pub name: String,
    pub says: String,
    /// The profiles it's linked to, by title.
    pub linked: String,
    /// `New` or `Changed`, until you've seen it.
    pub news: Option<&'static str>,
    pub open: bool,
}

impl RenderOnce for SkillShelf {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let room = room_for(self.width_px);
        let only_open = !room.beside && self.open.is_some();
        let groups = (room.groups).then(|| self.groups(window, cx));
        let list = (!only_open).then(|| self.list(!room.groups));
        let open = (self.open.as_ref()).map(|o| self.opened(o, only_open, window, cx));
        shelves::three(self.width_px, groups, list, open)
    }
}

impl SkillShelf {
    fn does(&self, e: SkillEvent) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        let on = self.on.clone();
        move |_, w, cx| on(&e, w, cx)
    }

    fn groups(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        // What isn't a group of Inline's or yours stands a little apart.
        let own = |s: &Shelf| matches!(s, Shelf::Group(_));
        let all: Vec<shelves::Group> = (self.shelves.iter().enumerate())
            .map(|(i, (s, n))| shelves::Group {
                title: s.title(),
                count: *n,
                apart: own(s) && i > 0 && !own(&self.shelves[i - 1].0),
            })
            .collect();
        let now = self.shelves.iter().position(|(s, _)| *s == self.now);
        let names: Vec<Shelf> = self.shelves.iter().map(|(s, _)| s.clone()).collect();
        let on = shelves::by_index(&self.on, move |i| {
            names.get(i).cloned().map(SkillEvent::Show)
        });
        let now = now.unwrap_or(usize::MAX);
        shelves::groups("skill-groups", &all, now, self.palette, &on, window, cx)
    }

    fn list(&self, with_shelf: bool) -> AnyElement {
        let pal = self.palette;
        let rows = self.rows.clone();
        let on = self.on.clone();
        let body = if rows.is_empty() {
            shelves::nothing(self.none.clone(), pal)
        } else {
            let words = shelves::words_px(self.width_px, self.open.is_some(), 0.0);
            uniform_list("skill-list", rows.len(), move |range, window, cx| {
                range
                    .map(|i| skill_row(&rows[i], words, pal, &on, window, cx))
                    .collect()
            })
            .size_full()
            .track_scroll(self.list.clone())
            .into_any_element()
        };
        let mut top = Vec::new();
        if with_shelf {
            top.push(anchored(
                self.shelf_at.clone(),
                Button::new("skills-shelf", self.now.title(), pal)
                    .icon(assets::CHEVRON_DOWN)
                    .keyboard()
                    .on_click(self.does(SkillEvent::ShelfMenu)),
            ));
        }
        if self.now == Shelf::News {
            top.push(
                Button::new("skills-seen", "I've seen these", pal)
                    .keyboard()
                    .on_click(self.does(SkillEvent::Seen(None)))
                    .into_any_element(),
            );
        }
        shelves::list(top, body, &self.list)
    }

    fn opened(&self, o: &OpenSkill, alone: bool, window: &mut Window, cx: &mut App) -> AnyElement {
        let pal = self.palette;
        let s = &o.skill;
        let words = |t: String| shelves::words(t, pal);
        let mut links = div().flex().flex_wrap().items_center().gap(theme::r(6.0));
        for (name, title) in &o.linked {
            let go = self.does(SkillEvent::Profile(name.clone()));
            let off = self.does(SkillEvent::Unlink(name.clone()));
            links = links.child(
                raised(
                    div()
                        .relative()
                        .h(theme::ctl_height())
                        .pl(theme::ctl_pad_x())
                        .pr(theme::s4())
                        .rounded(theme::r_ctl())
                        .flex()
                        .items_center()
                        .gap(theme::s4()),
                    pal,
                    window,
                )
                .child(
                    div()
                        .id(ElementId::Name(format!("skill-in-{name}").into()))
                        .cursor_pointer()
                        .text_token(theme::SMALL_MEDIUM)
                        .text_color(pal.text)
                        .on_click(go)
                        .child(SharedString::from(title.clone())),
                )
                .child(
                    icon_button(
                        ElementId::Name(format!("skill-off-{name}").into()),
                        assets::CLOSE,
                        pal,
                        window,
                        cx,
                    )
                    .on_click(off),
                ),
            );
        }
        links = links.child(anchored(
            o.link_at.clone(),
            Button::new("skill-link", "Profile", pal)
                .kind(ButtonKind::Quiet)
                .icon(assets::PLUS)
                .keyboard()
                .flush(o.linked.is_empty())
                .on_click(self.does(SkillEvent::LinkMenu)),
        ));
        let read_by = match s.read_by() {
            all if all.is_empty() => "No tool by itself".to_string(),
            all => all.join(", "),
        };
        let note = div()
            .w_full()
            .px(theme::s12())
            .py(theme::r(7.0))
            .rounded(theme::r_ctl())
            .bg(pal.well)
            .border(theme::hairline(window))
            .border_color(pal.line)
            .text_color(pal.text)
            .child(plain_input(&o.note, theme::BODY));
        // Many of these say when to use them at great length, for the agent. Yours comes first
        // to read: what it is, and a hint of the rest.
        let says = inline_core::truncate(&s.says, 150);
        let top = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_start()
            .justify_between()
            .gap(theme::s12())
            .child(
                div()
                    .min_w_0()
                    .text_token(theme::TITLE)
                    .text_color(pal.text)
                    .child(SharedString::from(s.name.clone())),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .gap(theme::s8())
                    .child(
                        Button::new("skill-file", "Open file", pal)
                            .keyboard()
                            .on_click(self.does(SkillEvent::OpenFile)),
                    )
                    .child(
                        Button::new("skill-copy", "Copy", pal)
                            .kind(ButtonKind::Main)
                            .keyboard()
                            .tooltip("Copies a line that tells an agent to use it", None)
                            .on_click(self.does(SkillEvent::Copy)),
                    ),
            );
        let inside = div()
            .when(alone, |el| {
                el.child(
                    div().pb(theme::s8()).flex().child(
                        Button::new("skill-back", "Back to the list", pal)
                            .kind(ButtonKind::Quiet)
                            .icon(assets::CHEVRON_LEFT)
                            .flush(true)
                            .keyboard()
                            .on_click(self.does(SkillEvent::Close)),
                    ),
                )
            })
            .child(top)
            .when_some(o.news, |el, news| {
                let seen = SkillEvent::Seen(Some(s.name.clone()));
                el.child(
                    div()
                        .pt(theme::s8())
                        .flex()
                        .items_center()
                        .gap(theme::s12())
                        .child(
                            div()
                                .text_token(theme::BODY_MEDIUM)
                                .text_color(pal.text)
                                .child(news),
                        )
                        .child(
                            Button::new("skill-seen", "Seen", pal)
                                .keyboard()
                                .on_click(self.does(seen)),
                        ),
                )
            })
            .child(
                div()
                    .pt(theme::s8())
                    .pb(theme::s16())
                    .child(words(says).text_color(pal.ink)),
            )
            .child(shelves::fact("Linked to", links, pal))
            .child(shelves::fact("Read by", words(read_by), pal))
            .child(shelves::fact(
                "Group",
                div().flex().child(anchored(
                    o.group_at.clone(),
                    Button::new("skill-group", s.group.clone(), pal)
                        .icon(assets::CHEVRON_DOWN)
                        .keyboard()
                        .on_click(self.does(SkillEvent::GroupMenu)),
                )),
                pal,
            ))
            .child(shelves::fact("Use it for", note, pal))
            .when_some(o.inside.clone(), |el, (files, unusual)| {
                let said =
                    div()
                        .flex()
                        .flex_col()
                        .child(words(files))
                        .when_some(unusual, |el, u| {
                            el.child(
                                div()
                                    .text_token(theme::SMALL)
                                    .text_color(pal.muted)
                                    .child(SharedString::from(u)),
                            )
                        });
                el.child(shelves::fact("In its folder", said, pal))
            })
            .when(s.differs, |el| {
                el.child(
                    div()
                        .pt(theme::s8())
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .child(
                            "Your tools don't all have the same version of it. This is the \
                             first one Inline finds.",
                        ),
                )
            })
            .child(
                div()
                    .mt(theme::s16())
                    .mb(theme::s16())
                    .w_full()
                    .h(theme::hairline(window))
                    .bg(pal.line),
            )
            .child(Written::new("skill-body", pal, o.body.clone(), 14.5))
            .when(o.more, |el| {
                el.child(
                    div()
                        .pt(theme::s16())
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .child("There's more in the file."),
                )
            });
        shelves::sheet("skill-open", inside, &o.scroll, pal, window)
    }
}

fn skill_row(
    s: &SkillRow,
    words: f32,
    pal: Palette,
    on: &SkillHandler,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = ElementId::Name(format!("skill-{}", s.name).into());
    let cut = |t: &str, style, px| SharedString::from(theme::cut_to(t, style, px, window));
    let end = SharedString::from(s.news.map_or_else(|| s.linked.clone(), str::to_string));
    // The name goes first: what's beside it gets at most half.
    let end = cut(&end, theme::SMALL, words / 2.0);
    let beside = theme::text_width(&end, theme::SMALL, window) + 12.0;
    let name = cut(&s.name, theme::BODY_STRONG, words - beside);
    let says = cut(&s.says, theme::SMALL, words);
    let (on, open) = (on.clone(), SkillEvent::Open(s.name.clone()));
    let row = shelves::line(
        id,
        s.open,
        pal,
        move |_, w, cx| on(&open, w, cx),
        window,
        cx,
    )
    .flex()
    .flex_col()
    .justify_center()
    .gap(theme::r(1.0));
    shelves::line_room()
        .child(
            row.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s12())
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_token(theme::BODY_STRONG)
                            .text_color(pal.text)
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_token(theme::SMALL)
                            .text_color(if s.news.is_some() { pal.text } else { pal.ink })
                            .child(end),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(says),
            ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shelf_holds_its_own() {
        let mut s = Skill {
            group: "Design".into(),
            ..Skill::default()
        };
        assert!(Shelf::All.holds(&s) && Shelf::Group("Design".into()).holds(&s));
        assert!(!Shelf::Linked.holds(&s) && !Shelf::Group("Code".into()).holds(&s));
        s.profiles.push("ui".into());
        assert!(Shelf::Linked.holds(&s));
    }
}
