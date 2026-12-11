//! Settings page rendered in the same reading column.
//!
//! Sections: General (hotkey, start at login), Appearance (Day / Night / Follow Windows;
//! UI scale 90–150%), Vault (folder), AI tools (Claude Code with inline diff preview before
//! writing, plus MCP snippet and AGENTS.md block).

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::components::{ActionTone, ClickHandler, SectionBlock, secondary_button, text_action};
use crate::settings::{Appearance, HOTKEY_PRESETS};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone)]
pub struct SettingsViewData {
    pub hotkey: String,
    pub hotkey_error: Option<String>,
    pub start_at_login: bool,
    pub appearance: Appearance,
    pub ui_scale: f32,
    pub vault_path: String,
    pub claude_connected: bool,
    pub claude_preview: Option<String>,
    pub claude_error: Option<String>,
}

type StrHandler = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;
type AppearanceHandler = Rc<dyn Fn(&Appearance, &mut Window, &mut App) + 'static>;
type ScaleHandler = Rc<dyn Fn(&f32, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct SettingsPage {
    palette: Palette,
    data: SettingsViewData,
    on_hotkey: Option<StrHandler>,
    on_toggle_login: Option<ClickHandler>,
    on_appearance: Option<AppearanceHandler>,
    on_scale: Option<ScaleHandler>,
    on_open_vault: Option<ClickHandler>,
    on_claude_preview: Option<ClickHandler>,
    on_claude_apply: Option<ClickHandler>,
    on_claude_cancel: Option<ClickHandler>,
    on_copy_mcp: Option<ClickHandler>,
    on_copy_agents: Option<ClickHandler>,
}

impl SettingsPage {
    pub fn new(palette: Palette, data: SettingsViewData) -> Self {
        Self {
            palette,
            data,
            on_hotkey: None,
            on_toggle_login: None,
            on_appearance: None,
            on_scale: None,
            on_open_vault: None,
            on_claude_preview: None,
            on_claude_apply: None,
            on_claude_cancel: None,
            on_copy_mcp: None,
            on_copy_agents: None,
        }
    }

    pub fn on_hotkey(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_hotkey = Some(Rc::new(f));
        self
    }

    pub fn on_toggle_login(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle_login = Some(Box::new(f));
        self
    }

    pub fn on_appearance(
        mut self,
        f: impl Fn(&Appearance, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_appearance = Some(Rc::new(f));
        self
    }

    pub fn on_scale(mut self, f: impl Fn(&f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_scale = Some(Rc::new(f));
        self
    }

    pub fn on_open_vault(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_vault = Some(Box::new(f));
        self
    }

    pub fn on_claude_preview(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_claude_preview = Some(Box::new(f));
        self
    }

    pub fn on_claude_apply(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_claude_apply = Some(Box::new(f));
        self
    }

    pub fn on_claude_cancel(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_claude_cancel = Some(Box::new(f));
        self
    }

    pub fn on_copy_mcp(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_copy_mcp = Some(Box::new(f));
        self
    }

    pub fn on_copy_agents(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_copy_agents = Some(Box::new(f));
        self
    }
}

impl RenderOnce for SettingsPage {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);

        // --- General ---
        let mut hk_controls = div().flex().items_center().flex_wrap().gap(theme::s1());
        for (i, preset) in HOTKEY_PRESETS.iter().enumerate() {
            let active = self.data.hotkey.eq_ignore_ascii_case(preset);
            let on_hk = self.on_hotkey.clone();
            let preset_str = *preset;
            hk_controls = hk_controls.child(small_choice_btn(
                ("set-hk", i),
                preset_str,
                active,
                pal,
                window,
                on_hk.map(|cb| {
                    Box::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                        cb(preset_str, w, cx);
                    }) as ClickHandler
                }),
            ));
        }
        let hk_desc = self
            .data
            .hotkey_error
            .clone()
            .unwrap_or_else(|| "Shows or hides Inline from any app.".to_string());
        let hk_desc_danger = self.data.hotkey_error.is_some();

        let login_btn = small_choice_btn(
            "set-login",
            if self.data.start_at_login {
                "On"
            } else {
                "Off"
            },
            self.data.start_at_login,
            pal,
            window,
            self.on_toggle_login,
        );

        let general = SectionBlock::new(
            "General",
            pal,
            vec![
                settings_row(
                    "Hotkey",
                    &hk_desc,
                    hk_desc_danger,
                    hk_controls.into_any_element(),
                    pal,
                ),
                settings_row(
                    "Start at login",
                    "Keep Inline in the tray when Windows starts.",
                    false,
                    login_btn,
                    pal,
                ),
            ],
        );

        // --- Appearance ---
        let modes = [
            Appearance::Day,
            Appearance::Night,
            Appearance::FollowWindows,
        ];
        let mut theme_controls = div().flex().items_center().gap(theme::s1());
        for (i, mode) in modes.iter().enumerate() {
            let active = self.data.appearance == *mode;
            let on_app = self.on_appearance.clone();
            let m = *mode;
            theme_controls = theme_controls.child(small_choice_btn(
                ("set-theme", i),
                m.label(),
                active,
                pal,
                window,
                on_app.map(|cb| {
                    Box::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| cb(&m, w, cx))
                        as ClickHandler
                }),
            ));
        }

        let scales: [(&str, f32); 4] = [
            ("90%", 0.90),
            ("100%", 1.00),
            ("125%", 1.25),
            ("150%", 1.50),
        ];
        let mut scale_controls = div().flex().items_center().gap(theme::s1());
        for (i, (label, val)) in scales.iter().enumerate() {
            let active = (self.data.ui_scale - *val).abs() < 0.03;
            let on_sc = self.on_scale.clone();
            let v = *val;
            scale_controls = scale_controls.child(small_choice_btn(
                ("set-scale", i),
                label,
                active,
                pal,
                window,
                on_sc.map(|cb| {
                    Box::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| cb(&v, w, cx))
                        as ClickHandler
                }),
            ));
        }

        let appearance = SectionBlock::new(
            "Appearance",
            pal,
            vec![
                settings_row(
                    "Theme",
                    "Day, Night, or follow Windows.",
                    false,
                    theme_controls.into_any_element(),
                    pal,
                ),
                settings_row(
                    "UI scale",
                    "Scales text, spacing and controls proportionally.",
                    false,
                    scale_controls.into_any_element(),
                    pal,
                ),
            ],
        );

        // --- Vault ---
        let vault_open_btn = small_choice_btn(
            "set-open-vault",
            "Open folder",
            false,
            pal,
            window,
            self.on_open_vault,
        );
        let vault_sec = SectionBlock::new(
            "Vault",
            pal,
            vec![settings_row(
                "Vault folder",
                &self.data.vault_path,
                false,
                vault_open_btn,
                pal,
            )],
        );

        // --- AI tools ---
        let claude_right: AnyElement = if self.data.claude_connected {
            div()
                .text_token(theme::UI)
                .text_color(pal.text_muted)
                .child("Connected")
                .into_any_element()
        } else {
            secondary_button(
                "set-claude-connect",
                "Connect…",
                pal,
                window,
                false,
                self.on_claude_preview,
            )
        };

        let mut ai_rows = vec![settings_row(
            "Claude Code",
            "SessionStart hook and user-scope MCP server.",
            false,
            claude_right,
            pal,
        )];

        if let Some(preview) = self.data.claude_preview {
            ai_rows.push(
                div()
                    .mt(theme::s1())
                    .mb(theme::s3())
                    .p(theme::s3())
                    .bg(pal.raised)
                    .border(line)
                    .border_color(pal.border_strong)
                    .rounded(theme::r_ctl())
                    .flex()
                    .flex_col()
                    .gap(theme::s2())
                    .child(
                        div()
                            .text_token(theme::CODE)
                            .text_color(pal.text_muted)
                            .child(SharedString::from(preview)),
                    )
                    .when_some(self.data.claude_error, |el, err| {
                        el.child(
                            div()
                                .text_token(theme::UI)
                                .text_color(pal.danger)
                                .child(SharedString::from(err)),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s4())
                            .child(text_action(
                                "set-claude-apply",
                                "Apply with backups",
                                ActionTone::Accent,
                                pal,
                                false,
                                self.on_claude_apply,
                            ))
                            .child(text_action(
                                "set-claude-cancel",
                                "Cancel",
                                ActionTone::Muted,
                                pal,
                                false,
                                self.on_claude_cancel,
                            )),
                    )
                    .into_any_element(),
            );
        } else if let Some(err) = self.data.claude_error {
            ai_rows.push(
                div()
                    .pb(theme::s2())
                    .text_token(theme::UI)
                    .text_color(pal.danger)
                    .child(SharedString::from(err))
                    .into_any_element(),
            );
        }

        ai_rows.push(settings_row(
            "MCP clients",
            "Paste the inline server entry into any MCP-capable tool.",
            false,
            secondary_button(
                "set-copy-mcp",
                "Copy snippet",
                pal,
                window,
                false,
                self.on_copy_mcp,
            ),
            pal,
        ));
        ai_rows.push(settings_row(
            "AGENTS.md",
            "Instruction block for agents that run shell commands.",
            false,
            secondary_button(
                "set-copy-agents",
                "Copy block",
                pal,
                window,
                false,
                self.on_copy_agents,
            ),
            pal,
        ));

        let ai_tools = SectionBlock::new("AI tools", pal, ai_rows);

        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .text_token(theme::TITLE)
                    .text_color(pal.text)
                    .child("Settings"),
            )
            .child(
                div()
                    .mt(theme::s1())
                    .text_token(theme::READ)
                    .text_color(pal.text_muted)
                    .child("Saved to settings.toml."),
            )
            .child(general)
            .child(appearance)
            .child(vault_sec)
            .child(ai_tools)
    }
}

