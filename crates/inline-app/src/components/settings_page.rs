//! Settings: a page like a profile. One sheet with side headings General,
//! Appearance, Vault and AI tools; each setting is its label, a sentence, and its control
//! directly under them, all from one left edge.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::components::{
    Button, ButtonKind, ClickHandler, PageHeader, Segmented, Sheet, SheetGroup, motion,
    tooltip_view,
};
use crate::hotkey_tray::HotkeySlot;
use crate::settings::Appearance;
use crate::theme::{self, Palette, TextStyled};

/// A sentence under a hotkey recorder: a warning in `text`, or an error in `danger`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyNote {
    pub text: String,
    pub error: bool,
}

impl HotkeyNote {
    pub fn warning(text: String) -> Self {
        Self { text, error: false }
    }

    pub fn error(text: String) -> Self {
        Self { text, error: true }
    }
}

#[derive(Debug, Clone)]
pub struct SettingsViewData {
    pub hotkey: String,
    pub snip_hotkey: Option<String>,
    /// The recorder that's listening for a key, if any.
    pub recording: Option<HotkeySlot>,
    /// Notes under the Show and Snip recorders.
    pub hotkey_notes: [Option<HotkeyNote>; 2],
    pub start_at_login: bool,
    pub appearance: Appearance,
    pub ui_scale: f32,
    pub vault_path: String,
    pub claude_connected: bool,
    pub claude_preview: Option<String>,
    pub claude_error: Option<String>,
    /// Settings › Plugins, in the order shown.
    pub plugins: Vec<PluginSetting>,
}

/// One plugin's row: what it does, what it runs, and whether it's on.
#[derive(Debug, Clone)]
pub struct PluginSetting {
    pub id: String,
    pub name: String,
    pub sentence: String,
    /// `None` while it waits in the inbox: there's nothing to turn on yet.
    pub on: Option<bool>,
    /// A button beside the switch, such as "Change…" for where knock.exe is.
    pub action: Option<String>,
}

