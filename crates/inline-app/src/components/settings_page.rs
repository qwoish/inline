//! Settings: the groups down the left, one group at a
//! time on the right, and search across all of them. Each setting is its label, a sentence and
//! its control under them, from one left edge. The words come from `settings::SETTINGS`.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::components::{Button, ButtonKind, ClickHandler, Segmented, motion, tooltip_view};
use crate::hotkey_tray::{HotkeySlot, SLOTS};
use crate::settings::{Appearance, Group, Motion, SettingInfo, UpdateFrom};
use crate::theme::{self, Palette, TextStyled, tile};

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

/// A theme to pick: its name, the palette it makes (for its small picture), and whether it's
/// the one in use.
#[derive(Debug, Clone)]
pub struct ThemeChoice {
    /// `None` is Night or Day as Inline ships them.
    pub name: Option<String>,
    pub palette: Palette,
    pub chosen: bool,
    /// Something in it that would be hard to read.
    pub warning: Option<String>,
}

/// A file in the themes folder that can't be used, and why.
#[derive(Debug, Clone)]
pub struct BrokenTheme {
    pub file: String,
    pub error: String,
    pub path: PathBuf,
}

/// What a click in Settings asks for, besides hotkeys, Claude Code and plugins.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Group(Group),
    ReopenTabs(bool),
    SnipNote(bool),
    AttachCopied(bool),
    KeepCopied(bool),
    Notices(bool),
    NoteSize(f32),
    NoteMarks(bool),
    KeepDays(u32),
    EarlierAfter(u32),
    Motion(Motion),
    SidebarNames(bool),
    LibraryKeys(bool),
    /// Inline's own icon: the dark one, or the pale one.
    DarkIcon(bool),
    /// Hides a place of the Library, by its key, or brings it back.
    Hidden(String, bool),
    Theme {
        night: bool,
        name: Option<String>,
    },
    /// Opens a file in its app.
    OpenFile(PathBuf),
    /// Opens a folder in Explorer.
    OpenFolder(PathBuf),
    /// Copies the theme in use into a new file, to change.
    MakeTheme,
    /// Where newer versions are looked for.
    UpdateFrom(UpdateFrom),
    /// Picks the folder updates come from.
    PickUpdateFolder,
    /// Looks for a newer version now.
    CheckUpdates,
    /// Opens the page with the newest release in the browser.
    OpenReleases,
    /// Makes a copy of the vault, runs the newer setup and quits.
    UpdateNow,
    /// Shows the first-start tour again.
    ShowTour,
    /// Makes a copy of the vault now.
    MakeCopy,
    /// A copy every week, or none.
    WeeklyCopy(bool),
    /// Picks the folder the weekly copies go in.
    PickCopyFolder,
    /// Takes Inline out of an AI tool.
    Disconnect(inline_core::setup::Tool),
    /// Shows what older versions brought too, or only this one.
    EarlierVersions(bool),
    /// Copies "Inline 0.18.0", to tell someone which one you have.
    CopyVersion,
}

/// What Settings says about updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateLine {
    /// Not looked yet.
    Unknown,
    Looking,
    UpToDate,
    /// There's a newer version.
    Ready(String),
    /// Fetching the setup: how far it is, once that's known.
    Downloading(Option<u64>),
    /// Updating: the copy of the vault, then the setup.
    Updating,
    Problem(String),
}

#[derive(Debug, Clone)]
pub struct SettingsViewData {
    /// The key of each hotkey, in [`HotkeySlot::ALL`]'s order.
    pub hotkeys: [Option<String>; SLOTS],
    /// The recorder that's listening for a key, if any.
    pub recording: Option<HotkeySlot>,
    /// Notes under the Show and Snip recorders.
    pub hotkey_notes: [Option<HotkeyNote>; SLOTS],
    pub start_at_login: bool,
    pub reopen_tabs: bool,
    pub attach_copied: bool,
    pub keep_copied: bool,
    pub snip_note: bool,
    pub earlier_versions: bool,
    pub notices: bool,
    pub note_size: f32,
    pub note_marks: bool,
    pub appearance: Appearance,
    pub ui_scale: f32,
    pub sidebar_names: bool,
    pub library_keys: bool,
    pub dark_icon: bool,
    /// The Library's places: key, name, and whether it shows.
    pub library: Vec<(String, SharedString, bool)>,
    pub motion: Motion,
    pub keep_days: u32,
    pub earlier_after_hours: u32,
    pub night_themes: Vec<ThemeChoice>,
    pub day_themes: Vec<ThemeChoice>,
    pub broken_themes: Vec<BrokenTheme>,
    pub vault_path: PathBuf,
    pub settings_path: PathBuf,
    pub themes_dir: PathBuf,
    pub claude_connected: bool,
    /// Connected by an older version, which had less to offer.
    pub claude_older: bool,
    /// Codex and Cursor, when Inline is in them.
    pub others_connected: Vec<inline_core::setup::Tool>,
    pub claude_connecting: bool,
    pub claude_preview: Option<String>,
    pub claude_error: Option<String>,
    /// Settings › Plugins, in the order shown.
    pub plugins: Vec<PluginSetting>,
    pub version: String,
    /// The day this version was put on this PC, if it was installed.
    pub installed: Option<String>,
    /// The folder Inline runs from.
    pub program_dir: Option<PathBuf>,
    pub update_from: UpdateFrom,
    pub update_folder: Option<PathBuf>,
    /// A portable copy can't take a setup.
    pub portable: bool,
    pub update: UpdateLine,
    pub copies_dir: PathBuf,
    /// The newest copy of the vault, as "21 December at 14.30 UTC", if any.
    pub newest_copy: Option<String>,
    pub weekly_copy: bool,
    pub weekly_folder: Option<PathBuf>,
    /// How the weekly copy is doing.
    pub weekly_said: Option<String>,
}

