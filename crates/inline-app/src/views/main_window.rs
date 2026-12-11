//! Main window view (Stage 2A, read-only).
//!
//! Composes only `crate::components` and `crate::theme`.

use std::time::Duration;

use gpui::{
    ClipboardItem, Context, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, ScrollHandle, Styled, Window, div, prelude::FluentBuilder,
};
use inline_core::Vault;

use crate::components::{
    AgentView, ItemRow, NoticeLine, OpenedItem, PageFrame, SectionBlock, SwitcherMenu, TopBar,
    page, sync_component_theme,
};
use crate::model::{PageModel, RowData};
use crate::theme::{self, ThemeMode};

const SCALE_STEPS: [f32; 3] = [1.0, 1.25, 1.5];

#[derive(Debug, Clone)]
pub struct LaunchOptions {
    pub profile: String,
    pub theme_mode: ThemeMode,
    pub ui_scale: f32,
    pub open_index: Option<usize>,
    pub start_menu_open: bool,
    pub start_agent_view: bool,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            profile: "main".to_string(),
            theme_mode: ThemeMode::Day,
            ui_scale: 1.0,
            open_index: None,
            start_menu_open: false,
            start_agent_view: false,
        }
    }
}

pub struct MainWindow {
    vault: Vault,
    page: PageModel,
    history: Vec<String>,
    open_item_id: Option<String>,
    review_mode: bool,
    menu_open: bool,
    agent_view: bool,
    theme_mode: ThemeMode,
    ui_scale: f32,
    focused_row: Option<usize>,
    menu_focused: usize,
    keyboard_focus: bool,
    copied: bool,
    scroll_handle: ScrollHandle,
    focus_handle: FocusHandle,
}

impl MainWindow {
    pub fn new(
        vault: Vault,
        opts: LaunchOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        theme::apply_ui_scale(window, opts.ui_scale);
        sync_component_theme(opts.theme_mode.palette(), opts.ui_scale, cx);

        let page = PageModel::load(&vault, &opts.profile);
        let open_item_id = opts.open_index.and_then(|idx| {
            page.flat_rows()
                .get(idx)
                .filter(|r| r.link_target.is_none())
                .map(|r| r.id.clone())
        });
        let menu_focused = page.switcher.iter().position(|e| e.is_current).unwrap_or(0);

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window);

