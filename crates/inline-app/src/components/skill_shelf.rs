//! The Skills page: the groups at the left, the skills of one of them,
//! and what the open one is for in a raised piece beside them. A narrow page shows fewer of
//! the three at once.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Div, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, div, prelude::FluentBuilder, svg, uniform_list,
};
use gpui_component::input::InputState;
use gpui_component::scroll::Scrollbar;
use inline_core::Skill;

use crate::assets;
use crate::components::notes::Anchor;
use crate::components::written::Written;
use crate::components::{
    Button, ButtonKind, anchored, empty_state, icon_button, keyboard_target, motion, plain_input,
    raised,
};
use crate::theme::{self, Palette, TextStyled};

/// A line about the open skill, whether it holds a button or only words, in design px.
const FACT_PX: f32 = 42.0;
/// The groups, the open skill, and one row.
const GROUPS_PX: f32 = 222.0;
const OPEN_PX: f32 = 460.0;
const ROW_PX: f32 = 62.0;
const GROUP_PX: f32 = 34.0;
const GAP_PX: f32 = 16.0;
/// From these widths there's room for the open one beside the list, and for the groups.
const ALL_FROM_PX: f32 = 960.0;
const GROUPS_FROM_PX: f32 = 600.0;
/// The names of what's said about a skill.
const LABEL_PX: f32 = 92.0;
/// The search in the page's top.
const FIND_PX: f32 = 340.0;

/// What the list shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shelf {
    Linked,
    All,
    Group(String),
}

impl Shelf {
    pub fn holds(&self, s: &Skill) -> bool {
        match self {
            Shelf::Linked => !s.profiles.is_empty(),
            Shelf::All => true,
            Shelf::Group(g) => s.group == *g,
        }
    }

    pub fn title(&self) -> String {
        match self {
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
    pub note: Entity<InputState>,
    pub link_at: Anchor,
    pub group_at: Anchor,
    pub scroll: ScrollHandle,
}

/// Which of the three parts fit beside each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
    pub groups: bool,
    pub beside: bool,
}

pub fn room_for(width_px: f32) -> Room {
    Room {
        groups: width_px >= GROUPS_FROM_PX,
        beside: width_px >= ALL_FROM_PX,
    }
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
    pub open: bool,
}

impl RenderOnce for SkillShelf {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let room = room_for(self.width_px);
        // Too narrow for both, the open one stands where the list was.
        let only_open = !room.beside && self.open.is_some();
        let groups = (room.groups).then(|| self.groups(window, cx));
        let list = (!only_open).then(|| self.list(!room.groups));
        let open = self.open.as_ref().map(|o| {
            let el = self.opened(o, only_open, window, cx);
            div()
                .h_full()
                .min_w_0()
                .when(room.beside, |el| el.w(theme::r(OPEN_PX)).flex_shrink_0())
                .when(!room.beside, |el| el.flex_1())
                .child(el)
        });
        div()
            .size_full()
            .min_h_0()
            .px(theme::r(theme::PAGE_EDGE_PX))
            .flex()
            .gap(theme::r(GAP_PX))
            .children(groups)
            .children(list)
            .children(open)
    }
}