/// One plugin's row: what it does, what it runs, and whether it's on.
#[derive(Debug, Clone)]
pub struct PluginSetting {
    pub id: String,
    pub name: String,
    pub sentence: String,
    /// `None` while it waits in the inbox: there's nothing to turn on yet.
    pub on: Option<bool>,
    /// A button beside the switch, such as "Choose knock.exe…".
    pub action: Option<String>,
}

type SlotHandler = Rc<dyn Fn(&HotkeySlot, &mut Window, &mut App) + 'static>;
type AppearanceHandler = Rc<dyn Fn(&Appearance, &mut Window, &mut App) + 'static>;
type ScaleHandler = Rc<dyn Fn(&f32, &mut Window, &mut App) + 'static>;
type BoolHandler = Rc<dyn Fn(&bool, &mut Window, &mut App) + 'static>;
type PluginHandler = Rc<dyn Fn(&(String, bool), &mut Window, &mut App) + 'static>;
type PluginActionHandler = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;
pub type ChangeHandler = Rc<dyn Fn(&Change, &mut Window, &mut App) + 'static>;
pub type PressHandler = Box<dyn Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static>;

const APPEARANCES: [Appearance; 3] = [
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
/// How big a note reads, in px.
const NOTE_SIZES: [(&str, f32); 4] = [
    ("Small", theme::READ_SMALL_PX),
    ("Normal", theme::READ_PX),
    ("Large", theme::READ_LARGE_PX),
    ("Larger", theme::READ_MAX_PX),
];
const KEEP_DAYS: [(&str, u32); 4] = [
    ("7 days", 7),
    ("30 days", 30),
    ("90 days", 90),
    ("Always", 0),
];
const EARLIER: [(&str, u32); 3] = [("1 hour", 1), ("6 hours", 6), ("1 day", 24)];
pub const UPDATES_FROM: [(&str, UpdateFrom); 3] = [
    ("Off", UpdateFrom::Off),
    ("From GitHub", UpdateFrom::Github),
    ("From a folder", UpdateFrom::Folder),
];

const MOTIONS: [(&str, Motion); 3] = [
    ("Follow Windows", Motion::FollowWindows),
    ("Less", Motion::Less),
    ("Full", Motion::Full),
];

/// Settings' search field: a well with the search icon. `on_press` runs when it's pressed.
pub fn search_field(
    pal: Palette,
    input: &gpui::Entity<gpui_component::input::InputState>,
    searching: bool,
    on_press: PressHandler,
    window: &mut Window,
) -> AnyElement {
    div()
        .flex_shrink_0()
        .mx(theme::s24())
        .mt(theme::s12())
        .h(theme::ctl_height())
        .pl(theme::ctl_pad_x())
        .pr(theme::ctl_pad_x())
        .flex()
        .items_center()
        .gap(theme::s8())
        .rounded(theme::r_ctl())
        .bg(pal.well)
        .border(theme::hairline(window))
        .border_color(if searching { pal.line_strong } else { pal.line })
        .on_mouse_down(gpui::MouseButton::Left, on_press)
        .child(
            gpui::svg()
                .path(crate::assets::SEARCH)
                .size(theme::icon_size())
                .flex_none()
                .text_color(pal.muted),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(crate::components::plain_input(input, theme::SMALL)),
        )
        .into_any_element()
}

/// The groups down the left of Settings. None is picked while searching.
pub fn settings_nav(
    pal: Palette,
    picked: Option<Group>,
    on: ChangeHandler,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mut col = div()
        .w(theme::r(theme::SETTINGS_NAV_PX))
        .flex_none()
        .h_full()
        .flex()
        .flex_col()
        .gap(theme::r(theme::SETTINGS_NAV_GAP_PX))
        .px(theme::s8())
        .py(theme::s12())
        .border_r(theme::hairline(window))
        .border_color(pal.line);
    for g in Group::ALL {
        let on_pick = on.clone();
        let id = SharedString::from(format!("settings-group-{}", g.label()));
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let is = picked == Some(g);
        col = col.child(
            div()
                .id(id)
                .h(theme::ctl_height())
                .px(theme::s12())
                .flex()
                .items_center()
                .rounded(theme::r_ctl())
                // The edge's room, so picking one moves nothing.
                .border(theme::hairline(window))
                .border_color(pal.edge.opacity(0.0))
                .cursor_pointer()
                .text_token(theme::SMALL_MEDIUM)
                .text_color(if is { pal.text } else { pal.muted })
                .when(is, |el| crate::components::raised(el, pal, window))
                .when(!is, |el| el.bg(theme::mix(pal.shell, pal.surface_hi, h)))
                .on_hover(on_hover)
                .on_click(move |_, w, cx| on_pick(&Change::Group(g), w, cx))
                .child(g.label()),
        );
    }
    col.into_any_element()
}

#[derive(IntoElement)]
pub struct SettingsPage {
    palette: Palette,
    data: SettingsViewData,
    /// The settings to show, in page order, under their groups' names.
    shown: Vec<&'static SettingInfo>,
    on_record: Option<SlotHandler>,
    on_cancel_record: Option<ClickHandler>,
    on_hotkey_off: Option<SlotHandler>,
    on_login: Option<BoolHandler>,
    on_appearance: Option<AppearanceHandler>,
    on_scale: Option<ScaleHandler>,
    on_change: Option<ChangeHandler>,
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
    pub fn new(palette: Palette, data: SettingsViewData, shown: Vec<&'static SettingInfo>) -> Self {
        Self {
            palette,
            data,
            shown,
            on_record: None,
            on_cancel_record: None,
            on_hotkey_off: None,
            on_login: None,
            on_appearance: None,
            on_scale: None,
            on_change: None,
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
    /// Turns a hotkey off.
    pub fn on_hotkey_off(
        mut self,
        f: impl Fn(&HotkeySlot, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_hotkey_off = Some(Rc::new(f));
        self
    }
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

    pub fn on_change(mut self, f: ChangeHandler) -> Self {
        self.on_change = Some(f);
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
    click_setter!(on_claude_preview);
    click_setter!(on_claude_apply);
    click_setter!(on_claude_cancel);
    click_setter!(on_copy_mcp);
    click_setter!(on_copy_agents);
}

/// A choice of a few: the one matching `now` is picked, and picking sends `make(value)`.
fn choice<T: Copy + 'static>(
    id: &str,
    pal: Palette,
    options: &[(&str, T)],
    now: impl Fn(T) -> bool,
    on: Option<ChangeHandler>,
    make: impl Fn(T) -> Change + 'static,
) -> AnyElement {
    let values: Vec<T> = options.iter().map(|(_, v)| *v).collect();
    let picked = values.iter().position(|v| now(*v)).unwrap_or(usize::MAX);
    Segmented::new(
        SharedString::from(id.to_string()),
        options
            .iter()
            .map(|(l, _)| SharedString::from(l.to_string()))
            .collect(),
        picked,
        pal,
    )
    .on_select(move |i, w, cx| {
        if let (Some(cb), Some(v)) = (on.as_ref(), values.get(*i)) {
            cb(&make(*v), w, cx);
        }
    })
    .into_any_element()
}

fn off_on(
    id: &str,
    pal: Palette,
    on: bool,
    cb: Option<ChangeHandler>,
    make: fn(bool) -> Change,
) -> AnyElement {
    choice(
        id,
        pal,
        &[("Off", false), ("On", true)],
        move |v| v == on,
        cb,
        make,
    )
}

/// A button that sends one change.
fn change_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    pal: Palette,
    on: Option<ChangeHandler>,
    change: Change,
) -> Button {
    Button::new(id.into(), label, pal).on_click(move |_, w, cx| {
        if let Some(f) = on.as_ref() {
            f(&change, w, cx);
        }
    })
}

/// A path in the code face, and its buttons under it.
fn path_row(pal: Palette, path: &std::path::Path, buttons: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme::s8())
        .child(
            div()
                .w_full()
                .text_token(theme::CODE)
                .text_color(pal.ink)
                .child(SharedString::from(path.display().to_string())),
        )
        .child(div().flex().gap(theme::s8()).children(buttons))
        .into_any_element()
}

/// A theme as a small picture of Inline in it, its name under it, and a check when in use.
fn theme_tile(
    id: SharedString,
    c: &ThemeChoice,
    night: bool,
    pal: Palette,
    on: Option<ChangeHandler>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let t = c.palette;
    let (h, on_hover) = motion::hover(id.clone(), window, cx);
    let (w, ht) = theme::theme_tile();
    let line = theme::hairline(window);
    let bar_h = theme::r(tile::BAR);
    let side_w = theme::r(tile::SIDE);
    let stroke = |colour: gpui::Hsla, width: f32, high: f32| {
        div()
            .h(theme::r(high))
            .w(theme::r(width))
            .rounded(theme::r(tile::ROUND_LINE))
            .bg(colour)
    };
    let picture = div()
        .relative()
        .w(w)
        .h(ht)
        .rounded(theme::r_ctl())
        .overflow_hidden()
        .bg(t.shell)
        .border(if c.chosen { line * 2.0 } else { line })
        .border_color(if c.chosen {
            pal.text
        } else {
            theme::mix(pal.line_strong, pal.muted, h)
        })
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .right_0()
                .h(bar_h)
                .bg(t.bar),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .top(bar_h)
                .bottom_0()
                .w(side_w)
                .bg(t.bar)
                .flex()
                .flex_col()
                .items_center()
                .gap(theme::r(tile::GAP))
                .pt(theme::r(tile::INSET))
                .child(stroke(t.control, tile::PLACE_W, tile::PLACE_H))
                .child(stroke(t.muted, tile::NAME_W, tile::LINE_H))
                .child(stroke(t.muted, tile::NAME_W, tile::LINE_H)),
        )
        .child(
            div()
                .absolute()
                .left(side_w)
                .top(bar_h)
                .right_0()
                .bottom_0()
                .p(theme::r(tile::PAD))
                .flex()
                .flex_col()
                .gap(theme::r(tile::INSET))
                .child(stroke(t.text, tile::TITLE_W, tile::TITLE_H))
                .child(
                    div()
                        .w_full()
                        .p(theme::r(tile::INSET))
                        .rounded(theme::r(tile::ROUND))
                        .bg(t.surface)
                        .border(line)
                        .border_color(t.line)
                        .flex()
                        .flex_col()
                        .gap(theme::r(tile::GAP))
                        .child(stroke(t.ink, tile::TEXT_W, tile::LINE_H))
                        .child(stroke(t.muted, tile::QUIET_W, tile::LINE_H)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::r(tile::GAP))
                        .child(
                            div()
                                .w(theme::r(tile::BUTTON_W))
                                .h(theme::r(tile::CONTROL_H))
                                .rounded(theme::r(tile::ROUND_CONTROL))
                                .bg(t.accent)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(stroke(t.on_accent, tile::LABEL_W, tile::LABEL_H)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .h(theme::r(tile::CONTROL_H))
                                .rounded(theme::r(tile::ROUND_CONTROL))
                                .bg(t.well)
                                .border(line)
                                .border_color(t.line),
                        ),
                ),
        );
    let name = c.name.clone();
    let label: SharedString = c
        .name
        .clone()
        .unwrap_or_else(|| if night { "Night" } else { "Day" }.into())
        .into();
    div()
        .id(id)
        .w(w)
        .flex()
        .flex_col()
        .gap(theme::s4())
        .cursor_pointer()
        .on_hover(on_hover)
        .when_some(on, |el, f| {
            el.on_click(move |_, win, cx| {
                f(
                    &Change::Theme {
                        night,
                        name: name.clone(),
                    },
                    win,
                    cx,
                )
            })
        })
        .child(picture)
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme::s4())
                .text_token(theme::SMALL_MEDIUM)
                .text_color(pal.text)
                .when(c.chosen, |el| {
                    el.child(
                        gpui::svg()
                            .path(crate::assets::CHECK)
                            .size(theme::r(tile::CHECK))
                            .flex_none()
                            .text_color(pal.text),
                    )
                })
                .child(label)
                .when(c.name.is_none(), |el| {
                    el.child(
                        div()
                            .text_token(theme::SMALL)
                            .text_color(pal.muted)
                            .child("built in"),
                    )
                }),
        )
        .into_any_element()
}

