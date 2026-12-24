//! Tier 1 tool screens: any live plugin's action for you, drawn from its
//! fields. Runs happen on a background thread; live actions and previews run a moment after
//! the last change.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, AppContext, Bounds, Context, Entity, IntoElement, ParentElement, PathPromptOptions,
    Pixels, Point, SharedString, Styled, Subscription, Window, div,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::{
    FieldKind, Plugin, PluginAction, PluginOutput, PluginState, ResultKind, RunPlugin, VideoPreview,
};

use super::{ActivePage, MainWindow};
use crate::components::inbox::InboxRow;
use crate::components::settings_page::PluginSetting;
use crate::components::{ToolMedia, ToolPage, ToolPart, ToolResult, empty_state};
use crate::theme::{self, TextStyled};

/// How long after the last change a live action or preview runs.
const SETTLE: Duration = Duration::from_millis(300);

#[derive(Default)]
pub(super) struct ToolsUi {
    /// Every plugin in the vault, read in the background.
    pub plugins: Vec<Plugin>,
    pub open: Option<String>,
    pub action: usize,
    values: HashMap<String, String>,
    inputs: HashMap<String, Entity<InputState>>,
    preview: Option<String>,
    result: Option<Result<PluginOutput, String>>,
    running: bool,
    generation: u64,
    /// Which opening of a tool's action this is, so a slow run can't answer on another one.
    opening: u64,
    /// The media video and its preview, once read.
    video: Option<(String, Option<Result<VideoPreview, String>>)>,
    strip: Rc<Cell<Option<Bounds<Pixels>>>>,
    dragging: Option<Edge>,
    /// The waiting plugin whose plugin.md shows in the inbox, and that text.
    pub inside: Option<(String, String)>,
    /// Knock's inbox line while requests wait, read from its plugin each frame.
    pub knock_waiting: Option<String>,
    _subs: Vec<Subscription>,
}

#[derive(Clone, Copy, PartialEq)]
enum Edge {
    From,
    To,
}

const IMAGE_EXTS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