fn settings_row(
    label: &str,
    description: &str,
    description_danger: bool,
    control: AnyElement,
    pal: Palette,
) -> AnyElement {
    div()
        .py(theme::s2())
        .flex()
        .items_start()
        .justify_between()
        .gap(theme::s4())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_token(theme::READ)
                        .text_color(pal.text)
                        .child(SharedString::from(label.to_string())),
                )
                .child(
                    div()
                        .text_token(theme::UI)
                        .text_color(if description_danger {
                            pal.danger
                        } else {
                            pal.text_muted
                        })
                        .child(SharedString::from(description.to_string())),
                ),
        )
        .child(div().flex_shrink_0().pt(theme::s1()).child(control))
        .into_any_element()
}

fn small_choice_btn(
    id: impl Into<gpui::ElementId>,
    label: &str,
    active: bool,
    pal: Palette,
    window: &Window,
    on_click: Option<ClickHandler>,
) -> AnyElement {
    let spec = theme::CTL_SM;
    div()
        .id(id)
        .h(spec.height())
        .px(theme::s2())
        .rounded(spec.radius())
        .border(theme::hairline(window))
        .border_color(if active {
            pal.accent
        } else {
            pal.border_strong
        })
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .whitespace_nowrap()
        .text_token(if active { theme::UI_MEDIUM } else { spec.text })
        .text_color(if active { pal.accent } else { pal.text })
        .hover(move |s| s.bg(pal.hover))
        .when_some(on_click, |el, f| {
            el.on_click(move |ev, window, cx| f(ev, window, cx))
        })
        .child(SharedString::from(label.to_string()))
        .into_any_element()
}