/// One of Inline's own icons to pick, its name under it, and a check when in use.
fn icon_tile(
    dark: bool,
    chosen: bool,
    pal: Palette,
    on: Option<ChangeHandler>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = SharedString::from(if dark { "icon-dark" } else { "icon-pale" });
    let (h, on_hover) = motion::hover(id.clone(), window, cx);
    let line = theme::hairline(window);
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap(theme::s4())
        .cursor_pointer()
        .on_hover(on_hover)
        .when_some(on, |el, f| {
            el.on_click(move |_, win, cx| f(&Change::DarkIcon(dark), win, cx))
        })
        .child(
            div()
                .p(theme::s12())
                .rounded(theme::r_ctl())
                .bg(pal.well)
                .border(if chosen { line * 2.0 } else { line })
                .border_color(if chosen {
                    pal.text
                } else {
                    theme::mix(pal.line_strong, pal.muted, h)
                })
                .child(
                    crate::pictures::pasted(crate::app_icon::picture(dark))
                        .size(theme::r(tile::ICON)),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme::s4())
                .text_token(theme::SMALL_MEDIUM)
                .text_color(pal.text)
                .when(chosen, |el| {
                    el.child(
                        gpui::svg()
                            .path(crate::assets::CHECK)
                            .size(theme::r(tile::CHECK))
                            .flex_none()
                            .text_color(pal.text),
                    )
                })
                .child(if dark { "Dark" } else { "Light" }),
        )
        .into_any_element()
}

