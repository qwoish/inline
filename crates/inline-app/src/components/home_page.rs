//! Home v2 launcher page & declarative Plugin tab page.
//!
//! Home puts Search at the top, Profiles in a horizontal strip of cards that widen on hover
//! or keyboard focus to reveal quick details while siblings tuck neatly aside, and renders
//! declarative plugin contributions (such as Knock behind `--sample-plugins`) with Inline's
//! own components.

use std::rc::Rc;

use gpui::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div, font,
    prelude::FluentBuilder, svg,
};

use crate::assets;
use crate::components::{
    ActionTone, ClickHandler, NoticeLine, focus_ring_overlay, secondary_button, text_action,
    tooltip_view,
};
use crate::plugin_ui::{PluginRowSpec, PluginSectionSpec, PluginSectionStyle, PluginUiSpec};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone)]
pub struct HomeProfileEntry {
    pub name: String,
    pub parent_label: Option<String>,
    pub title: String,
    pub when: String,
    pub is_main: bool,
    pub has_new: bool,
    pub links_label: String,
    pub links_line: Option<String>,
    pub sections_summary: String,
    pub token_line: String,
    pub over_budget: bool,
    pub notice_line: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HomeNoticeData {
    pub profile_name: String,
    pub sentence: String,
}

type StrClickHandler = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;
type HoverHandler = Rc<dyn Fn(&(usize, bool), &mut Window, &mut App) + 'static>;
type PluginActionHandler = Rc<dyn Fn(&(String, String), &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct HomePage {
    palette: Palette,
    profiles: Vec<HomeProfileEntry>,
    plugins: Vec<PluginUiSpec>,
    notice: Option<HomeNoticeData>,
    claude_connected: bool,
    expanded_profile: Option<usize>,
    focused_profile: Option<usize>,
    reduce_motion: bool,
    on_hover_profile: Option<HoverHandler>,
    on_open_profile: Option<StrClickHandler>,
    on_open_plugin_tab: Option<StrClickHandler>,
    on_plugin_action: Option<PluginActionHandler>,
    on_review_notice: Option<StrClickHandler>,
    on_open_search: Option<ClickHandler>,
    on_open_capture: Option<ClickHandler>,
    on_open_settings: Option<ClickHandler>,
}

impl HomePage {
    pub fn new(
        palette: Palette,
        profiles: Vec<HomeProfileEntry>,
        plugins: Vec<PluginUiSpec>,
        notice: Option<HomeNoticeData>,
        claude_connected: bool,
        reduce_motion: bool,
    ) -> Self {
        Self {
            palette,
            profiles,
            plugins,
            notice,
            claude_connected,
            expanded_profile: None,
            focused_profile: None,
            reduce_motion,
            on_hover_profile: None,
            on_open_profile: None,
            on_open_plugin_tab: None,
            on_plugin_action: None,
            on_review_notice: None,
            on_open_search: None,
            on_open_capture: None,
            on_open_settings: None,
        }
    }

    pub fn expanded_profile(mut self, idx: Option<usize>) -> Self {
        self.expanded_profile = idx;
        self
    }

    pub fn focused_profile(mut self, idx: Option<usize>) -> Self {
        self.focused_profile = idx;
        self
    }

    pub fn on_hover_profile(
        mut self,
        f: impl Fn(&(usize, bool), &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_hover_profile = Some(Rc::new(f));
        self
    }

    pub fn on_open_profile(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_open_profile = Some(Rc::new(f));
        self
    }

    pub fn on_open_plugin_tab(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_open_plugin_tab = Some(Rc::new(f));
        self
    }

    pub fn on_plugin_action(
        mut self,
        f: impl Fn(&(String, String), &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_plugin_action = Some(Rc::new(f));
        self
    }

    pub fn on_review_notice(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_review_notice = Some(Rc::new(f));
        self
    }

    pub fn on_open_search(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_search = Some(Box::new(f));
        self
    }

    pub fn on_open_capture(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_capture = Some(Box::new(f));
        self
    }

    pub fn on_open_settings(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_settings = Some(Box::new(f));
        self
    }
}

impl RenderOnce for HomePage {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let ctl_md = theme::CTL_MD;
        let ctl_lg = theme::CTL_LG;
        let dur = theme::motion_duration(theme::T_BASE_MS, self.reduce_motion);

        // Clean masthead: IBM Plex Sans title + New rule button (no subtitle, no decorative bar).
        let new_rule_btn = div()
            .id("home-new-rule")
            .h(ctl_md.height())
            .px(ctl_md.pad_x_bordered())
            .rounded(ctl_md.radius())
            .bg(pal.raised)
            .border(line)
            .border_color(pal.border_strong)
            .flex()
            .items_center()
            .gap(theme::s2())
            .cursor_pointer()
            .hover(move |s| s.bg(pal.hover))
            .tooltip(move |_window, cx| tooltip_view("Quick capture", Some("Ctrl+N"), pal, cx))
            .when_some(self.on_open_capture, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .child(
                div()
                    .text_token(theme::UI_MEDIUM)
                    .text_color(pal.text)
                    .child("New rule"),
            )
            .child(
                div()
                    .text_token(theme::UI)
                    .text_color(pal.text_faint)
                    .child("Ctrl N"),
            );

        let masthead = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(theme::s4())
            .child(
                div()
                    .text_token(theme::TITLE)
                    .text_color(pal.text)
                    .child("Inline"),
            )
            .child(new_rule_btn);

        // Full-width Search launch bar on top.
        let search_bar = div()
            .id("home-search-bar")
            .mt(theme::s4())
            .w_full()
            .h(ctl_lg.height())
            .px(theme::s3())
            .bg(pal.raised)
            .border(line)
            .border_color(pal.border_strong)
            .rounded(ctl_lg.radius())
            .flex()
            .items_center()
            .gap(theme::s2())
            .cursor_pointer()
            .hover(move |s| s.bg(pal.hover))
            .when_some(self.on_open_search, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .child(
                svg()
                    .path(assets::SEARCH)
                    .size(ctl_lg.icon())
                    .text_color(pal.text_faint)
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_token(ctl_lg.text)
                    .text_color(pal.text_faint)
                    .child("Search profiles, rules and references…"),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_token(theme::UI)
                    .text_color(pal.text_faint)
                    .child("Ctrl K"),
            );

        // Optional cross-vault review notice.
        let notice_el = self.notice.map(|n| {
            let target = n.profile_name;
            let on_review = self.on_review_notice.clone();
            let mut nl = NoticeLine::new(pal, n.sentence, "Review");
            if let Some(cb) = on_review {
                nl = nl.on_action(move |_, window, cx| cb(&target, window, cx));
            }
            nl
        });

        // Horizontal expanding profile cards (rows of up to 4 cards).
        let mut card_rows = div().mt(theme::s2()).flex().flex_col().gap(theme::s3());
        for (row_idx, chunk) in self.profiles.chunks(4).enumerate() {
            let base = row_idx * 4;
            let row_len = chunk.len();
            let expanded_in_row = self
                .expanded_profile
                .filter(|&i| i >= base && i < base + row_len);

            let mut strip = div()
                .w_full()
                .h(theme::home_card_height())
                .flex()
                .gap(theme::s3());

            for (offset, prof) in chunk.iter().enumerate() {
                let global_idx = base + offset;
                let is_expanded = expanded_in_row == Some(global_idx);
                let is_tucked = expanded_in_row.is_some() && !is_expanded;
                let is_focused = self.focused_profile == Some(global_idx);

                let card = render_profile_card(
                    prof,
                    global_idx,
                    row_len,
                    is_expanded,
                    is_tucked,
                    is_focused,
                    pal,
                    line,
                    dur,
                    self.on_hover_profile.clone(),
                    self.on_open_profile.clone(),
                );
                strip = strip.child(card);
            }

            card_rows = card_rows.child(strip);
        }

        let profiles_section = div()
            .mt(theme::s5())
            .flex()
            .flex_col()
            .child(
                div()
                    .text_token(theme::UI_MEDIUM)
                    .text_color(pal.text_muted)
                    .child("Profiles"),
            )
            .child(card_rows);

        // Declarative plugin contributions on Home (e.g. Knock queue preview).
        let mut plugin_home_blocks: Vec<AnyElement> = Vec::new();
        for plugin in &self.plugins {
            if let Some(ref sec) = plugin.home_section {
                let tab_id = plugin.id.clone();
                let tab_label = plugin
                    .tab
                    .as_ref()
                    .map(|t| format!("Open {}", t.label))
                    .unwrap_or_else(|| format!("Open {}", plugin.name));
                let on_tab = self.on_open_plugin_tab.clone();

                let header = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(theme::s2())
                            .child(
                                div()
                                    .text_token(theme::UI_MEDIUM)
                                    .text_color(pal.text_muted)
                                    .child(SharedString::from(sec.heading.clone())),
                            )
                            .when(plugin.is_sample, |el| {
                                el.child(
                                    div()
                                        .text_token(theme::META)
                                        .text_color(pal.text_faint)
                                        .child("Sample plugin"),
                                )
                            }),
                    )
                    .when(plugin.tab.is_some(), |el| {
                        el.child(text_action(
                            SharedString::from(format!("home-open-plugin-{}", plugin.id)),
                            tab_label,
                            ActionTone::Muted,
                            pal,
                            false,
                            on_tab.map(|cb| {
                                Box::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                                    cb(&tab_id, w, cx);
                                }) as ClickHandler
                            }),
                        ))
                    });

                plugin_home_blocks.push(
                    div()
                        .mt(theme::s6())
                        .flex()
                        .flex_col()
                        .child(header)
                        .child(render_plugin_section_body(
                            sec,
                            pal,
                            line,
                            self.on_plugin_action.clone(),
                        ))
                        .into_any_element(),
                );
            }
        }

        // Quiet bottom utility line in page flow.
        let footer = div()
            .mt(theme::s6())
            .flex()
            .items_center()
            .gap(theme::s3())
            .child(text_action(
                "home-settings",
                "Settings",
                ActionTone::Muted,
                pal,
                false,
                self.on_open_settings,
            ))
            .child(
                div()
                    .text_token(theme::UI)
                    .text_color(pal.text_faint)
                    .child("·"),
            )
            .child(
                div()
                    .text_token(theme::UI)
                    .text_color(pal.text_faint)
                    .child(if self.claude_connected {
                        "Claude Code connected"
                    } else {
                        "No AI tool connected"
                    }),
            );

        div()
            .flex()
            .flex_col()
            .child(masthead)
            .child(search_bar)
            .when_some(notice_el, |el, n| el.child(n))
            .child(profiles_section)
            .children(plugin_home_blocks)
            .child(footer)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_profile_card(
    prof: &HomeProfileEntry,
    global_idx: usize,
    row_len: usize,
    is_expanded: bool,
    is_tucked: bool,
    is_focused: bool,
    pal: Palette,
    line: gpui::Pixels,
    dur: std::time::Duration,
    on_hover: Option<HoverHandler>,
    on_open: Option<StrClickHandler>,
) -> AnyElement {
    let target = prof.name.clone();
    let ctl_md = theme::CTL_MD;

    let mut card = div()
        .id(("home-profile-card", global_idx))
        .relative()
        .h_full()
        .bg(pal.raised)
        .border(line)
        .border_color(if is_expanded {
            pal.border_strong
        } else {
            pal.border
        })
        .rounded(theme::r_float())
        .cursor_pointer()
        .when(is_focused, |el| el.child(focus_ring_overlay(pal)))
        .when_some(on_hover, |el, cb| {
            el.on_hover(move |hovered, window, cx| cb(&(global_idx, *hovered), window, cx))
        })
        .when_some(on_open, |el, cb| {
            el.on_click(move |_, window, cx| cb(&target, window, cx))
        });

    if is_tucked {
        // Tucked sibling card: compact folder spine peeking cleanly at the side.
        card = card
            .w(theme::home_card_tucked_width(row_len))
            .flex_shrink_0()
            .p(theme::s3())
            .flex()
            .flex_col()
            .justify_between()
            .opacity(0.82)
            .hover(move |s| s.opacity(1.0).border_color(pal.border_strong))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::s2())
                    .child(
                        div()
                            .overflow_hidden()
                            .line_clamp(1)
                            .text_ellipsis()
                            .text_token(theme::UI_MEDIUM)
                            .text_color(pal.text_muted)
                            .child(SharedString::from(prof.title.clone())),
                    )
                    .when(prof.has_new, |el| {
                        el.child(
                            div()
                                .w(theme::dot_size())
                                .h(theme::dot_size())
                                .rounded(theme::r_dot())
                                .bg(pal.accent),
                        )
                    }),
            )
            .child(
                div().flex().justify_end().child(
                    svg()
                        .path(assets::CHEVRON_RIGHT)
                        .size(ctl_md.icon())
                        .text_color(pal.text_faint),
                ),
            );
        return card.into_any_element();
    }

    if is_expanded {
        // Widened card: left zone stays anchored on Title + When, right zone reveals quick details.
        let mut title_row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(theme::s2());
        let mut title_left = div().flex().items_baseline().gap(theme::s1()).min_w_0();
        if let Some(ref parent) = prof.parent_label {
            title_left = title_left.child(
                div()
                    .text_token(theme::UI)
                    .text_color(pal.text_faint)
                    .child(SharedString::from(parent.clone())),
            );
        }
        title_left = title_left.child(
            div()
                .overflow_hidden()
                .line_clamp(1)
                .text_ellipsis()
                .text_token(theme::HEADING)
                .text_color(pal.text)
                .child(SharedString::from(prof.title.clone())),
        );
        title_row = title_row.child(title_left).when(prof.has_new, |el| {
            el.child(
                div()
                    .w(theme::dot_size())
                    .h(theme::dot_size())
                    .rounded(theme::r_dot())
                    .bg(pal.accent)
                    .flex_shrink_0(),
            )
        });

        let left_zone = div()
            .w(theme::home_card_expanded_left_width())
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(title_row)
                    .when(!prof.when.is_empty(), |el| {
                        el.child(
                            div()
                                .mt(theme::s1())
                                .overflow_hidden()
                                .line_clamp(3)
                                .text_ellipsis()
                                .text_token(theme::UI)
                                .text_color(pal.text_muted)
                                .child(SharedString::from(prof.when.clone())),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s1())
                    .child(
                        div()
                            .text_token(theme::UI_MEDIUM)
                            .text_color(pal.accent)
                            .child("Open"),
                    )
                    .child(
                        svg()
                            .path(assets::CHEVRON_RIGHT)
                            .size(ctl_md.icon())
                            .text_color(pal.accent),
                    ),
            );

        let mut token_font = font(theme::META.font);
        token_font.features = theme::tabular_nums();

        let links_val = prof
            .links_line
            .clone()
            .unwrap_or_else(|| "Standalone".to_string());
        let sections_val = if prof.sections_summary.is_empty() {
            "Empty profile".to_string()
        } else {
            prof.sections_summary.clone()
        };

        let details_top = div()
            .flex()
            .flex_col()
            .gap(theme::s2())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_token(theme::META)
                            .text_color(pal.text_faint)
                            .child(SharedString::from(prof.links_label.clone())),
                    )
                    .child(
                        div()
                            .overflow_hidden()
                            .line_clamp(1)
                            .text_ellipsis()
                            .text_token(theme::UI)
                            .text_color(pal.text)
                            .child(SharedString::from(links_val)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_token(theme::META)
                            .text_color(pal.text_faint)
                            .child("Includes"),
                    )
                    .child(
                        div()
                            .overflow_hidden()
                            .line_clamp(1)
                            .text_ellipsis()
                            .text_token(theme::UI)
                            .text_color(pal.text_muted)
                            .child(SharedString::from(sections_val)),
                    ),
            );

        let status_footer = if let Some(ref notice) = prof.notice_line {
            div()
                .flex()
                .items_center()
                .gap(theme::s2())
                .child(
                    div()
                        .w(theme::dot_size())
                        .h(theme::dot_size())
                        .rounded(theme::r_dot())
                        .bg(pal.accent)
                        .flex_shrink_0(),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .line_clamp(1)
                        .text_ellipsis()
                        .text_token(theme::META)
                        .text_color(pal.text)
                        .child(SharedString::from(notice.clone())),
                )
        } else {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s2())
                .child(
                    div()
                        .text_token(theme::META)
                        .font(token_font)
                        .text_color(if prof.over_budget {
                            pal.danger
                        } else {
                            pal.text_faint
                        })
                        .child(SharedString::from(prof.token_line.clone())),
                )
                .when(prof.is_main, |el| {
                    el.child(
                        div()
                            .text_token(theme::META)
                            .text_color(pal.text_faint)
                            .child("Always loaded"),
                    )
                })
        };

        let right_zone = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .justify_between()
            .child(details_top)
            .child(status_footer)
            .with_animation(
                ("card-details-fade", global_idx),
                Animation::new(dur).with_easing(theme::ease_standard),
                |el, delta| el.opacity(delta),
            );

        card = card
            .flex_1()
            .min_w_0()
            .p(theme::s4())
            .flex()
            .flex_row()
            .gap(theme::s4())
            .child(left_zone)
            .child(div().w(line).h_full().bg(pal.border).flex_shrink_0())
            .child(right_zone);
        return card.into_any_element();
    }

    // Resting state: equal-width calm cards across the strip.
    let mut header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme::s2());
    let mut title_part = div().flex().items_baseline().gap(theme::s1()).min_w_0();
    if let Some(ref parent) = prof.parent_label {
        title_part = title_part.child(
            div()
                .text_token(theme::UI)
                .text_color(pal.text_faint)
                .child(SharedString::from(parent.clone())),
        );
    }
    title_part = title_part.child(
        div()
            .overflow_hidden()
            .line_clamp(1)
            .text_ellipsis()
            .text_token(theme::HEADING)
            .text_color(pal.text)
            .child(SharedString::from(prof.title.clone())),
    );
    header = header.child(title_part).when(prof.has_new, |el| {
        el.child(
            div()
                .w(theme::dot_size())
                .h(theme::dot_size())
                .rounded(theme::r_dot())
                .bg(pal.accent)
                .flex_shrink_0(),
        )
    });

