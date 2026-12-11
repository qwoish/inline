//! Home launcher page & Plugin preview page.
//!
//! Home is where you open things from (profiles, cross-vault review, search, quick capture,
//! and plugins like Knock per the plan), while profile pages remain calm reading pages.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, svg,
};

use crate::assets;
use crate::components::{
    ActionTone, ClickHandler, NoticeLine, SectionBlock, focus_ring_overlay, text_action,
    tooltip_view,
};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone)]
pub struct HomeProfileEntry {
    pub name: String,
    pub parent_label: Option<String>,
    pub title: String,
    pub when: String,
    pub is_main: bool,
    pub has_new: bool,
}

#[derive(Debug, Clone)]
pub struct HomeNoticeData {
    pub profile_name: String,
    pub sentence: String,
}

#[derive(Debug, Clone)]
pub struct PluginSummary {
    pub id: String,
    pub name: String,
    pub command: String,
    pub when: String,
    pub usage: Vec<String>,
    pub is_sample: bool,
}

type StrClickHandler = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct HomePage {
    palette: Palette,
    profiles: Vec<HomeProfileEntry>,
    plugins: Vec<PluginSummary>,
    notice: Option<HomeNoticeData>,
    claude_connected: bool,
    focused_index: Option<usize>,
    on_open_profile: Option<StrClickHandler>,
    on_open_plugin: Option<StrClickHandler>,
    on_review_notice: Option<StrClickHandler>,
    on_open_search: Option<ClickHandler>,
    on_open_capture: Option<ClickHandler>,
    on_open_settings: Option<ClickHandler>,
}

impl HomePage {
    pub fn new(
        palette: Palette,
        profiles: Vec<HomeProfileEntry>,
        plugins: Vec<PluginSummary>,
        notice: Option<HomeNoticeData>,
        claude_connected: bool,
    ) -> Self {
        Self {
            palette,
            profiles,
            plugins,
            notice,
            claude_connected,
            focused_index: None,
            on_open_profile: None,
            on_open_plugin: None,
            on_review_notice: None,
            on_open_search: None,
            on_open_capture: None,
            on_open_settings: None,
        }
    }

    pub fn focused_index(mut self, idx: Option<usize>) -> Self {
        self.focused_index = idx;
        self
    }

    pub fn on_open_profile(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_open_profile = Some(Rc::new(f));
        self
    }