impl RenderOnce for SettingsPage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let d = self.data;
        let on = self.on_change.clone();
        let mut cancel = self.on_cancel_record;
        let (mut preview_h, mut apply_h, mut cancel_h) = (
            self.on_claude_preview,
            self.on_claude_apply,
            self.on_claude_cancel,
        );
        let (mut copy_mcp, mut copy_agents) = (self.on_copy_mcp, self.on_copy_agents);

        let mut col = div().w_full().flex().flex_col();
        let mut last_group: Option<Group> = None;
        // Theme files that can't be used are said once, under the first theme setting shown.
        let mut broken_said = false;
        if self.shown.is_empty() {
            col = col.child(
                div()
                    .pt(theme::s24())
                    .text_token(theme::BODY)
                    .text_color(pal.muted)
                    .child("No setting has those words."),
            );
        }
        for info in self.shown {
            if last_group != Some(info.group) {
                col = col.child(
                    div()
                        .when(last_group.is_some(), |el| {
                            el.mt(theme::s24())
                                .border_t(theme::hairline(window))
                                .border_color(pal.line)
                        })
                        .pt(theme::s16())
                        .text_token(theme::SMALL_STRONG)
                        .text_color(pal.muted)
                        .child(info.group.label()),
                );
                last_group = Some(info.group);
            }
            let mut sentence = info.sentence.to_string();
            let mut extra: Option<AnyElement> = None;
            let control: AnyElement = match info.id {
                "window_keys" => window_keys(pal, window),
                id if slot_of(id).is_some() => {
                    let slot = slot_of(id).unwrap_or(HotkeySlot::Show);
                    let recording = d.recording == Some(slot);
                    let value = d.hotkeys[slot.index()].clone();
                    let note = d.hotkey_notes[slot.index()].clone();
                    // Inline can't be without a way to show it.
                    let on_off = self
                        .on_hotkey_off
                        .clone()
                        .filter(|_| slot != HotkeySlot::Show)
                        .map(|f| {
                            Box::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                                f(&slot, w, cx)
                            }) as ClickHandler
                        });
                    hotkey_control(
                        HotkeyControl {
                            slot,
                            value,
                            recording,
                            note,
                            on_record: self.on_record.clone(),
                            on_cancel: if recording { cancel.take() } else { None },
                            on_off,
                        },
                        pal,
                        window,
                        cx,
                    )
                }
                "start_at_login" => {
                    let cb = self.on_login.clone();
                    Segmented::new(
                        "set-login",
                        vec!["Off".into(), "On".into()],
                        usize::from(d.start_at_login),
                        pal,
                    )
                    .on_select(move |i, w, cx| {
                        if let Some(cb) = cb.as_ref() {
                            cb(&(*i == 1), w, cx);
                        }
                    })
                    .into_any_element()
                }
                "reopen_tabs" => off_on(
                    "set-reopen",
                    pal,
                    d.reopen_tabs,
                    on.clone(),
                    Change::ReopenTabs,
                ),
                "snip_note" => off_on(
                    "set-snip-note",
                    pal,
                    d.snip_note,
                    on.clone(),
                    Change::SnipNote,
                ),
                "attach_copied" => off_on(
                    "set-attach",
                    pal,
                    d.attach_copied,
                    on.clone(),
                    Change::AttachCopied,
                ),
                "keep_copied" => off_on(
                    "set-keep-copied",
                    pal,
                    d.keep_copied,
                    on.clone(),
                    Change::KeepCopied,
                ),
                "notices" => off_on("set-notices", pal, d.notices, on.clone(), Change::Notices),
                "note_marks" => off_on(
                    "set-marks",
                    pal,
                    d.note_marks,
                    on.clone(),
                    Change::NoteMarks,
                ),
                "note_size" => {
                    let now = d.note_size;
                    choice(
                        "set-note-size",
                        pal,
                        &NOTE_SIZES,
                        move |v| (v - now).abs() < 0.5,
                        on.clone(),
                        Change::NoteSize,
                    )
                }
                "claude_code" => {
                    if let Some(err) = d.claude_error.clone() {
                        extra = Some(
                            div()
                                .mt(theme::s8())
                                .text_token(theme::SMALL)
                                .text_color(pal.danger)
                                .child(SharedString::from(err))
                                .into_any_element(),
                        );
                    }
                    if d.claude_connected {
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s8())
                            .text_token(theme::SMALL_MEDIUM)
                            .text_color(pal.text)
                            .child(
                                div()
                                    .size(theme::r(theme::DOT_PX))
                                    .rounded_full()
                                    .bg(pal.text),
                            )
                            .child("Connected")
                            .child(
                                change_button(
                                    "set-claude-disconnect",
                                    "Disconnect",
                                    pal,
                                    on.clone(),
                                    Change::Disconnect(inline_core::setup::Tool::ClaudeCode),
                                )
                                .kind(ButtonKind::Quiet),
                            )
                            .into_any_element()
                    } else if let Some(preview) = d.claude_preview.clone() {
                        sentence = "This is the exact change. Nothing is written until you apply it, and the old files are kept.".into();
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
                                        Button::new(
                                            "set-claude-apply",
                                            if d.claude_connecting {
                                                "Connecting…"
                                            } else {
                                                "Apply with backups"
                                            },
                                            pal,
                                        )
                                        .kind(ButtonKind::Main)
                                        .on_click_opt(apply_h.take()),
                                    )
                                    .child(
                                        Button::new("set-claude-cancel", "Cancel", pal)
                                            .kind(ButtonKind::Quiet)
                                            .on_click_opt(cancel_h.take()),
                                    ),
                            )
                            .into_any_element()
                    } else {
                        let label = if d.claude_older {
                            sentence = "Connected by an older version. Update it, and agents also get new messages while they work.".into();
                            "Update connection…"
                        } else {
                            "Connect…"
                        };
                        Button::new("set-claude-connect", label, pal)
                            .on_click_opt(preview_h.take())
                            .into_any_element()
                    }
                }
                "other_tools" => div()
                    .flex()
                    .flex_wrap()
                    .gap(theme::s8())
                    .child(
                        Button::new("set-copy-mcp", "Copy MCP snippet", pal)
                            .on_click_opt(copy_mcp.take()),
                    )
                    .child(
                        Button::new("set-copy-agents", "Copy AGENTS.md block", pal)
                            .on_click_opt(copy_agents.take()),
                    )
                    .children(d.others_connected.iter().map(|t| {
                        change_button(
                            format!("set-disconnect-{}", t.name()),
                            format!("Disconnect {}", t.name()),
                            pal,
                            on.clone(),
                            Change::Disconnect(*t),
                        )
                        .kind(ButtonKind::Quiet)
                    }))
                    .into_any_element(),
                "keep_days" => {
                    let now = d.keep_days;
                    choice(
                        "set-keep",
                        pal,
                        &KEEP_DAYS,
                        move |v| v == now,
                        on.clone(),
                        Change::KeepDays,
                    )
                }
                "earlier_after" => {
                    let now = d.earlier_after_hours;
                    choice(
                        "set-earlier",
                        pal,
                        &EARLIER,
                        move |v| v == now,
                        on.clone(),
                        Change::EarlierAfter,
                    )
                }
                "appearance" => {
                    let cb = self.on_appearance.clone();
                    Segmented::new(
                        "set-theme",
                        APPEARANCES
                            .iter()
                            .map(|m| SharedString::from(m.label()))
                            .collect(),
                        APPEARANCES
                            .iter()
                            .position(|m| *m == d.appearance)
                            .unwrap_or(0),
                        pal,
                    )
                    .on_select(move |i, w, cx| {
                        if let (Some(cb), Some(m)) = (cb.as_ref(), APPEARANCES.get(*i)) {
                            cb(m, w, cx);
                        }
                    })
                    .into_any_element()
                }
                "dark_icon" => div()
                    .flex()
                    .gap(theme::s12())
                    .children([false, true].map(|dark| {
                        icon_tile(dark, dark == d.dark_icon, pal, on.clone(), window, cx)
                    }))
                    .into_any_element(),
                "theme_night" | "theme_day" => {
                    let night = info.id == "theme_night";
                    let list = if night {
                        &d.night_themes
                    } else {
                        &d.day_themes
                    };
                    // Rows of four: GPUI doesn't measure wrapped rows' height.
                    let mut tiles = div().flex().flex_col().gap(theme::s12());
                    for (r, row) in list.chunks(theme::THEME_TILES_A_ROW).enumerate() {
                        let mut line = div().flex().gap(theme::s12());
                        for (k, c) in row.iter().enumerate() {
                            line = line.child(theme_tile(
                                SharedString::from(format!(
                                    "{}-{}",
                                    info.id,
                                    r * theme::THEME_TILES_A_ROW + k
                                )),
                                c,
                                night,
                                pal,
                                on.clone(),
                                window,
                                cx,
                            ));
                        }
                        tiles = tiles.child(line);
                    }
                    let warning = list
                        .iter()
                        .find(|c| c.chosen)
                        .and_then(|c| c.warning.clone());
                    let broken: &[BrokenTheme] = if broken_said {
                        &[]
                    } else {
                        broken_said = true;
                        &d.broken_themes
                    };
                    if warning.is_some() || !broken.is_empty() {
                        let mut notes = div()
                            .w_full()
                            .mt(theme::s12())
                            .flex()
                            .flex_col()
                            .gap(theme::s8());
                        if let Some(w) = warning {
                            notes = notes.child(
                                div()
                                    .text_token(theme::SMALL)
                                    .text_color(pal.muted)
                                    .child(SharedString::from(w)),
                            );
                        }
                        for (k, b) in broken.iter().enumerate() {
                            notes = notes.child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(theme::s8())
                                            .text_token(theme::SMALL)
                                            .text_color(pal.muted)
                                            .child(
                                                div()
                                                    .text_token(theme::SMALL_MEDIUM)
                                                    .text_color(pal.text)
                                                    .child(SharedString::from(b.file.clone())),
                                            )
                                            .child("can't be used.")
                                            .child(
                                                change_button(
                                                    format!("set-broken-{k}"),
                                                    "Open the file",
                                                    pal,
                                                    on.clone(),
                                                    Change::OpenFile(b.path.clone()),
                                                )
                                                .kind(ButtonKind::Quiet),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .text_token(theme::SMALL)
                                            .text_color(pal.muted)
                                            .child(SharedString::from(b.error.clone())),
                                    ),
                            );
                        }
                        extra = Some(notes.into_any_element());
                    }
                    tiles.into_any_element()
                }
                "ui_scale" => {
                    let cb = self.on_scale.clone();
                    Segmented::new(
                        "set-scale",
                        SCALES.iter().map(|(l, _)| SharedString::from(*l)).collect(),
                        SCALES
                            .iter()
                            .position(|(_, v)| (d.ui_scale - v).abs() < 0.03)
                            .unwrap_or(usize::MAX),
                        pal,
                    )
                    .on_select(move |i, w, cx| {
                        if let (Some(cb), Some((_, v))) = (cb.as_ref(), SCALES.get(*i)) {
                            cb(v, w, cx);
                        }
                    })
                    .into_any_element()
                }
                "sidebar_names" => off_on(
                    "set-names",
                    pal,
                    d.sidebar_names,
                    on.clone(),
                    Change::SidebarNames,
                ),
                "library_keys" => {
                    let now = d.library_keys;
                    choice(
                        "set-library-keys",
                        pal,
                        &[("Names beside", false), ("Keys", true)],
                        move |v| v == now,
                        on.clone(),
                        Change::LibraryKeys,
                    )
                }
                "library_shown" => div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .gap(theme::s8())
                    .children(d.library.iter().map(|(key, name, shown)| {
                        change_button(
                            format!("set-shown-{key}"),
                            name.clone(),
                            pal,
                            on.clone(),
                            Change::Hidden(key.clone(), *shown),
                        )
                        .kind(if *shown {
                            ButtonKind::Default
                        } else {
                            ButtonKind::Quiet
                        })
                    }))
                    .into_any_element(),
                "motion" => {
                    let now = d.motion;
                    choice(
                        "set-motion",
                        pal,
                        &MOTIONS,
                        move |v| v == now,
                        on.clone(),
                        Change::Motion,
                    )
                }
                "plugins" => {
                    let mut rows = div().w_full().flex().flex_col();
                    for (i, p) in d.plugins.iter().enumerate() {
                        let switch = p.on.map(|now| {
                            let f = self.on_plugin.clone();
                            let id = p.id.clone();
                            Segmented::new(
                                SharedString::from(format!("set-plugin-{i}")),
                                vec!["Off".into(), "On".into()],
                                usize::from(now),
                                pal,
                            )
                            .on_select(move |k, w, cx| {
                                if let Some(f) = f.as_ref() {
                                    f(&(id.clone(), *k == 1), w, cx);
                                }
                            })
                        });
                        let action = match (&p.action, self.on_plugin_action.clone()) {
                            (Some(label), Some(f)) => {
                                let id = p.id.clone();
                                Some(
                                    Button::new(
                                        SharedString::from(format!("set-plugin-action-{i}")),
                                        label.clone(),
                                        pal,
                                    )
                                    .kind(ButtonKind::Quiet)
                                    .on_click(move |_, w, cx| f(&id, w, cx)),
                                )
                            }
                            _ => None,
                        };
                        rows = rows.child(
                            div()
                                .w_full()
                                .py(theme::s12())
                                .flex()
                                .items_center()
                                .gap(theme::s12())
                                .when(i > 0, |el| {
                                    el.border_t(theme::hairline(window)).border_color(pal.line)
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_token(theme::BODY_MEDIUM)
                                                .text_color(pal.text)
                                                .child(SharedString::from(p.name.clone())),
                                        )
                                        .child(
                                            div()
                                                .text_token(theme::SMALL)
                                                .text_color(pal.muted)
                                                .child(SharedString::from(p.sentence.clone())),
                                        ),
                                )
                                .children(action)
                                .children(switch),
                        );
                    }
                    rows.into_any_element()
                }
                "vault" => path_row(
                    pal,
                    &d.vault_path,
                    vec![
                        change_button(
                            "set-open-vault",
                            "Open folder",
                            pal,
                            on.clone(),
                            Change::OpenFolder(d.vault_path.clone()),
                        )
                        .into_any_element(),
                    ],
                ),
                "settings_file" => path_row(pal, &d.settings_path, Vec::new()),
                "copies" => {
                    if let Some(made) = &d.newest_copy {
                        sentence = format!("{sentence} The newest is from {made}.");
                    }
                    path_row(
                        pal,
                        &d.copies_dir,
                        vec![
                            change_button(
                                "set-make-copy",
                                "Make a copy now",
                                pal,
                                on.clone(),
                                Change::MakeCopy,
                            )
                            .into_any_element(),
                            change_button(
                                "set-open-copies",
                                "Open folder",
                                pal,
                                on.clone(),
                                Change::OpenFolder(d.copies_dir.clone()),
                            )
                            .into_any_element(),
                        ],
                    )
                }
                "weekly_copy" => {
                    if let Some(said) = &d.weekly_said {
                        sentence = format!("{sentence} {said}");
                    }
                    if let Some(folder) = d.weekly_folder.as_ref().filter(|_| d.weekly_copy) {
                        let change = change_button(
                            "set-weekly-folder",
                            "Change\u{2026}",
                            pal,
                            on.clone(),
                            Change::PickCopyFolder,
                        );
                        let row = path_row(pal, folder, vec![change.into_any_element()]);
                        extra = Some(div().mt(theme::s12()).child(row).into_any_element());
                    }
                    choice(
                        "set-weekly",
                        pal,
                        &[("Off", false), ("Weekly", true)],
                        |v| v == d.weekly_copy,
                        on.clone(),
                        Change::WeeklyCopy,
                    )
                }
                "whats_new" => {
                    let all = crate::whats_new::WHATS_NEW;
                    let new = &all[..if d.earlier_versions { all.len() } else { 1 }];
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(theme::s16())
                        .children(new.iter().map(|(version, lines)| {
                            div()
                                .flex()
                                .flex_col()
                                .gap(theme::s4())
                                .child(
                                    div()
                                        .text_token(theme::SMALL_MEDIUM)
                                        .text_color(pal.text)
                                        .child(SharedString::from(*version)),
                                )
                                .children(lines.iter().map(|l| {
                                    div()
                                        .text_token(theme::SMALL)
                                        .text_color(pal.ink)
                                        .child(SharedString::from(*l))
                                }))
                        }))
                        .child(
                            div().flex().child(
                                change_button(
                                    "set-earlier-versions",
                                    if d.earlier_versions {
                                        "Only the newest"
                                    } else {
                                        "Earlier versions"
                                    },
                                    pal,
                                    on.clone(),
                                    Change::EarlierVersions(!d.earlier_versions),
                                )
                                .kind(crate::components::ButtonKind::Quiet)
                                .flush(true),
                            ),
                        )
                        .into_any_element()
                }
                "version" => {
                    let v = &d.version;
                    sentence = match &d.installed {
                        Some(day) => format!("Inline {v}, on this PC since {day}."),
                        None => format!("Inline {v}."),
                    };
                    div()
                        .child(change_button(
                            "set-copy-version",
                            "Copy",
                            pal,
                            on.clone(),
                            Change::CopyVersion,
                        ))
                        .into_any_element()
                }
                "program" => match &d.program_dir {
                    Some(dir) => path_row(
                        pal,
                        dir,
                        vec![
                            change_button(
                                "set-open-program",
                                "Open folder",
                                pal,
                                on.clone(),
                                Change::OpenFolder(dir.clone()),
                            )
                            .into_any_element(),
                        ],
                    ),
                    None => div().into_any_element(),
                },
                "updates" => {
                    // The version is said above it, under Version.
                    sentence = update_sentence(&d);
                    let mut buttons = Vec::new();
                    match &d.update {
                        _ if d.update_from == UpdateFrom::Off => {}
                        UpdateLine::Updating | UpdateLine::Downloading(_) => {}
                        UpdateLine::Ready(new) => {
                            let (label, change) = if d.portable {
                                ("Open the download page".into(), Change::OpenReleases)
                            } else {
                                (format!("Update to {new} and restart"), Change::UpdateNow)
                            };
                            buttons.push(
                                change_button("set-update-now", label, pal, on.clone(), change)
                                    .kind(crate::components::ButtonKind::Main)
                                    .into_any_element(),
                            );
                        }
                        _ => buttons.push(
                            change_button(
                                "set-check-updates",
                                if d.update == UpdateLine::Looking {
                                    "Looking…"
                                } else {
                                    "Check now"
                                },
                                pal,
                                on.clone(),
                                Change::CheckUpdates,
                            )
                            .into_any_element(),
                        ),
                    }
                    let folder = d.update_folder.as_ref();
                    let row = match folder.filter(|_| d.update_from == UpdateFrom::Folder) {
                        Some(folder) => {
                            buttons.push(
                                change_button(
                                    "set-change-updates",
                                    "Change…",
                                    pal,
                                    on.clone(),
                                    Change::PickUpdateFolder,
                                )
                                .kind(crate::components::ButtonKind::Quiet)
                                .into_any_element(),
                            );
                            Some(path_row(pal, folder, buttons))
                        }
                        None if buttons.is_empty() => None,
                        None => Some(div().flex().children(buttons).into_any_element()),
                    };
                    extra = row.map(|r| div().mt(theme::s12()).child(r).into_any_element());
                    let now = d.update_from;
                    choice(
                        "set-updates-from",
                        pal,
                        &UPDATES_FROM,
                        move |v| v == now,
                        on.clone(),
                        Change::UpdateFrom,
                    )
                }
                "tour" => div()
                    .child(change_button(
                        "set-show-tour",
                        "Show the tour again",
                        pal,
                        on.clone(),
                        Change::ShowTour,
                    ))
                    .into_any_element(),
                "themes_folder" => path_row(
                    pal,
                    &d.themes_dir,
                    vec![
                        change_button(
                            "set-open-themes",
                            "Open folder",
                            pal,
                            on.clone(),
                            Change::OpenFolder(d.themes_dir.clone()),
                        )
                        .into_any_element(),
                        change_button(
                            "set-make-theme",
                            "Make a theme",
                            pal,
                            on.clone(),
                            Change::MakeTheme,
                        )
                        .into_any_element(),
                    ],
                ),
                _ => div().into_any_element(),
            };
            // A setting named as its group (Plugins) needs only the group's name.
            let label = if info.label == info.group.label() {
                ""
            } else {
                info.label
            };
            col = col.child(setting(pal, label, &sentence, control, extra));
        }
        col
    }
}