        Self {
            vault,
            page,
            history: Vec::new(),
            open_item_id,
            review_mode: false,
            menu_open: opts.start_menu_open,
            agent_view: opts.start_agent_view,
            theme_mode: opts.theme_mode,
            ui_scale: opts.ui_scale,
            focused_row: None,
            menu_focused,
            keyboard_focus: false,
            copied: false,
            scroll_handle: ScrollHandle::new(),
            focus_handle,
        }
    }

    fn navigate_to(&mut self, profile_name: &str, push_history: bool, cx: &mut Context<Self>) {
        if profile_name == self.page.profile_name {
            self.menu_open = false;
            self.agent_view = false;
            cx.notify();
            return;
        }
        if push_history {
            self.history.push(self.page.profile_name.clone());
        }
        self.page = PageModel::load(&self.vault, profile_name);
        self.open_item_id = None;
        self.review_mode = false;
        self.menu_open = false;
        self.agent_view = false;
        self.focused_row = None;
        self.copied = false;
        self.menu_focused = self
            .page
            .switcher
            .iter()
            .position(|e| e.is_current)
            .unwrap_or(0);
        self.scroll_handle.set_offset(gpui::Point::default());
        cx.notify();
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some(prev) = self.history.pop() {
            self.navigate_to(&prev, false, cx);
        }
    }

    fn toggle_item(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.open_item_id.as_deref() == Some(id) {
            self.open_item_id = None;
        } else {
            self.open_item_id = Some(id.to_string());
        }
        cx.notify();
    }

    fn toggle_menu(&mut self, cx: &mut Context<Self>) {
        self.menu_open = !self.menu_open;
        if self.menu_open {
            self.menu_focused = self
                .page
                .switcher
                .iter()
                .position(|e| e.is_current)
                .unwrap_or(0);
        }
        cx.notify();
    }

    fn toggle_agent_view(&mut self, cx: &mut Context<Self>) {
        self.agent_view = !self.agent_view;
        self.menu_open = false;
        self.copied = false;
        cx.notify();
    }

    fn toggle_review(&mut self, cx: &mut Context<Self>) {
        self.review_mode = !self.review_mode;
        self.open_item_id = None;
        cx.notify();
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.theme_mode = self.theme_mode.toggle();
        sync_component_theme(self.theme_mode.palette(), self.ui_scale, cx);
        cx.notify();
    }

    fn set_scale(&mut self, scale: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.ui_scale = scale;
        theme::apply_ui_scale(window, self.ui_scale);
        sync_component_theme(self.theme_mode.palette(), self.ui_scale, cx);
        cx.notify();
    }

    fn step_scale(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let cur_idx = SCALE_STEPS
            .iter()
            .position(|&s| (s - self.ui_scale).abs() < 0.05)
            .unwrap_or(0) as isize;
        let next = (cur_idx + delta).clamp(0, (SCALE_STEPS.len() - 1) as isize) as usize;
        self.set_scale(SCALE_STEPS[next], window, cx);
    }

    fn copy_agent_text(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.page.rendered_text.clone()));
        self.copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |view, cx| {
                view.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;

        // Temporary Stage 2A switches: Day/Night (Ctrl+Shift+D) and UI scale (Ctrl+=/Ctrl+-/Ctrl+0).
        if mods.control && mods.shift && key.eq_ignore_ascii_case("d") {
            self.toggle_theme(cx);
            return;
        }
        if mods.control && !mods.alt && !mods.shift {
            match key {
                "b" | "B" => {
                    self.keyboard_focus = true;
                    self.toggle_agent_view(cx);
                    return;
                }
                "p" | "P" => {
                    self.keyboard_focus = true;
                    self.toggle_menu(cx);
                    return;
                }
                "=" | "+" => {
                    self.step_scale(1, window, cx);
                    return;
                }
                "-" => {
                    self.step_scale(-1, window, cx);
                    return;
                }
                "0" => {
                    self.set_scale(1.0, window, cx);
                    return;
                }
                _ => {}
            }
        }

        if mods.alt && !mods.control && key == "left" {
            self.keyboard_focus = true;
            self.go_back(cx);
            return;
        }

        match key {
            "escape" => {
                self.keyboard_focus = true;
                if self.menu_open {
                    self.menu_open = false;
                    cx.notify();
                } else if self.agent_view {
                    self.agent_view = false;
                    cx.notify();
                } else if self.review_mode {
                    self.review_mode = false;
                    cx.notify();
                } else if self.open_item_id.is_some() {
                    self.open_item_id = None;
                    cx.notify();
                } else {
                    self.go_back(cx);
                }
            }
            "down" => {
                self.keyboard_focus = true;
                if self.menu_open {
                    let count = self.page.switcher.len();
                    if count > 0 {
                        self.menu_focused = (self.menu_focused + 1) % count;
                        cx.notify();
                    }
                } else if !self.agent_view {
                    let count = self.page.flat_rows().len();
                    if count > 0 {
                        self.focused_row = Some(match self.focused_row {
                            None => 0,
                            Some(i) => (i + 1).min(count - 1),
                        });
                        cx.notify();
                    }
                }
            }
            "up" => {
                self.keyboard_focus = true;
                if self.menu_open {
                    let count = self.page.switcher.len();
                    if count > 0 {
                        self.menu_focused = (self.menu_focused + count - 1) % count;
                        cx.notify();
                    }
                } else if !self.agent_view {
                    let count = self.page.flat_rows().len();
                    if count > 0 {
                        self.focused_row = Some(match self.focused_row {
                            None => 0,
                            Some(i) => i.saturating_sub(1),
                        });
                        cx.notify();
                    }
                }
            }
            "enter" => {
                self.keyboard_focus = true;
                if self.menu_open {
                    if let Some(entry) = self.page.switcher.get(self.menu_focused).cloned() {
                        self.navigate_to(&entry.name, true, cx);
                    }
                } else if self.agent_view {
                    self.copy_agent_text(cx);
                } else if let Some(idx) = self.focused_row
                    && let Some(row) = self.page.flat_rows().get(idx).copied()
                {
                    if let Some(target) = row.link_target.clone() {
                        self.navigate_to(&target, true, cx);
                    } else {
                        let id = row.id.clone();
                        self.toggle_item(&id, cx);
                    }
                }
            }
            _ => {}
        }
    }

    fn render_row(
        &self,
        row: &RowData,
        flat_index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let pal = self.theme_mode.palette();
        let is_open = self.open_item_id.as_deref() == Some(row.id.as_str())
            || (self.review_mode && row.needs_review());
        let is_focused =
            self.keyboard_focus && !self.menu_open && self.focused_row == Some(flat_index);

        let opened = if is_open && row.link_target.is_none() {
            Some(
                OpenedItem::new(row.id.clone(), pal, row.details_line.clone())
                    .exact_time(row.exact_time.clone())
                    .user_said(row.user_said.clone())
                    .why(row.why.clone())
                    .screenshot(row.screenshot.clone())
                    .actions(row.review_actions(self.review_mode))
                    .into_any_element(),
            )
        } else {
            None
        };

        let link_target = row.link_target.clone();
        let row_id = row.id.clone();

        ItemRow::new(
            ("item-row", flat_index),
            pal,
            row.lead.clone(),
            row.text.clone(),
        )
        .thumbnail(row.thumbnail.clone())
        .show_dot(row.needs_review())
        .focused(is_focused)
        .opened_body(opened)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.keyboard_focus = false;
            this.focused_row = Some(flat_index);
            if let Some(target) = &link_target {
                this.navigate_to(target, true, cx);
            } else {
                this.toggle_item(&row_id, cx);
            }
        }))
        .into_any_element()
    }
}