    pub fn on_open_plugin(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_open_plugin = Some(Rc::new(f));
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

        // Masthead: geometric cobalt inline mark + Serif title + New rule trigger.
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
                            .items_center()
                            .gap(theme::s3())
                            .child(
                                div()
                                    .w(theme::home_brand_bar_width())
                                    .h(theme::home_brand_bar_height())
                                    .rounded(theme::r_thumb())
                                    .bg(pal.accent)
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .text_token(theme::TITLE)
                                    .text_color(pal.text)
                                    .child("Inline"),
                            ),
                    )
                    .child(new_rule_btn),
            )
            .child(
                div()
                    .mt(theme::s1())
                    .text_token(theme::READ)
                    .text_color(pal.text_muted)
                    .child("Shared guidance for every agent."),
            );

        // Command-style Search trigger bar (CTL_LG 36 px, raised surface).
        let search_bar = div()
            .id("home-search-bar")
            .mt(theme::s5())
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

        // Optional cross-vault notice line.
        let notice_el = self.notice.map(|n| {
            let target = n.profile_name;
            let on_review = self.on_review_notice.clone();
            let mut nl = NoticeLine::new(pal, n.sentence, "Review");
            if let Some(cb) = on_review {
                nl = nl.on_action(move |_, window, cx| cb(&target, window, cx));
            }
            nl
        });

        // Profiles ruled index surface.
        let profile_count = self.profiles.len();
        let mut profiles_surface = div()
            .mt(theme::s2())
            .w_full()
            .bg(pal.raised)
            .border(line)
            .border_color(pal.border)
            .rounded(theme::r_float())
            .flex()
            .flex_col();

        for (idx, prof) in self.profiles.into_iter().enumerate() {
            let is_first = idx == 0;
            let is_last = idx + 1 == profile_count;
            let is_focused = self.focused_index == Some(idx);
            let target = prof.name.clone();
            let on_open = self.on_open_profile.clone();

            let mut title_row = div().flex().items_baseline().gap(theme::s1());
            if let Some(parent) = prof.parent_label {
                title_row = title_row.child(
                    div()
                        .text_token(theme::UI)
                        .text_color(pal.text_faint)
                        .child(SharedString::from(parent)),
                );
            }
            title_row = title_row.child(
                div()
                    .text_token(theme::HEADING)
                    .text_color(pal.text)
                    .child(SharedString::from(prof.title)),
            );

            let mut left = div().flex_1().min_w_0().flex().flex_col().child(title_row);
            if !prof.when.is_empty() {
                left = left.child(
                    div()
                        .mt(theme::s1())
                        .overflow_hidden()
                        .line_clamp(1)
                        .text_ellipsis()
                        .text_token(theme::UI)
                        .text_color(pal.text_muted)
                        .child(SharedString::from(prof.when)),
                );
            }

            let mut right = div().flex_shrink_0().flex().items_center().gap(theme::s3());
            if prof.is_main {
                right = right.child(
                    div()
                        .text_token(theme::UI)
                        .text_color(pal.text_faint)
                        .child("Always loaded"),
                );
            }
            if prof.has_new {
                right = right.child(
                    div()
                        .w(theme::dot_size())
                        .h(theme::dot_size())
                        .rounded(theme::r_dot())
                        .bg(pal.accent)
                        .flex_shrink_0(),
                );
            }
            right = right.child(
                svg()
                    .path(assets::CHEVRON_RIGHT)
                    .size(ctl_md.icon())
                    .text_color(pal.text_faint)
                    .flex_shrink_0(),
            );

            let row = div()
                .id(("home-profile", idx))
                .relative()
                .w_full()
                .px(theme::home_row_pad_x())
                .py(theme::home_row_pad_y())
                .flex()
                .items_center()
                .gap(theme::s4())
                .cursor_pointer()
                .when(!is_first, |el| el.border_t(line).border_color(pal.border))
                .when(is_first, |el| el.rounded_t(theme::r_float()))
                .when(is_last, |el| el.rounded_b(theme::r_float()))
                .hover(move |s| s.bg(pal.hover))
                .when(is_focused, |el| el.child(focus_ring_overlay(pal)))
                .when_some(on_open, |el, cb| {
                    el.on_click(move |_, window, cx| cb(&target, window, cx))
                })
                .child(left)
                .child(right);

            profiles_surface = profiles_surface.child(row);
        }

        let profiles_section = div()
            .mt(theme::s6())
            .flex()
            .flex_col()
            .child(
                div()
                    .text_token(theme::UI_MEDIUM)
                    .text_color(pal.text_muted)
                    .child("Profiles"),
            )
            .child(profiles_surface);

        // Plugins ruled index surface (shown when plugins are present, e.g. Knock sample).
        let plugins_section = if self.plugins.is_empty() {
            None
        } else {
            let plugin_count = self.plugins.len();
            let mut plugins_surface = div()
                .mt(theme::s2())
                .w_full()
                .bg(pal.raised)
                .border(line)
                .border_color(pal.border)
                .rounded(theme::r_float())
                .flex()
                .flex_col();

            for (idx, plugin) in self.plugins.into_iter().enumerate() {
                let is_first = idx == 0;
                let is_last = idx + 1 == plugin_count;
                let is_focused = self.focused_index == Some(profile_count + idx);
                let target = plugin.id.clone();
                let on_open = self.on_open_plugin.clone();

                let left = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(theme::s2())
                            .child(
                                div()
                                    .text_token(theme::HEADING)
                                    .text_color(pal.text)
                                    .child(SharedString::from(plugin.name)),
                            )
                            .child(
                                div()
                                    .text_token(theme::CODE)
                                    .text_color(pal.text_faint)
                                    .child(SharedString::from(plugin.command)),
                            ),
                    )
                    .child(
                        div()
                            .mt(theme::s1())
                            .overflow_hidden()
                            .line_clamp(1)
                            .text_ellipsis()
                            .text_token(theme::UI)
                            .text_color(pal.text_muted)
                            .child(SharedString::from(plugin.when)),
                    );

                let mut right = div().flex_shrink_0().flex().items_center().gap(theme::s3());
                if plugin.is_sample {
                    right = right.child(
                        div()
                            .text_token(theme::UI)
                            .text_color(pal.text_faint)
                            .child("Sample"),
                    );
                }
                right = right.child(
                    svg()
                        .path(assets::CHEVRON_RIGHT)
                        .size(ctl_md.icon())
                        .text_color(pal.text_faint)
                        .flex_shrink_0(),
                );

                let row = div()
                    .id(("home-plugin", idx))
                    .relative()
                    .w_full()
                    .px(theme::home_row_pad_x())
                    .py(theme::home_row_pad_y())
                    .flex()
                    .items_center()
                    .gap(theme::s4())
                    .cursor_pointer()
                    .when(!is_first, |el| el.border_t(line).border_color(pal.border))
                    .when(is_first, |el| el.rounded_t(theme::r_float()))
                    .when(is_last, |el| el.rounded_b(theme::r_float()))
                    .hover(move |s| s.bg(pal.hover))
                    .when(is_focused, |el| el.child(focus_ring_overlay(pal)))
                    .when_some(on_open, |el, cb| {
                        el.on_click(move |_, window, cx| cb(&target, window, cx))
                    })
                    .child(left)
                    .child(right);

                plugins_surface = plugins_surface.child(row);
            }

            Some(
                div()
                    .mt(theme::s6())
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_token(theme::UI_MEDIUM)
                            .text_color(pal.text_muted)
                            .child("Plugins"),
                    )
                    .child(plugins_surface),
            )
        };

        // Quiet bottom line in the page flow (not a pinned status bar).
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
            .when_some(plugins_section, |el, p| el.child(p))
            .child(footer)
    }
}