/// What's said under Updates.
fn update_sentence(d: &SettingsViewData) -> String {
    let here = d.update_from.says();
    if d.update_from == UpdateFrom::Off {
        return here.to_string();
    }
    match &d.update {
        UpdateLine::Unknown | UpdateLine::Looking => here.to_string(),
        UpdateLine::UpToDate => format!("You have the newest version. {here}"),
        UpdateLine::Ready(new) if d.portable => format!(
            "Inline {new} is out. This copy is portable: get the new portable zip and unzip it over this folder."
        ),
        UpdateLine::Ready(new) => format!(
            "Inline {new} is ready. A copy of your vault is made first, then Inline restarts."
        ),
        UpdateLine::Downloading(Some(so_far)) => format!("Downloading, {so_far}%."),
        UpdateLine::Downloading(None) => "Downloading…".to_string(),
        UpdateLine::Updating => "Making a copy of your vault, then Inline restarts.".to_string(),
        UpdateLine::Problem(why) => why.clone(),
    }
}

/// Label (`body` medium), sentence (`small` `muted`), the control under them, and anything
/// that goes under the control.
fn setting(
    pal: Palette,
    label: &str,
    sentence: &str,
    control: AnyElement,
    extra: Option<AnyElement>,
) -> AnyElement {
    div()
        .w_full()
        .pt(theme::s16())
        .flex()
        .flex_col()
        .when(!label.is_empty(), |el| {
            el.child(
                div()
                    .text_token(theme::BODY_MEDIUM)
                    .text_color(pal.text)
                    .child(SharedString::from(label.to_string())),
            )
        })
        .when(!sentence.is_empty(), |el| {
            el.child(
                div()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(SharedString::from(sentence.to_string())),
            )
        })
        .child(div().w_full().mt(theme::s8()).flex().child(control))
        .children(extra)
        .into_any_element()
}