fn ext_of(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

/// `75.5` as `1:15`.
fn clock(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

impl ToolsUi {
    /// Live Tier 1 plugins with something for you to use, by name.
    pub fn tools(&self) -> Vec<&Plugin> {
        let mut out: Vec<&Plugin> = self
            .plugins
            .iter()
            .filter(|p| {
                p.tier == 1
                    && p.state == PluginState::Live
                    && p.problems.is_empty()
                    && p.actions.iter().any(|a| a.for_you())
            })
            .collect();
        out.sort_by_key(|p| p.name.to_lowercase());
        out
    }

    /// Tier 1 plugins in the inbox: new, or kept but changed since.
    pub fn waiting(&self) -> Vec<&Plugin> {
        self.plugins
            .iter()
            .filter(|p| {
                p.tier == 1 && matches!(p.state, PluginState::Waiting | PluginState::Changed)
            })
            .collect()
    }

    fn plugin(&self) -> Option<&Plugin> {
        let id = self.open.as_deref()?;
        self.plugins.iter().find(|p| p.id == id)
    }

    fn actions(&self) -> Vec<&PluginAction> {
        self.plugin()
            .map(|p| p.actions.iter().filter(|a| a.for_you()).collect())
            .unwrap_or_default()
    }

    fn current(&self) -> Option<PluginAction> {
        self.actions().get(self.action).map(|a| (*a).clone())
    }

    /// The field shown first and big, if any.
    fn media_field(a: &PluginAction) -> Option<&inline_core::PluginField> {
        a.fields
            .iter()
            .find(|f| f.kind == FieldKind::Colour)
            .or_else(|| a.fields.iter().find(|f| f.kind == FieldKind::File))
            .or_else(|| a.fields.iter().find(|f| f.kind == FieldKind::LongText))
            .or_else(|| {
                // One thing to type is what the tool is about.
                let mut typed = a.fields.iter().filter(|f| f.kind == FieldKind::Text);
                typed
                    .next()
                    .filter(|_| typed.next().is_none() && a.sentence.is_none())
            })
    }

    /// Whether every field the action needs has a value.
    fn ready(&self, a: &PluginAction) -> bool {
        a.fields.iter().all(|f| {
            f.optional
                || f.default.is_some()
                || self.values.get(&f.id).is_some_and(|v| !v.trim().is_empty())
        })
    }

    fn request(&self, a: &PluginAction, preview: bool) -> Option<RunPlugin> {
        Some(RunPlugin {
            plugin: self.open.clone()?,
            action: a.id.clone(),
            fields: self
                .values
                .iter()
                .filter(|(_, v)| !v.trim().is_empty())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            by_agent: false,
            preview,
        })
    }
}

impl MainWindow {
    /// Reads the vault's plugins on a background thread.
    pub(super) fn refresh_tools(&mut self, cx: &mut Context<Self>) {
        let vault = self.vault.clone();
        let task = cx.background_spawn(async move { vault.plugins() });
        cx.spawn(async move |this, cx| {
            let plugins = task.await;
            let _ = this.update(cx, |view, cx| {
                // What "Look inside" shows must be what Keep keeps.
                if let Some((id, _)) = &view.tools.inside {
                    let hash =
                        |list: &[Plugin]| list.iter().find(|p| &p.id == id).map(|p| p.hash.clone());
                    if hash(&view.tools.plugins) != hash(&plugins) {
                        view.tools.inside = None;
                    }
                }
                view.tools.plugins = plugins;
                // A tool that stopped being live closes.
                if view.tools.open.is_some()
                    && view
                        .tools
                        .plugin()
                        .is_none_or(|p| p.state != PluginState::Live)
                {
                    view.tools.open = None;
                    if view.active_page == ActivePage::Tool {
                        view.go_home(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn open_tool(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.active_page = ActivePage::Tool;
        self.search_open = false;
        if self.tools.open.as_deref() != Some(id) {
            self.tools.open = Some(id.to_string());
            self.tools.action = 0;
            self.setup_tool_action(window, cx);
        }
        self.scroll_handle.set_offset(gpui::Point::default());
        cx.notify();
    }

    fn setup_tool_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = &mut self.tools;
        t.opening += 1;
        t.generation += 1;
        t.values.clear();
        t.inputs.clear();
        t._subs.clear();
        t.preview = None;
        t.result = None;
        t.running = false;
        t.video = None;
        t.dragging = None;
        let Some(a) = t.current() else { return };
        for f in &a.fields {
            if let Some(d) = &f.default {
                self.tools.values.insert(f.id.clone(), d.clone());
            } else if !f.optional {
                // The screen shows one of these as picked, so it has to be the value too.
                let shown = match f.kind {
                    FieldKind::Choice => f.options.first().cloned(),
                    FieldKind::Toggle => Some("false".to_string()),
                    _ => None,
                };
                if let Some(v) = shown {
                    self.tools.values.insert(f.id.clone(), v);
                }
            }
            let typed = matches!(
                f.kind,
                FieldKind::Text | FieldKind::Number | FieldKind::LongText | FieldKind::Colour
            );
            if !typed {
                continue;
            }
            let default = f.default.clone().unwrap_or_default();
            let long = f.kind == FieldKind::LongText;
            let large = Self::is_line(&a, f);
            let help = if large {
                // The help goes under it, where a long one fits.
                let example = self.tools.plugin().and_then(|p| p.example.clone());
                example.map(|(from, _)| from).unwrap_or_default()
            } else {
                f.help.clone().unwrap_or_default()
            };
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .multi_line(long)
                    .placeholder(help)
                    .default_value(default)
            });
            let id = f.id.clone();
            let sub = cx.subscribe_in(&input, window, move |this, input, ev, _, cx| match ev {
                InputEvent::Change => {
                    let v = input.read(cx).value().to_string();
                    this.tools.values.insert(id.clone(), v);
                    this.settle_tool(cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } if large => this.run_tool(cx),
                _ => {}
            });
            self.tools.inputs.insert(f.id.clone(), input);
            self.tools._subs.push(sub);
        }
        self.settle_tool(cx);
    }

    /// A one-line field shown large, as what the tool is about.
    fn is_line(a: &PluginAction, f: &inline_core::PluginField) -> bool {
        f.kind == FieldKind::Text && ToolsUi::media_field(a).is_some_and(|m| m.id == f.id)
    }

    pub(super) fn select_tool_action(
        &mut self,
        i: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tools.action != i {
            // Keep the file the person already chose.
            let media = self
                .tools
                .current()
                .and_then(|a| {
                    ToolsUi::media_field(&a)
                        .filter(|f| f.kind == FieldKind::File)
                        .map(|f| f.id.clone())
                })
                .and_then(|id| self.tools.values.get(&id).cloned());
            self.tools.action = i;
            self.setup_tool_action(window, cx);
            if let (Some(v), Some(a)) = (media, self.tools.current())
                && let Some(f) = a.fields.iter().find(|f| f.kind == FieldKind::File)
            {
                let id = f.id.clone();
                self.set_tool_file(&id, v, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn set_tool_choice(&mut self, id: &str, index: usize, cx: &mut Context<Self>) {
        let Some(a) = self.tools.current() else {
            return;
        };
        let Some(f) = a.fields.iter().find(|f| f.id == id) else {
            return;
        };
        let v = match f.kind {
            FieldKind::Toggle => if index == 1 { "true" } else { "false" }.to_string(),
            _ => match f.options.get(index) {
                Some(o) => o.clone(),
                None => return,
            },
        };
        self.tools.values.insert(id.to_string(), v);
        self.settle_tool(cx);
        cx.notify();
    }

    pub(super) fn choose_tool_file(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.file_picker_allowed {
            return;
        }
        let Some(a) = self.tools.current() else {
            return;
        };
        let field = if id.is_empty() {
            ToolsUi::media_field(&a).map(|f| f.id.clone())
        } else {
            Some(id.to_string())
        };
        let Some(field) = field else { return };
        let reply = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = reply.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                view.set_tool_file(&field, path.to_string_lossy().into_owned(), cx);
            });
        })
        .detach();
    }

    /// A file dropped on a tool screen goes into its first file field.
    pub(super) fn drop_tool_file(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        let Some(a) = self.tools.current() else {
            return false;
        };
        let Some(f) = a.fields.iter().find(|f| f.kind == FieldKind::File) else {
            return false;
        };
        let id = f.id.clone();
        self.set_tool_file(&id, path.to_string_lossy().into_owned(), cx);
        true
    }

    fn set_tool_file(&mut self, id: &str, path: String, cx: &mut Context<Self>) {
        self.tools.values.insert(id.to_string(), path.clone());
        self.tools.result = None;
        // A range over this file needs the video's frames.
        let ranged = self.tools.current().is_some_and(|a| {
            a.fields
                .iter()
                .any(|f| f.kind == FieldKind::Range && f.of.as_deref() == Some(id))
        });
        if ranged {
            self.tools.video = Some((path.clone(), None));
            let video = PathBuf::from(&path);
            let task = cx.background_spawn(async move {
                inline_core::video_preview(&video).map_err(|e| e.to_string())
            });
            cx.spawn(async move |this, cx| {
                let preview = task.await;
                let _ = this.update(cx, |view, cx| {
                    if let Some((p, slot)) = view.tools.video.as_mut()
                        && *p == path
                    {
                        *slot = Some(preview);
                        view.fit_range(cx);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        self.settle_tool(cx);
        cx.notify();
    }

    /// Runs the preview, or a live action, a moment after the last change.
    fn settle_tool(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.tools.current() else {
            return;
        };
        if a.preview.is_empty() && !a.live {
            return;
        }
        self.tools.generation += 1;
        let generation = self.tools.generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |view, cx| {
                if view.tools.generation != generation {
                    return;
                }
                let Some(a) = view.tools.current() else {
                    return;
                };
                if !view.tools.ready(&a) {
                    view.tools.preview = None;
                    if a.live {
                        view.tools.result = None;
                    }
                    cx.notify();
                    return;
                }
                if !a.preview.is_empty() {
                    view.start_tool_run(true, cx);
                }
                if a.live {
                    view.start_tool_run(false, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn run_tool(&mut self, cx: &mut Context<Self>) {
        if !self.tools.running {
            self.start_tool_run(false, cx);
        }
    }

    fn start_tool_run(&mut self, preview: bool, cx: &mut Context<Self>) {
        let Some(a) = self.tools.current() else {
            return;
        };
        let Some(req) = self.tools.request(&a, preview) else {
            return;
        };
        if !preview && !a.live {
            self.tools.running = true;
        }
        let generation = self.tools.generation;
        let opening = self.tools.opening;
        let vault = self.vault.clone();
        let task =
            cx.background_spawn(async move { vault.run_plugin(req).map_err(|e| e.to_string()) });
        cx.spawn(async move |this, cx| {
            let out = task.await;
            let _ = this.update(cx, |view, cx| {
                if view.tools.opening != opening {
                    return;
                }
                if preview {
                    // A late preview for values since changed is dropped.
                    if view.tools.generation == generation {
                        view.tools.preview = out
                            .ok()
                            .and_then(|o| o.text.lines().next().map(|l| l.trim().to_string()));
                    }
                } else {
                    view.tools.running = false;
                    if !a.live || view.tools.generation == generation {
                        view.tools.result = Some(out);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn strip_down(&mut self, at: &Point<Pixels>, cx: &mut Context<Self>) {
        let Some((from, to)) = self.tool_range() else {
            return;
        };
        let Some(frac) = self.strip_fraction(at) else {
            return;
        };
        // The nearer edge moves.
        let edge = if (frac - from).abs() <= (frac - to).abs() {
            Edge::From
        } else {
            Edge::To
        };
        self.tools.dragging = Some(edge);
        self.move_edge(edge, frac, cx);
    }

    pub(super) fn strip_move(&mut self, at: &Point<Pixels>, cx: &mut Context<Self>) {
        if let (Some(edge), Some(frac)) = (self.tools.dragging, self.strip_fraction(at)) {
            self.move_edge(edge, frac, cx);
        }
    }

    pub(super) fn strip_up(&mut self) {
        self.tools.dragging = None;
    }

    fn strip_fraction(&self, at: &Point<Pixels>) -> Option<f32> {
        let b = self.tools.strip.get()?;
        let w: f32 = b.size.width.into();
        if w <= 0.0 {
            return None;
        }
        let x: f32 = (at.x - b.origin.x).into();
        Some((x / w).clamp(0.0, 1.0))
    }

    fn video_seconds(&self) -> Option<f64> {
        match &self.tools.video {
            Some((_, Some(Ok(p)))) => Some(p.seconds),
            _ => None,
        }
    }

    fn range_field(&self) -> Option<String> {
        let a = self.tools.current()?;
        a.fields
            .iter()
            .find(|f| f.kind == FieldKind::Range)
            .map(|f| f.id.clone())
    }

    /// The kept part as fractions of the video.
    fn tool_range(&self) -> Option<(f32, f32)> {
        let secs = self.video_seconds()?;
        let id = self.range_field()?;
        let (a, b) = self
            .tools
            .values
            .get(&id)
            .and_then(|v| inline_core::parse_range(v))
            .unwrap_or((0.0, secs.min(5.0)));
        Some(((a / secs).min(1.0) as f32, (b / secs).min(1.0) as f32))
    }

    /// Once the video's length is known, the part kept fits inside it and is what runs.
    fn fit_range(&mut self, cx: &mut Context<Self>) {
        let (Some(secs), Some(id)) = (self.video_seconds(), self.range_field()) else {
            return;
        };
        let (a, b) = self
            .tools
            .values
            .get(&id)
            .and_then(|v| inline_core::parse_range(v))
            .unwrap_or((0.0, 5.0));
        let b = b.min(secs);
        let a = if a < b { a } else { 0.0 };
        let fitted = format!("{a:.1}-{b:.1}");
        if inline_core::parse_range(&fitted).is_some() {
            self.tools.values.insert(id, fitted);
            self.settle_tool(cx);
        }
    }

    fn move_edge(&mut self, edge: Edge, frac: f32, cx: &mut Context<Self>) {
        let (Some(secs), Some(id), Some((from, to))) =
            (self.video_seconds(), self.range_field(), self.tool_range())
        else {
            return;
        };
        let step = 0.1_f64;
        let mut a = from as f64 * secs;
        let mut b = to as f64 * secs;
        let t = (frac as f64 * secs / step).round() * step;
        match edge {
            Edge::From => a = t.min(b - step).max(0.0),
            Edge::To => b = t.max(a + step).min(secs),
        }
        self.tools.values.insert(id, format!("{:.1}-{:.1}", a, b));
        self.settle_tool(cx);
        cx.notify();
    }

    pub(super) fn copy_tool_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.clipboard_allowed {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_string()));
        }
        self.push_toast(format!("Copied {text}."), None, None, cx);
    }

    pub(super) fn reveal_tool_file(&mut self, path: &Path, cx: &mut Context<Self>) {
        let folder = path.parent().unwrap_or(path);
        if let Err(e) = crate::platform::reveal_in_explorer(folder) {
            self.push_toast(e, None, None, cx);
        }
    }

    pub(super) fn render_tool(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.theme_mode.palette();
        let Some(a) = self.tools.current() else {
            return empty_state("This plugin isn't there any more.", pal);
        };
        let t = &self.tools;
        let media_id = ToolsUi::media_field(&a).map(|f| f.id.clone());
        let media_value = media_id.as_ref().and_then(|id| t.values.get(id)).cloned();
        let media = match ToolsUi::media_field(&a) {
            None => ToolMedia::None,
            Some(f) if f.kind == FieldKind::Colour => match t.inputs.get(&f.id) {
                Some(input) => ToolMedia::Colour {
                    input: input.clone(),
                },
                None => ToolMedia::None,
            },
            Some(f) if f.kind == FieldKind::LongText => match t.inputs.get(&f.id) {
                Some(input) => ToolMedia::LongText {
                    label: f.label.clone(),
                    input: input.clone(),
                },
                None => ToolMedia::None,
            },
            Some(f) if f.kind == FieldKind::Text => match t.inputs.get(&f.id) {
                Some(input) => ToolMedia::Line {
                    label: f.label.clone(),
                    help: f.help.clone().unwrap_or_default(),
                    input: input.clone(),
                },
                None => ToolMedia::None,
            },
            Some(f) => match &media_value {
                None => ToolMedia::Empty {
                    what: f.label.to_lowercase(),
                },
                Some(v) if IMAGE_EXTS.contains(&ext_of(v).as_str()) => {
                    ToolMedia::Picture(PathBuf::from(v))
                }
                Some(v) => match (&t.video, self.tool_range()) {
                    (Some((_, Some(Ok(p)))), Some((from, to))) => ToolMedia::Video {
                        frames: p.frames.clone(),
                        from,
                        to,
                        strip: t.strip.clone(),
                    },
                    (Some((_, Some(Err(e)))), _) => ToolMedia::Named {
                        name: file_name(v),
                        note: Some(e.clone()),
                    },
                    (Some((_, None)), _) => ToolMedia::Named {
                        name: file_name(v),
                        note: Some("Reading the video…".into()),
                    },
                    _ => ToolMedia::Named {
                        name: file_name(v),
                        note: None,
                    },
                },
            },
        };
        let file_line = media_value
            .as_deref()
            .filter(|_| ToolsUi::media_field(&a).is_some_and(|f| f.kind == FieldKind::File))
            .map(|v| match self.video_seconds() {
                Some(s) => format!("{}, {}", file_name(v), clock(s)),
                None => file_name(v),
            });

        // One part for a field.
        let part = |f: &inline_core::PluginField| -> ToolPart {
            let value = t.values.get(&f.id).cloned().unwrap_or_default();
            match f.kind {
                FieldKind::Choice => ToolPart::Choice {
                    id: f.id.clone(),
                    selected: f.options.iter().position(|o| *o == value).unwrap_or(0),
                    options: f.options.clone(),
                },
                FieldKind::Toggle => ToolPart::Choice {
                    id: f.id.clone(),
                    options: vec!["Off".into(), "On".into()],
                    selected: usize::from(value == "true"),
                },
                FieldKind::Range => match inline_core::parse_range(&value) {
                    Some((x, y)) => ToolPart::Range(format!(
                        "{} to {} · {}",
                        clock(x),
                        clock(y),
                        if y - x < 10.0 {
                            format!("{:.1} s", y - x).replace(".0 s", " s")
                        } else {
                            format!("{} s", (y - x).round())
                        }
                    )),
                    None => ToolPart::Range(value),
                },
                FieldKind::File | FieldKind::Folder => ToolPart::File {
                    id: f.id.clone(),
                    name: (!value.is_empty()).then(|| file_name(&value)),
                },
                _ => match t.inputs.get(&f.id) {
                    Some(input) => ToolPart::Input {
                        label: f.label.clone(),
                        input: input.clone(),
                    },
                    None => ToolPart::Words(value),
                },
            }
        };
        let is_media = |f: &inline_core::PluginField| Some(&f.id) == media_id.as_ref();
        let mut parts = Vec::new();
        let mut used: Vec<String> = Vec::new();
        if let Some(sentence) = &a.sentence {
            let mut rest = sentence.as_str();
            while let Some(open) = rest.find('{') {
                let (before, after) = rest.split_at(open);
                if !before.trim().is_empty() {
                    parts.push(ToolPart::Words(before.trim().to_string()));
                }
                let Some(close) = after.find('}') else { break };
                let name = after[1..close].trim();
                if let Some(f) = a.fields.iter().find(|f| f.id == name) {
                    parts.push(part(f));
                    used.push(f.id.clone());
                }
                rest = &after[close + 1..];
            }
            if !rest.trim().is_empty() {
                parts.push(ToolPart::Words(rest.trim().to_string()));
            }
        }
        for f in &a.fields {
            if is_media(f) || used.contains(&f.id) {
                continue;
            }
            // A range over the media video is set on the strip and shown in the sentence.
            if f.kind == FieldKind::Range && a.sentence.is_none() {
                parts.push(part(f));
                continue;
            }
            parts.push(part(f));
        }

        let result = match &t.result {
            None => ToolResult::None,
            Some(Err(e)) => ToolResult::Error(e.clone()),
            Some(Ok(o)) => match (o.result, &o.file) {
                (ResultKind::Image, Some(p)) => ToolResult::Picture {
                    path: p.clone(),
                    said: o.text.clone(),
                },
                (ResultKind::File | ResultKind::Saved, Some(p)) => ToolResult::File {
                    path: p.clone(),
                    said: if o.text.is_empty() {
                        format!("Saved {}.", file_name(&p.to_string_lossy()))
                    } else {
                        o.text.clone()
                    },
                },
                _ => ToolResult::Text(o.text.clone()),
            },
        };
        let labels: Vec<String> = t.actions().iter().map(|a| a.label.clone()).collect();
        ToolPage::new(pal, media, parts)
            .actions(labels, t.action)
            .file_line(file_line)
            .sentence(a.sentence.is_some())
            .preview(t.preview.clone())
            .button((!a.live).then(|| a.label.clone()), t.running)
            .result(result)
            .on_action(
                cx.listener(|this, i: &usize, window, cx| this.select_tool_action(*i, window, cx)),
            )
            .on_choice(
                cx.listener(|this, c: &(String, usize), _, cx| this.set_tool_choice(&c.0, c.1, cx)),
            )
            .on_choose(
                cx.listener(|this, id: &str, window, cx| this.choose_tool_file(id, window, cx)),
            )
            .on_run(cx.listener(|this, _, _, cx| this.run_tool(cx)))
            .on_copy(cx.listener(|this, text: &str, _, cx| this.copy_tool_text(text, cx)))
            .on_reveal(cx.listener(|this, path: &PathBuf, _, cx| this.reveal_tool_file(path, cx)))
            .on_strip_down(cx.listener(|this, at: &Point<Pixels>, _, cx| this.strip_down(at, cx)))
            .into_any_element()
    }
}

/// "Runs powershell.exe and ffmpeg.exe."
fn runs_sentence(p: &Plugin) -> Option<String> {
    let progs = p.programs();
    match progs.len() {
        0 => None,
        1 => Some(format!("Runs {}.", progs[0])),
        n => Some(format!(
            "Runs {} and {}.",
            progs[..n - 1].join(", "),
            progs[n - 1]
        )),
    }
}

impl MainWindow {
    /// Settings › Plugins: Tier 2 plugins built into Inline, then every Tier 1 plugin
    /// someone has decided on or that waits for you.
    pub(super) fn plugin_settings(&self) -> Vec<PluginSetting> {
        let mut out = Vec::new();
        for info in crate::tier2::registrations().iter().map(|r| r.info) {
            let on = !self.settings.plugins_off.iter().any(|o| o == info.id);
            let (extra, action) = if info.id == crate::first_party::knock_tab::ID {
                match inline_core::knock_exe(self.settings.knock_exe.as_deref()) {
                    Some(p) => (
                        format!(" Knock is at {}.", p.display()),
                        "Choose knock.exe…",
                    ),
                    None => (
                        " Inline can't find knock.exe yet.".to_string(),
                        "Choose knock.exe…",
                    ),
                }
            } else {
                (" Built into Inline.".to_string(), "")
            };
            out.push(PluginSetting {
                id: info.id.to_string(),
                name: info.name.to_string(),
                sentence: format!("{}{extra}", info.about),
                on: Some(on),
                action: (!action.is_empty() && self.file_picker_allowed)
                    .then(|| action.to_string()),
            });
        }
        let mut tier1: Vec<&Plugin> = self
            .tools
            .plugins
            .iter()
            .filter(|p| p.tier == 1 && p.state != PluginState::Discarded)
            .collect();
        tier1.sort_by_key(|p| p.name.to_lowercase());
        for p in tier1 {
            let runs = runs_sentence(p)
                .map(|r| format!(" {r}"))
                .unwrap_or_default();
            let (on, state) = match p.state {
                PluginState::Live => (Some(true), String::new()),
                PluginState::Off => (Some(false), String::new()),
                PluginState::Changed => (
                    None,
                    " Off since its files changed: accept it again in the inbox.".to_string(),
                ),
                _ => (None, " Waiting in the inbox.".to_string()),
            };
            out.push(PluginSetting {
                id: p.id.clone(),
                name: p.name.clone(),
                sentence: format!("{}{runs}{state}", p.about.trim()),
                on,
                action: None,
            });
        }
        out
    }

    /// Each running plugin's live control, contained like its page.
    pub(super) fn live_controls(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.tier2
            .iter()
            .filter(|r| !self.settings.plugins_off.iter().any(|o| o == r.info().id))
            .filter_map(|r| r.live(window, cx).ok().flatten())
            .collect()
    }

    /// Whether voice memos are on, so a note's add box offers Record.
    pub(super) fn voice_on(&self) -> bool {
        let id = crate::first_party::voice::ID;
        self.tier2.iter().any(|r| r.info().id == id)
            && !self.settings.plugins_off.iter().any(|o| o == id)
    }

    /// Settings › Plugins: where knock.exe is.
    pub(super) fn plugin_action(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if id != crate::first_party::knock_tab::ID || !self.file_picker_allowed {
            return;
        }
        let reply = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use this knock.exe".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = reply.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                view.settings.knock_exe = Some(path.to_string_lossy().into_owned());
                view.persist_settings();
                let off = view
                    .settings
                    .plugins_off
                    .iter()
                    .any(|o| o == crate::first_party::knock_tab::ID);
                if !off {
                    cx.set_global(crate::first_party::knock_tab::KnockPath(
                        inline_core::knock_exe(view.settings.knock_exe.as_deref()),
                    ));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The inbox line while Knock has requests waiting.
    pub(super) fn knock_inbox_row(&self, cx: &mut Context<Self>) -> Option<InboxRow> {
        let line = self.tools.knock_waiting.clone()?;
        Some(InboxRow {
            said: None,
            stance: None,
            label: "Knock's bar".into(),
            text: line,
            buttons: vec![(
                "Answer in Knock's bar".into(),
                Box::new(cx.listener(|this, _, _, cx| {
                    this.inbox_open = false;
                    this.open_knock(cx);
                    cx.notify();
                })),
            )],
            extra: None,
        })
    }

    /// Opens Knock's tray, off the UI thread.
    pub(super) fn open_knock(&mut self, cx: &mut Context<Self>) {
        let Some(exe) = cx
            .try_global::<crate::first_party::knock_tab::KnockPath>()
            .and_then(|p| p.0.clone())
        else {
            return;
        };
        let task = cx.background_spawn(async move { inline_core::knock_open(&exe) });
        cx.spawn(async move |this, cx| {
            if let Err(e) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.push_toast(e.to_string(), None, None, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// What stops with a plugin that's turned off, by the person or after a crash: a memo
    /// being recorded is saved, so the microphone is never left on with no Stop, and Knock
    /// isn't asked any more.
    pub(super) fn stop_plugin_work(&mut self, id: &str, cx: &mut Context<Self>) {
        if id == crate::first_party::voice::ID {
            let cache = self.vault.plugin_cache_dir(id);
            crate::first_party::voice::stop(self.vault.clone(), cache, cx);
        } else if id == crate::first_party::recorder::ID {
            crate::first_party::recorder::turned_off(cx);
        } else if id == crate::first_party::ghost::ID {
            crate::first_party::ghost::put_away(cx);
        } else if id == crate::first_party::knock_tab::ID {
            cx.set_global(crate::first_party::knock_tab::KnockPath(None));
            cx.set_global(crate::first_party::knock_tab::KnockWaiting(None));
            cx.set_global(crate::first_party::knock_tab::KnockLive::default());
        }
    }

    pub(super) fn set_plugin_on(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        let tier2 = crate::tier2::registrations()
            .iter()
            .any(|r| r.info.id == id);
        if tier2 {
            self.settings.plugins_off.retain(|o| o != id);
            if !on {
                self.settings.plugins_off.push(id.to_string());
                self.stop_plugin_work(id, cx);
                if self.active_page == ActivePage::Plugin(id.to_string()) {
                    self.go_home(cx);
                }
            }
            crate::first_party::clipboard_view::set_keeping(self.settings.keeps_copied());
            if on && id == crate::first_party::knock_tab::ID {
                cx.set_global(crate::first_party::knock_tab::KnockPath(
                    inline_core::knock_exe(self.settings.knock_exe.as_deref()),
                ));
            }
            self.persist_settings();
            // Its key is free for other apps while it's off.
            use crate::first_party::{colours, ghost, recorder};
            if [recorder::ID, colours::ID, ghost::ID].contains(&id) {
                self.resume_hotkeys();
            }
            // One that crashed stays stopped until Inline starts again.
            let running = self.tier2.iter().any(|r| r.info().id == id)
                && inline_ui::plugin::why_stopped(id).is_none();
            if on && !running {
                self.push_toast(
                    "It starts the next time Inline opens.".to_string(),
                    None,
                    None,
                    cx,
                );
            }
            cx.notify();
            return;
        }
        match self.vault.set_plugin_on(id, on) {
            Ok(_) => {
                if !on && self.tools.open.as_deref() == Some(id) {
                    self.tools.open = None;
                }
                self.refresh_tools(cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
        cx.notify();
    }

    /// Tier 1 plugins waiting for you: new ones, and kept ones whose files changed.
    pub(super) fn plugin_inbox_rows(&self, cx: &mut Context<Self>) -> Vec<InboxRow> {
        let pal = self.theme_mode.palette();
        let mut rows = Vec::new();
        for p in self.tools.waiting() {
            let changed = p.state == PluginState::Changed;
            let id = p.id.clone();
            let keep = id.clone();
            let seen = p.hash.clone();
            let file = p.dir.join(inline_core::PLUGIN_FILE);
            let inside = self
                .tools
                .inside
                .as_ref()
                .filter(|(i, _)| *i == id)
                .map(|(_, text)| text.clone());
            let look = id.clone();
            let discard = id.clone();
            let mut buttons: Vec<(String, crate::components::ClickHandler)> = Vec::new();
            if p.problems.is_empty() {
                buttons.push((
                    if changed { "Accept again" } else { "Accept" }.into(),
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.decide_plugin(&keep, Some(&seen), cx)
                    })),
                ));
            }
            buttons.push((
                if inside.is_some() {
                    "Hide"
                } else {
                    "Look inside"
                }
                .into(),
                Box::new(cx.listener(move |this, _, _, cx| {
                    let shown = this.tools.inside.as_ref().is_some_and(|(i, _)| *i == look);
                    this.tools.inside = (!shown).then(|| {
                        let text = std::fs::read_to_string(&file)
                            .unwrap_or_else(|e| format!("Couldn't read plugin.md: {e}"));
                        (look.clone(), text)
                    });
                    cx.notify();
                })),
            ));
            buttons.push((
                "Decline".into(),
                Box::new(cx.listener(move |this, _, _, cx| this.decide_plugin(&discard, None, cx))),
            ));
            let mut lines: Vec<String> = Vec::new();
            if let Some(r) = runs_sentence(p) {
                lines.push(format!("{} in its own folder.", r.trim_end_matches('.')));
            }
            for problem in &p.problems {
                lines.push(problem.clone());
            }
            let mut extra = div().flex().flex_col().gap(theme::s4());
            if !lines.is_empty() {
                extra = extra.child(
                    div()
                        .text_token(theme::SMALL)
                        .text_color(if p.problems.is_empty() {
                            pal.muted
                        } else {
                            pal.danger
                        })
                        .child(SharedString::from(lines.join(" "))),
                );
            }
            if let Some(text) = inside {
                extra = extra.child(crate::components::saved::saved_text(text, pal));
            }
            rows.push(InboxRow {
                said: None,
                stance: None,
                label: if changed {
                    format!("{} changed since you kept it", p.name)
                } else {
                    "Plugin".to_string()
                },
                text: if changed {
                    "Its files changed on disk. It's off until you keep it again.".to_string()
                } else {
                    format!("{}: {}", p.name, p.about.trim())
                },
                buttons,
                extra: Some(extra.into_any_element()),
            });
        }
        rows
    }

    /// Keeps a plugin whose files are still the ones listed (`seen`), or discards it.
    fn decide_plugin(&mut self, id: &str, seen: Option<&str>, cx: &mut Context<Self>) {
        let result = match seen {
            Some(hash) => self.vault.keep_plugin_seen(id, hash),
            None => self.vault.discard_plugin(id),
        };
        match result {
            Ok(p) => {
                self.tools.inside = None;
                let said = if seen.is_some() {
                    format!("Kept {}. It's in the Plugins menu.", p.name)
                } else {
                    format!("Declined {}.", p.name)
                };
                self.push_toast(said, None, None, cx);
                self.refresh_tools(cx);
            }
            Err(e) => {
                self.push_toast(e.to_string(), None, None, cx);
                self.refresh_tools(cx);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks_and_names() {
        assert_eq!(clock(75.4), "1:15");
        assert_eq!(clock(4.0), "0:04");
        assert_eq!(file_name(r"C:\a\clip.mp4"), "clip.mp4");
        assert_eq!(ext_of("x.PNG"), "png");
    }

    #[test]
    fn a_colour_field_leads_the_screen() {
        let dir = std::env::temp_dir().join(format!("inline-tools-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("plugins/c")).expect("dirs");
        std::fs::write(
            dir.join("plugins/c/plugin.md"),
            "---\nname: C\nabout: Colours.\nactions:\n  - id: show\n    label: Show\n    live: true\n    fields:\n      - id: colour\n        type: colour\n    run: [powershell.exe, -Command, \"Write-Output {colour}\"]\n---\n",
        )
        .expect("write");
        let vault = inline_core::Vault::open(&dir).expect("vault");
        let plugins = vault.plugins();
        let p = plugins.iter().find(|p| p.id == "c").expect("plugin");
        assert!(p.problems.is_empty(), "{:?}", p.problems);
        let a = &p.actions[0];
        let media = ToolsUi::media_field(a).expect("media");
        assert_eq!(media.kind, FieldKind::Colour);
        assert_eq!(runs_sentence(p).as_deref(), Some("Runs powershell.exe."));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