    let footer_hint = if prof.is_main {
        "Always loaded".to_string()
    } else if let Some(ref links) = prof.links_line {
        format!("{} {}", prof.links_label, links)
    } else {
        "Loaded on demand".to_string()
    };

    card = card
        .flex_1()
        .min_w_0()
        .p(theme::s4())
        .flex()
        .flex_col()
        .justify_between()
        .hover(move |s| s.border_color(pal.border_strong))
        .child(
            div()
                .flex()
                .flex_col()
                .child(header)
                .when(!prof.when.is_empty(), |el| {
                    el.child(
                        div()
                            .mt(theme::s1())
                            .overflow_hidden()
                            .line_clamp(3)
                            .text_ellipsis()
                            .text_token(theme::UI)
                            .text_color(pal.text_muted)
                            .child(SharedString::from(prof.when.clone())),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s2())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .line_clamp(1)
                        .text_ellipsis()
                        .text_token(theme::META)
                        .text_color(pal.text_faint)
                        .child(SharedString::from(footer_hint)),
                )
                .child(
                    svg()
                        .path(assets::CHEVRON_RIGHT)
                        .size(ctl_md.icon())
                        .text_color(pal.text_faint)
                        .flex_shrink_0(),
                ),
        );

    card.into_any_element()
}

/// Renders a declarative plugin tab page using only Inline's components.
#[derive(IntoElement)]
pub struct PluginTabPage {
    palette: Palette,
    plugin: PluginUiSpec,
    on_action: Option<PluginActionHandler>,
}

impl PluginTabPage {
    pub fn new(palette: Palette, plugin: PluginUiSpec) -> Self {
        Self {
            palette,
            plugin,
            on_action: None,
        }
    }