fn slot_of(setting: &str) -> Option<HotkeySlot> {
    HotkeySlot::ALL.into_iter().find(|s| s.setting() == setting)
}

fn window_keys(pal: Palette, window: &mut Window) -> AnyElement {
    let line = theme::hairline(window);
    let mut rows: Vec<AnyElement> = Vec::new();
    let mut part = |name: Option<&'static str>, keys: Vec<(&'static str, &'static str)>| {
        rows.extend(name.map(|n| {
            div()
                .pt(theme::s24())
                .pb(theme::s4())
                .text_token(theme::SMALL_STRONG)
                .text_color(pal.muted)
                .child(n)
                .into_any_element()
        }));
        rows.extend(keys.into_iter().enumerate().map(|(i, (what, key))| {
            div()
                .w_full()
                .py(theme::s8())
                .flex()
                .justify_between()
                .gap(theme::s16())
                .text_token(theme::SMALL_MEDIUM)
                .when(i > 0, |el| el.border_t(line).border_color(pal.line))
                .child(div().text_color(pal.text).child(what))
                .child(div().flex_none().text_color(pal.muted).child(key))
                .into_any_element()
        }));
    };
    part(
        None,
        crate::window_keys::WINDOW
            .iter()
            .map(|l| (l.words, l.shown))
            .collect(),
    );
    for (page, keys) in crate::window_keys::on_pages() {
        part(Some(page), keys);
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .children(rows)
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
    let id = c.slot.setting();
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
