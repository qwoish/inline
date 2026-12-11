//! Settings: a page like a profile. One sheet with side headings General,
//! Appearance, Vault and AI tools; each setting is its label, a sentence, and its control
//! directly under them, all from one left edge.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, prelude::FluentBuilder,
};

use crate::components::{
    Button, ButtonKind, ClickHandler, PageHeader, Segmented, Sheet, SheetGroup,
};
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
type BoolHandler = Rc<dyn Fn(&bool, &mut Window, &mut App) + 'static>;

const THEMES: [Appearance; 3] = [
    Appearance::FollowWindows,
    Appearance::Day,
    Appearance::Night,
];
const SCALES: [(&str, f32); 4] = [
    ("90%", 0.90),
    ("100%", 1.00),
    ("125%", 1.25),
    ("150%", 1.50),
];

#[derive(IntoElement)]
pub struct SettingsPage {
    palette: Palette,
    data: SettingsViewData,
    on_hotkey: Option<StrHandler>,
    on_login: Option<BoolHandler>,
    on_appearance: Option<AppearanceHandler>,
    on_scale: Option<ScaleHandler>,
    on_open_vault: Option<ClickHandler>,
    on_claude_preview: Option<ClickHandler>,
    on_claude_apply: Option<ClickHandler>,
    on_claude_cancel: Option<ClickHandler>,
    on_copy_mcp: Option<ClickHandler>,
    on_copy_agents: Option<ClickHandler>,
}

macro_rules! click_setter {
    ($name:ident) => {
        pub fn $name(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
            self.$name = Some(Box::new(f));
            self
        }
    };
}