impl Focusable for MainWindow {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for MainWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = self.theme_mode.palette();

        let top_bar = TopBar::new(
            pal,
            self.page.crumb_parents.clone(),
            self.page.crumb_current.clone(),
            self.agent_view,
        )
        .on_toggle_menu(cx.listener(|this, _, _, cx| {
            this.keyboard_focus = false;
            this.toggle_menu(cx);
        }))
        .on_toggle_agent(cx.listener(|this, _, _, cx| {
            this.keyboard_focus = false;
            this.toggle_agent_view(cx);
        }));

        let content = if self.agent_view {
            PageFrame::new(self.scroll_handle.clone()).child(
                AgentView::new(
                    pal,
                    self.page.profile_name.clone(),
                    self.page.rendered_text.clone(),
                    self.page.tokens,
                    self.page.budget,
                    self.copied,
                )
                .copy_focused(self.keyboard_focus && !self.menu_open)
                .on_copy(cx.listener(|this, _, _, cx| {
                    this.keyboard_focus = false;
                    this.copy_agent_text(cx);
                })),
            )
        } else {
            let mut frame = PageFrame::new(self.scroll_handle.clone()).child(page::page_header(
                self.page.title.clone(),
                Some(self.page.when.clone().into()),
                pal,
            ));

            if let Some(err) = &self.page.load_error {
                frame = frame.child(page::empty_state(err.clone(), pal));
            } else {
                if let Some(notice) = &self.page.notice {
                    let label = if self.review_mode { "Done" } else { "Review" };
                    frame = frame.child(
                        NoticeLine::new(pal, notice.sentence.clone(), label).on_action(
                            cx.listener(|this, _, _, cx| {
                                this.keyboard_focus = false;
                                this.toggle_review(cx);
                            }),
                        ),
                    );
                }

                if self.page.sections.is_empty() {
                    frame = frame.child(page::empty_state(
                        format!(
                            "Nothing in {} yet. Tell an agent \"add this as a rule\", or press Ctrl+Alt+Space.",
                            self.page.title
                        ),
                        pal,
                    ));
                } else {
                    let mut flat_idx = 0usize;
                    let mut section_els = Vec::with_capacity(self.page.sections.len());
                    for sec in &self.page.sections {
                        let mut rows = Vec::with_capacity(sec.rows.len());
                        for row in &sec.rows {
                            rows.push(self.render_row(row, flat_idx, cx));
                            flat_idx += 1;
                        }
                        section_els.push(
                            SectionBlock::new(sec.label.clone(), pal, rows).into_any_element(),
                        );
                    }
                    frame = frame.children(section_els);
                }
            }
            frame
        };

        let menu_focused = self.keyboard_focus.then_some(self.menu_focused);

        div()
            .relative()
            .size_full()
            .bg(pal.bg)
            .text_color(pal.text)
            .flex()
            .flex_col()
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .child(top_bar)
            .child(content)
            .when(self.menu_open, |el| {
                el.child(
                    SwitcherMenu::new(pal, self.page.switcher.clone())
                        .focused_index(menu_focused)
                        .on_select(cx.listener(|this, name, _, cx| {
                            this.keyboard_focus = false;
                            this.navigate_to(name, true, cx);
                        }))
                        .on_dismiss(cx.listener(|this, _, _, cx| {
                            this.menu_open = false;
                            cx.notify();
                        })),
                )
            })
    }
}