/// Calm reading page for a plugin opened from Home.
#[derive(IntoElement)]
pub struct PluginPage {
    palette: Palette,
    plugin: PluginSummary,
}

impl PluginPage {
    pub fn new(palette: Palette, plugin: PluginSummary) -> Self {
        Self { palette, plugin }
    }
}

impl RenderOnce for PluginPage {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;

        let command_section = SectionBlock::new(
            "Command",
            pal,
            vec![
                div()
                    .py(theme::item_pad_y())
                    .text_token(theme::CODE)
                    .text_color(pal.text)
                    .child(SharedString::from(self.plugin.command))
                    .into_any_element(),
            ],
        );

        let usage_rows = self
            .plugin
            .usage
            .into_iter()
            .map(|line| {
                div()
                    .py(theme::item_pad_y())
                    .text_token(theme::READ)
                    .text_color(pal.text)
                    .child(SharedString::from(line))
                    .into_any_element()
            })
            .collect();
        let usage_section = SectionBlock::new("Usage", pal, usage_rows);

        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .text_token(theme::TITLE)
                    .text_color(pal.text)
                    .child(SharedString::from(self.plugin.name)),
            )
            .child(
                div()
                    .mt(theme::s1())
                    .text_token(theme::READ)
                    .text_color(pal.text_muted)
                    .child(SharedString::from(self.plugin.when)),
            )
            .child(command_section)
            .child(usage_section)
            .when(self.plugin.is_sample, |el| {
                el.child(
                    div()
                        .mt(theme::s6())
                        .text_token(theme::UI)
                        .text_color(pal.text_faint)
                        .child("Sample plugin preview."),
                )
            })
    }
}