    pub fn on_action(
        mut self,
        f: impl Fn(&(String, String), &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_action = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for PluginTabPage {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let Some(tab) = self.plugin.tab else {
            return div();
        };

        let primary_btn = tab.primary_action.map(|act| {
            let on_act = self.on_action.clone();
            let payload = (act.id, act.command);
            secondary_button(
                SharedString::from(format!("plugin-primary-action-{}", self.plugin.id)),
                act.label,
                pal,
                window,
                false,
                on_act.map(|cb| {
                    Box::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                        cb(&payload, w, cx);
                    }) as ClickHandler
                }),
            )
        });

        let header = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s4())
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(theme::s2())
                            .child(
                                div()
                                    .text_token(theme::TITLE)
                                    .text_color(pal.text)
                                    .child(SharedString::from(self.plugin.name)),
                            )
                            .child(
                                div()
                                    .text_token(theme::CODE)
                                    .text_color(pal.text_faint)
                                    .child(SharedString::from(self.plugin.command)),
                            ),
                    )
                    .when_some(primary_btn, |el, btn| el.child(btn)),
            )
            .child(
                div()
                    .mt(theme::s1())
                    .text_token(theme::READ)
                    .text_color(pal.text_muted)
                    .child(SharedString::from(tab.subtitle)),
            );

        let notice = tab.notice_sentence.map(|sentence| {
            let (label, on_act) = match tab.notice_action {
                Some(act) => {
                    let cb = self.on_action.clone();
                    let payload = (act.id, act.command);
                    (
                        act.label,
                        cb.map(|f| {
                            Box::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                                f(&payload, w, cx);
                            }) as ClickHandler
                        }),
                    )
                }
                None => ("Open".to_string(), None),
            };
            let mut nl = NoticeLine::new(pal, sentence, label);
            if let Some(f) = on_act {
                nl = nl.on_action(move |ev, w, cx| f(ev, w, cx));
            }
            nl
        });

        let mut sections_col = div().flex().flex_col();
        for sec in &tab.sections {
            sections_col = sections_col.child(
                div()
                    .mt(theme::s6())
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_token(theme::UI_MEDIUM)
                            .text_color(pal.text_muted)
                            .child(SharedString::from(sec.heading.clone())),
                    )
                    .child(render_plugin_section_body(
                        sec,
                        pal,
                        line,
                        self.on_action.clone(),
                    )),
            );
        }

        div()
            .flex()
            .flex_col()
            .child(header)
            .when_some(notice, |el, n| el.child(n))
            .child(sections_col)
            .when(self.plugin.is_sample, |el| {
                el.child(
                    div()
                        .mt(theme::s6())
                        .text_token(theme::UI)
                        .text_color(pal.text_faint)
                        .child("Sample plugin UI drawn by Inline from Knock's declarative spec."),
                )
            })
    }
}