impl SkillShelf {
    fn does(&self, e: SkillEvent) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        let on = self.on.clone();
        move |_, w, cx| on(&e, w, cx)
    }

    fn groups(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        let pal = self.palette;
        let mut column = div()
            .id("skill-groups")
            .w(theme::r(GROUPS_PX))
            .h_full()
            .flex_shrink_0()
            .overflow_y_scroll()
            .pb(theme::s24())
            .flex()
            .flex_col()
            .gap(theme::r(1.0));
        for (i, (shelf, n)) in self.shelves.iter().enumerate() {
            let title = shelf.title();
            let id = ElementId::Name(format!("skills-{title}").into());
            let (h, on_hover) = motion::hover(id.clone(), window, cx);
            let now = *shelf == self.now;
            let row = keyboard_target(div().id(id), pal, window)
                .relative()
                .w_full()
                .h(theme::r(GROUP_PX))
                .flex_shrink_0()
                .px(theme::s12())
                .rounded(theme::r_ctl())
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s8())
                .cursor_pointer()
                .on_hover(on_hover)
                .on_click(self.does(SkillEvent::Show(shelf.clone())));
            let row = match now {
                true => raised(row, pal, window),
                false => row.bg(theme::mix(pal.surface.opacity(0.0), pal.surface, h)),
            };
            // The two that aren't groups stand a little apart.
            if i > 0 && matches!(shelf, Shelf::Group(_)) && self.shelves[i - 1].0 == Shelf::All {
                column = column.child(div().h(theme::s12()).flex_shrink_0());
            }
            column = column.child(
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_token(theme::BODY_MEDIUM)
                        .text_color(if now { pal.text } else { pal.ink })
                        .child(SharedString::from(title)),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .child(SharedString::from(n.to_string())),
                ),
            );
        }
        column.into_any_element()
    }

    fn list(&self, with_shelf: bool) -> AnyElement {
        let pal = self.palette;
        let rows = self.rows.clone();
        let on = self.on.clone();
        let body = if rows.is_empty() {
            div()
                .p(theme::s12())
                .text_token(theme::BODY)
                .text_color(pal.muted)
                .child(SharedString::from(self.none.clone()))
                .into_any_element()
        } else {
            uniform_list("skill-list", rows.len(), move |range, window, cx| {
                range
                    .map(|i| skill_row(&rows[i], pal, &on, window, cx))
                    .collect()
            })
            .size_full()
            .track_scroll(self.list.clone())
            .into_any_element()
        };
        let shelf = with_shelf.then(|| {
            div().flex_shrink_0().pb(theme::s8()).child(
                div().flex().child(anchored(
                    self.shelf_at.clone(),
                    Button::new("skills-shelf", self.now.title(), pal)
                        .icon(assets::CHEVRON_DOWN)
                        .keyboard()
                        .on_click(self.does(SkillEvent::ShelfMenu)),
                )),
            )
        });
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .children(shelf)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(body)
                    .child(Scrollbar::vertical(&self.list)),
            )
            .into_any_element()
    }

    /// A line of what's said about it: what it is, then the thing itself.
    fn fact(&self, label: &'static str, value: impl IntoElement) -> Div {
        div()
            .w_full()
            .min_h(theme::r(FACT_PX))
            .py(theme::r(3.0))
            .flex()
            .items_center()
            .child(
                div()
                    .w(theme::r(LABEL_PX))
                    .flex_shrink_0()
                    .text_token(theme::SMALL)
                    .text_color(self.palette.muted)
                    .child(label),
            )
            .child(div().flex_1().min_w_0().child(value))
    }

    fn opened(&self, o: &OpenSkill, alone: bool, window: &mut Window, cx: &mut App) -> AnyElement {
        let pal = self.palette;
        let s = &o.skill;
        let words = |t: String| {
            div()
                .w_full()
                .text_token(theme::BODY)
                .text_color(pal.text)
                .child(SharedString::from(t))
        };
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
        let sheet = div()
            .id("skill-open")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&o.scroll)
            .px(theme::s20())
            .pt(theme::r(18.0))
            .pb(theme::s24())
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
            .child(
                div()
                    .pt(theme::s8())
                    .pb(theme::s16())
                    .child(words(says).text_color(pal.ink)),
            )
            .child(self.fact("Linked to", links))
            .child(self.fact("Read by", words(read_by)))
            .child(
                self.fact(
                    "Group",
                    div().flex().child(anchored(
                        o.group_at.clone(),
                        Button::new("skill-group", s.group.clone(), pal)
                            .icon(assets::CHEVRON_DOWN)
                            .keyboard()
                            .on_click(self.does(SkillEvent::GroupMenu)),
                    )),
                ),
            )
            .child(self.fact("Use it for", note))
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
        div()
            .relative()
            .size_full()
            .pb(theme::s24())
            .child(
                div()
                    .relative()
                    .size_full()
                    .overflow_hidden()
                    .rounded(theme::r_card())
                    .bg(pal.surface)
                    .border(theme::hairline(window))
                    .border_color(pal.line)
                    .child(sheet)
                    .child(Scrollbar::vertical(&o.scroll)),
            )
            .into_any_element()
    }
}

fn skill_row(
    s: &SkillRow,
    pal: Palette,
    on: &SkillHandler,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = ElementId::Name(format!("skill-{}", s.name).into());
    let (h, on_hover) = motion::hover(id.clone(), window, cx);
    let (on, open) = (on.clone(), SkillEvent::Open(s.name.clone()));
    let row = keyboard_target(div().id(id), pal, window)
        .relative()
        .size_full()
        .px(theme::s16())
        .rounded(theme::r_row())
        .flex()
        .flex_col()
        .justify_center()
        .gap(theme::r(1.0))
        .cursor_pointer()
        .on_hover(on_hover)
        .on_click(move |_, w, cx| on(&open, w, cx));
    let row = match s.open {
        true => raised(row, pal, window),
        false => row.bg(theme::mix(pal.surface.opacity(0.0), pal.surface, h)),
    };
    // The bar at the right has room of its own.
    div()
        .w_full()
        .h(theme::r(ROW_PX))
        .pr(theme::s12())
        .pb(theme::r(2.0))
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
                            .child(SharedString::from(s.name.clone())),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_token(theme::SMALL)
                            .text_color(pal.ink)
                            .child(SharedString::from(s.linked.clone())),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(SharedString::from(s.says.clone())),
            ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_page_shows_fewer_parts() {
        let r = |w| (room_for(w).groups, room_for(w).beside);
        assert_eq!(r(1044.0), (true, true));
        assert_eq!(r(800.0), (true, false));
        assert_eq!(r(500.0), (false, false));
    }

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