type SlotHandler = Rc<dyn Fn(&HotkeySlot, &mut Window, &mut App) + 'static>;
type AppearanceHandler = Rc<dyn Fn(&Appearance, &mut Window, &mut App) + 'static>;
type ScaleHandler = Rc<dyn Fn(&f32, &mut Window, &mut App) + 'static>;
type BoolHandler = Rc<dyn Fn(&bool, &mut Window, &mut App) + 'static>;
type PluginHandler = Rc<dyn Fn(&(String, bool), &mut Window, &mut App) + 'static>;
type PluginActionHandler = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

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
    /// In its floating panel this wide (design px), which has its own title and frame.
    floating: Option<f32>,
    data: SettingsViewData,
    on_record: Option<SlotHandler>,
    on_cancel_record: Option<ClickHandler>,
    on_snip_off: Option<ClickHandler>,
    on_login: Option<BoolHandler>,
    on_appearance: Option<AppearanceHandler>,
    on_scale: Option<ScaleHandler>,
    on_open_vault: Option<ClickHandler>,
    on_claude_preview: Option<ClickHandler>,
    on_claude_apply: Option<ClickHandler>,
    on_claude_cancel: Option<ClickHandler>,
    on_copy_mcp: Option<ClickHandler>,
    on_copy_agents: Option<ClickHandler>,
    on_plugin: Option<PluginHandler>,
    on_plugin_action: Option<PluginActionHandler>,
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
    pub fn floating(mut self, width_px: f32) -> Self {
        self.floating = Some(width_px);
        self
    }

    pub fn new(palette: Palette, data: SettingsViewData) -> Self {
        Self {
            palette,
            floating: None,
            data,
            on_record: None,
            on_cancel_record: None,
            on_snip_off: None,
            on_login: None,
            on_appearance: None,
            on_scale: None,
            on_open_vault: None,
            on_claude_preview: None,
            on_plugin: None,
            on_plugin_action: None,
            on_claude_apply: None,
            on_claude_cancel: None,
            on_copy_mcp: None,
            on_copy_agents: None,
        }
    }

    /// Clicking a recorder starts (or, clicked again, cancels) recording that hotkey.
    pub fn on_record(mut self, f: impl Fn(&HotkeySlot, &mut Window, &mut App) + 'static) -> Self {
        self.on_record = Some(Rc::new(f));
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

    pub fn on_plugin_action(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_plugin_action = Some(Rc::new(f));
        self
    }

    pub fn on_plugin(
        mut self,
        f: impl Fn(&(String, bool), &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_plugin = Some(Rc::new(f));
        self
    }

    click_setter!(on_cancel_record);
    click_setter!(on_snip_off);
    click_setter!(on_open_vault);
    click_setter!(on_claude_preview);
    click_setter!(on_claude_apply);
    click_setter!(on_claude_cancel);
    click_setter!(on_copy_mcp);
    click_setter!(on_copy_agents);
}

impl RenderOnce for SettingsPage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let d = self.data;

        // General: one recorder per hotkey. Only one Cancel exists at a time, so it moves to
        // whichever recorder is listening.
        let mut cancel = self.on_cancel_record;
        let [show_note, snip_note] = d.hotkey_notes.clone();
        let show_recording = d.recording == Some(HotkeySlot::Show);
        let snip_recording = d.recording == Some(HotkeySlot::Snip);
        let show_ctl = hotkey_control(
            HotkeyControl {
                slot: HotkeySlot::Show,
                value: Some(d.hotkey.clone()),
                recording: show_recording,
                note: show_note,
                on_record: self.on_record.clone(),
                on_cancel: if show_recording { cancel.take() } else { None },
                on_off: None,
            },
            pal,
            window,
            cx,
        );
        let snip_ctl = hotkey_control(
            HotkeyControl {
                slot: HotkeySlot::Snip,
                value: d.snip_hotkey.clone(),
                recording: snip_recording,
                note: snip_note,
                on_record: self.on_record.clone(),
                on_cancel: if snip_recording { cancel.take() } else { None },
                on_off: self.on_snip_off,
            },
            pal,
            window,
            cx,
        );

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
                        .bg(pal.well)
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
                    "Shows or hides Inline from any app. Click it, then press any key or combination.",
                    false,
                    show_ctl,
                ),
                setting(
                    pal,
                    "Snip hotkey",
                    "Snips part of the screen, then opens Quick capture with the snip attached.",
                    false,
                    snip_ctl,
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
        let mut plugin_rows: Vec<AnyElement> = Vec::new();
        for (i, p) in d.plugins.iter().enumerate() {
            let control = match p.on {
                Some(on) => {
                    let mut seg = Segmented::new(
                        SharedString::from(format!("set-plugin-{i}")),
                        vec!["Off".into(), "On".into()],
                        usize::from(on),
                        pal,
                    );
                    if let Some(f) = self.on_plugin.clone() {
                        let id = p.id.clone();
                        seg = seg.on_select(move |k, w, cx| f(&(id.clone(), *k == 1), w, cx));
                    }
                    div().flex().child(seg).into_any_element()
                }
                None => div().into_any_element(),
            };
            let control = match (&p.action, self.on_plugin_action.clone()) {
                (Some(label), Some(f)) => {
                    let id = p.id.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s8())
                        .child(control)
                        .child(
                            Button::new(
                                SharedString::from(format!("set-plugin-action-{i}")),
                                label.clone(),
                                pal,
                            )
                            .on_click(move |_, w, cx| f(&id, w, cx)),
                        )
                        .into_any_element()
                }
                _ => control,
            };
            plugin_rows.push(setting(pal, &p.name, &p.sentence, false, control));
        }
        if !plugin_rows.is_empty() {
            plugin_rows.push(
                div()
                    .pb(theme::s12())
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(
                        "If a plugin misbehaves, start Inline with --no-plugins and turn it off here.",
                    )
                    .into_any_element(),
            );
        }
        let has_plugins = !plugin_rows.is_empty();
        let plugins = SheetGroup::new("Plugins", plugin_rows);

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::block_gap())
            .when(self.floating.is_none(), |el| {
                el.child(PageHeader::new(pal, "Settings").when("Saved to settings.toml."))
            })
            .child({
                let sheet = Sheet::new(pal).groups(if has_plugins {
                    vec![general, appearance, vault_group, ai, plugins]
                } else {
                    vec![general, appearance, vault_group, ai]
                });
                match self.floating {
                    Some(w) => sheet.inside(w),
                    None => sheet,
                }
            })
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