impl SettingsPage {
    pub fn new(palette: Palette, data: SettingsViewData) -> Self {
        Self {
            palette,
            data,
            on_hotkey: None,
            on_login: None,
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

    pub fn on_login(mut self, f: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_login = Some(Rc::new(f));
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

    click_setter!(on_open_vault);
    click_setter!(on_claude_preview);
    click_setter!(on_claude_apply);
    click_setter!(on_claude_cancel);
    click_setter!(on_copy_mcp);
    click_setter!(on_copy_agents);
}

impl RenderOnce for SettingsPage {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let d = self.data;

        // General
        let hk_selected = HOTKEY_PRESETS
            .iter()
            .position(|p| d.hotkey.eq_ignore_ascii_case(p))
            .unwrap_or(usize::MAX);
        let on_hk = self.on_hotkey.clone();
        let hotkey = Segmented::new(
            "set-hotkey",
            HOTKEY_PRESETS
                .iter()
                .map(|p| SharedString::from(*p))
                .collect(),
            hk_selected,
            pal,
        )
        .on_select(move |i, w, cx| {
            if let (Some(cb), Some(p)) = (on_hk.as_ref(), HOTKEY_PRESETS.get(*i)) {
                cb(p, w, cx);
            }
        });
        let hk_sentence = d
            .hotkey_error
            .clone()
            .unwrap_or_else(|| "Shows or hides Inline from any app.".to_string());

        let on_login = self.on_login.clone();
        let login = Segmented::new(
            "set-login",
            vec!["Off".into(), "On".into()],
            usize::from(d.start_at_login),
            pal,
        )
        .on_select(move |i, w, cx| {
            if let Some(cb) = on_login.as_ref() {
                cb(&(*i == 1), w, cx);
            }
        });

        // Appearance
        let on_app = self.on_appearance.clone();
        let theme_ctl = Segmented::new(
            "set-theme",
            THEMES
                .iter()
                .map(|m| SharedString::from(m.label()))
                .collect(),
            THEMES.iter().position(|m| *m == d.appearance).unwrap_or(0),
            pal,
        )
        .on_select(move |i, w, cx| {
            if let (Some(cb), Some(m)) = (on_app.as_ref(), THEMES.get(*i)) {
                cb(m, w, cx);
            }
        });
        let on_sc = self.on_scale.clone();
        let scale_ctl = Segmented::new(
            "set-scale",
            SCALES.iter().map(|(l, _)| SharedString::from(*l)).collect(),
            SCALES
                .iter()
                .position(|(_, v)| (d.ui_scale - v).abs() < 0.03)
                .unwrap_or(usize::MAX),
            pal,
        )
        .on_select(move |i, w, cx| {
            if let (Some(cb), Some((_, v))) = (on_sc.as_ref(), SCALES.get(*i)) {
                cb(v, w, cx);
            }
        });

        // Vault
        let vault =
            Button::new("set-open-vault", "Open folder", pal).on_click_opt(self.on_open_vault);

        // AI tools
        let claude_control: AnyElement = if d.claude_connected {
            div()
                .text_token(theme::SMALL_MEDIUM)
                .text_color(pal.muted)
                .child("Connected")
                .into_any_element()
        } else if let Some(preview) = d.claude_preview.clone() {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(theme::s12())
                .child(
                    div()
                        .w_full()
                        .p(theme::s12())
                        .rounded(theme::r_ctl())
                        .bg(pal.shell)
                        .border(theme::hairline(window))
                        .border_color(pal.line)
                        .text_token(theme::CODE)
                        .text_color(pal.text)
                        .child(SharedString::from(preview)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s8())
                        .child(
                            Button::new("set-claude-apply", "Apply with backups", pal)
                                .kind(ButtonKind::Main)
                                .on_click_opt(self.on_claude_apply),
                        )
                        .child(
                            Button::new("set-claude-cancel", "Cancel", pal)
                                .kind(ButtonKind::Quiet)
                                .on_click_opt(self.on_claude_cancel),
                        ),
                )
                .into_any_element()
        } else {
            Button::new("set-claude-connect", "Connect…", pal)
                .on_click_opt(self.on_claude_preview)
                .into_any_element()
        };
        let claude_sentence = if d.claude_connected {
            "Inline loads at session start and Claude Code can call it."
        } else if d.claude_preview.is_some() {
            "This is the exact change. Nothing is written until you apply it, and the old files are kept."
        } else {
            "Adds a session-start hook and the inline server. You see the change first."
        };

        let general = SheetGroup::new(
            "General",
            vec![
                setting(
                    pal,
                    "Hotkey",
                    &hk_sentence,
                    d.hotkey_error.is_some(),
                    hotkey.into_any_element(),
                ),
                setting(
                    pal,
                    "Start at login",
                    "Keeps Inline in the tray when Windows starts.",
                    false,
                    login.into_any_element(),
                ),
            ],
        );
        let appearance = SheetGroup::new(
            "Appearance",
            vec![
                setting(
                    pal,
                    "Theme",
                    "Follows Windows unless you pick Day or Night.",
                    false,
                    theme_ctl.into_any_element(),
                ),
                setting(
                    pal,
                    "UI scale",
                    "Scales text, spacing and controls together. Ctrl+= and Ctrl+- work too.",
                    false,
                    scale_ctl.into_any_element(),
                ),
            ],
        );
        let vault_group = SheetGroup::new(
            "Vault",
            vec![setting(
                pal,
                "Vault folder",
                &d.vault_path,
                false,
                vault.into_any_element(),
            )],
        );
        let mut ai_rows = vec![setting(
            pal,
            "Claude Code",
            claude_sentence,
            false,
            claude_control,
        )];
        if let Some(err) = d.claude_error {
            ai_rows.push(
                div()
                    .pb(theme::s12())
                    .text_token(theme::SMALL)
                    .text_color(pal.danger)
                    .child(SharedString::from(err))
                    .into_any_element(),
            );
        }
        ai_rows.push(setting(
            pal,
            "MCP clients",
            "The inline server entry, for any tool that speaks MCP.",
            false,
            Button::new("set-copy-mcp", "Copy snippet", pal)
                .on_click_opt(self.on_copy_mcp)
                .into_any_element(),
        ));
        ai_rows.push(setting(
            pal,
            "AGENTS.md",
            "An instruction block for agents that run shell commands.",
            false,
            Button::new("set-copy-agents", "Copy block", pal)
                .on_click_opt(self.on_copy_agents)
                .into_any_element(),
        ));
        let ai = SheetGroup::new("AI tools", ai_rows);

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::block_gap())
            .child(PageHeader::new(pal, "Settings").when("Saved to settings.toml."))
            .child(Sheet::new(pal).groups([general, appearance, vault_group, ai]))
    }
}

/// Label (`body`), sentence (`small` `muted`), and the control under them.
fn setting(
    pal: Palette,
    label: &str,
    sentence: &str,
    sentence_danger: bool,
    control: AnyElement,
) -> AnyElement {
    div()
        .w_full()
        .py(theme::s12())
        .flex()
        .flex_col()
        .child(
            div()
                .text_token(theme::BODY_MEDIUM)
                .text_color(pal.text)
                .child(SharedString::from(label.to_string())),
        )
        .child(
            div()
                .text_token(theme::SMALL)
                .text_color(if sentence_danger {
                    pal.danger
                } else {
                    pal.muted
                })
                .child(SharedString::from(sentence.to_string())),
        )
        .child(
            div()
                .mt(theme::s12())
                .flex()
                .when(true, |el| el.child(control)),
        )
        .into_any_element()
}