fn render_plugin_section_body(
    sec: &PluginSectionSpec,
    pal: Palette,
    line: gpui::Pixels,
    on_action: Option<PluginActionHandler>,
) -> AnyElement {
    match sec.style {
        PluginSectionStyle::RuledSurface => {
            let mut surface = div()
                .mt(theme::s2())
                .w_full()
                .bg(pal.raised)
                .border(line)
                .border_color(pal.border)
                .rounded(theme::r_float())
                .flex()
                .flex_col();

            for (idx, row) in sec.rows.iter().enumerate() {
                surface = surface.child(render_ruled_plugin_row(
                    row,
                    idx == 0,
                    pal,
                    line,
                    on_action.clone(),
                ));
            }
            surface.into_any_element()
        }
        PluginSectionStyle::PlainRows => {
            let mut list = div().mt(theme::s1()).flex().flex_col();
            for row in &sec.rows {
                list = list.child(render_plain_plugin_row(row, pal));
            }
            list.into_any_element()
        }
    }
}

fn render_ruled_plugin_row(
    row: &PluginRowSpec,
    is_first: bool,
    pal: Palette,
    line: gpui::Pixels,
    on_action: Option<PluginActionHandler>,
) -> AnyElement {
    let mut left = div().flex_1().min_w_0().flex().flex_col();
    let title_line = div()
        .flex()
        .items_center()
        .gap(theme::s2())
        .when(row.attention, |el| {
            el.child(
                div()
                    .w(theme::dot_size())
                    .h(theme::dot_size())
                    .rounded(theme::r_dot())
                    .bg(pal.accent)
                    .flex_shrink_0(),
            )
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .line_clamp(1)
                .text_ellipsis()
                .text_token(theme::READ)
                .text_color(pal.text)
                .child(SharedString::from(row.title.clone())),
        );
    left = left.child(title_line);

    if let Some(ref detail) = row.detail {
        left = left.child(
            div()
                .text_token(theme::META)
                .text_color(pal.text_faint)
                .child(SharedString::from(detail.clone())),
        );
    }

    let mut right = div().flex_shrink_0().flex().items_center().gap(theme::s3());
    if let Some(ref status) = row.status {
        right = right.child(
            div()
                .text_token(theme::UI)
                .text_color(pal.text_faint)
                .child(SharedString::from(status.clone())),
        );
    }
    for (i, act) in row.actions.iter().enumerate() {
        let on_act = on_action.clone();
        let payload = (act.id.clone(), act.command.clone());
        right = right.child(text_action(
            SharedString::from(format!("plugin-row-act-{}-{i}", row.id)),
            act.label.clone(),
            act.tone,
            pal,
            false,
            on_act.map(|cb| {
                Box::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                    cb(&payload, w, cx);
                }) as ClickHandler
            }),
        ));
    }

    div()
        .w_full()
        .px(theme::home_row_pad_x())
        .py(theme::home_row_pad_y())
        .flex()
        .items_center()
        .justify_between()
        .gap(theme::s4())
        .when(!is_first, |el| el.border_t(line).border_color(pal.border))
        .child(left)
        .child(right)
        .into_any_element()
}

fn render_plain_plugin_row(row: &PluginRowSpec, pal: Palette) -> AnyElement {
    div()
        .py(theme::item_pad_y())
        .flex()
        .items_baseline()
        .justify_between()
        .gap(theme::s4())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_baseline()
                .gap(theme::s2())
                .when_some(row.lead_code.clone(), |el, code| {
                    el.child(
                        div()
                            .flex_shrink_0()
                            .text_token(theme::CODE)
                            .text_color(pal.text)
                            .child(SharedString::from(code)),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_token(theme::READ)
                        .text_color(if row.lead_code.is_some() {
                            pal.text_muted
                        } else {
                            pal.text
                        })
                        .child(SharedString::from(row.title.clone())),
                ),
        )
        .when_some(row.detail.clone(), |el, detail| {
            el.child(
                div()
                    .flex_shrink_0()
                    .text_token(theme::META)
                    .text_color(pal.text_faint)
                    .child(SharedString::from(detail)),
            )
        })
        .into_any_element()
}