struct HotkeyControl {
    slot: HotkeySlot,
    value: Option<String>,
    recording: bool,
    note: Option<HotkeyNote>,
    on_record: Option<SlotHandler>,
    on_cancel: Option<ClickHandler>,
    on_off: Option<ClickHandler>,
}

/// A hotkey recorder: a field showing the key (or `Off`) that listens when clicked, with
/// `Cancel` while listening and `Turn off` for an optional hotkey, then one sentence under it
/// when there's something to say.
fn hotkey_control(c: HotkeyControl, pal: Palette, window: &mut Window, cx: &mut App) -> AnyElement {
    let id = match c.slot {
        HotkeySlot::Show => "set-hotkey",
        HotkeySlot::Snip => "set-snip-hotkey",
    };
    let (h, on_hover) = motion::hover(id, window, cx);
    let line = theme::hairline(window);
    let slot = c.slot;
    let label: SharedString = if c.recording {
        "Press a key or combination".into()
    } else {
        c.value.clone().unwrap_or_else(|| "Off".into()).into()
    };
    let label_color = if c.recording || c.value.is_some() {
        pal.text
    } else {
        pal.muted
    };
    let field = div()
        .id(id)
        .h(theme::ctl_height())
        .min_w(theme::hotkey_field_width())
        .px(theme::ctl_pad_x())
        .flex()
        .items_center()
        .rounded(theme::r_ctl())
        .bg(if c.recording {
            pal.surface_hi
        } else {
            pal.surface
        })
        .border(line)
        .border_color(if c.recording {
            pal.line_strong
        } else {
            theme::mix(pal.edge, pal.line_strong, h)
        })
        .cursor_pointer()
        .whitespace_nowrap()
        .text_token(theme::SMALL_MEDIUM)
        .text_color(label_color)
        .on_hover(on_hover)
        .when(!c.recording, |el| {
            el.tooltip(move |_, cx| tooltip_view("Click, then press a key", None, pal, cx))
        })
        .when_some(c.on_record, |el, f| {
            el.on_click(move |_, window, cx| f(&slot, window, cx))
        })
        .child(label);

    let show_off = !c.recording && c.value.is_some() && c.on_off.is_some();
    let note: Option<(String, gpui::Hsla)> = if c.recording {
        Some((
            "Your hotkeys are paused until you press a key.".into(),
            pal.muted,
        ))
    } else {
        c.note
            .map(|n| (n.text, if n.error { pal.danger } else { pal.text }))
    };

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(theme::s8())
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme::s8())
                .child(field)
                .when(c.recording, |el| {
                    el.child(
                        Button::new(SharedString::from(format!("{id}-cancel")), "Cancel", pal)
                            .kind(ButtonKind::Quiet)
                            .on_click_opt(c.on_cancel),
                    )
                })
                .when(show_off, |el| {
                    el.child(
                        Button::new(SharedString::from(format!("{id}-off")), "Turn off", pal)
                            .kind(ButtonKind::Quiet)
                            .on_click_opt(c.on_off),
                    )
                }),
        )
        .when_some(note, |el, (text, color)| {
            el.child(
                div()
                    .w_full()
                    .text_token(theme::SMALL)
                    .text_color(color)
                    .child(SharedString::from(text)),
            )
        })
        .into_any_element()
}
