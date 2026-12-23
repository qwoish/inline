//! Snip & mark up: arrow, circle, box, line, text and highlight over a
//! picture, red to start, with undo. Copy it, or save it as a version, into a note, as a
//! saved thing or as a dislike. Every version is a new file beside the original, which is
//! never touched; the marks are kept so any version opens again.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, Bounds, ClipboardItem, Context, Entity, Image, ImageFormat,
    IntoElement, ParentElement, PathPromptOptions, Pixels, SharedString, Styled, Window, div,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::{
    ImageInput, MARK_COLOURS, Mark, MarkKind, MarkupVersion, NewSaved, Vault, image_size,
};
use inline_ui::plugin::{Plugin, PluginContext, PluginInfo, listener};

use super::{allowed, take_picture};
use crate::components::markup_stage::MarkupStage;
use crate::components::markup_tools::{
    MarkupToolbar, SaveChoice, VersionThumb, Versions, mark_text_field, row_field,
};
use crate::components::{Button, ButtonKind, Segmented, empty_state};
use crate::theme;

pub const ID: &str = "snip";

const TOOLS: [MarkKind; 6] = [
    MarkKind::Arrow,
    MarkKind::Circle,
    MarkKind::Box,
    MarkKind::Line,
    MarkKind::Text,
    MarkKind::Highlight,
];

pub fn tool_label(k: MarkKind) -> &'static str {
    match k {
        MarkKind::Arrow => "Arrow",
        MarkKind::Circle => "Circle",
        MarkKind::Box => "Box",
        MarkKind::Line => "Line",
        MarkKind::Text => "Text",
        MarkKind::Highlight => "Highlight",
    }
}

struct Picture {
    rel: String,
    path: PathBuf,
    size: (u32, u32),
}

enum Saving {
    Note(Vec<(String, String)>),
    Dislike {
        profiles: Vec<(String, String)>,
        choice: usize,
        input: Entity<InputState>,
    },
}

pub struct MarkupPlugin {
    vault: Option<Vault>,
    picture: Option<Picture>,
    tool: usize,
    colour: usize,
    marks: Vec<Mark>,
    /// The marks before each change, and those Undo took back.
    before: Vec<Vec<Mark>>,
    after: Vec<Vec<Mark>>,
    draft: Option<Mark>,
    versions: Vec<MarkupVersion>,
    /// The version whose marks are open; `None` is the original.
    viewing: Option<usize>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    menu_open: bool,
    saving: Option<Saving>,
    text: Option<((f32, f32), Entity<InputState>)>,
    said: Option<String>,
    error: Option<String>,
    busy: bool,
}

impl Plugin for MarkupPlugin {
    fn info() -> PluginInfo {
        PluginInfo {
            id: ID,
            name: "Snip & mark up",
            about: "Draw on a snip or a copied picture; the original stays as it is.",
        }
    }

    fn new(ctx: PluginContext, _cx: &mut Context<Self>) -> Self {
        Self {
            vault: Vault::open(&ctx.vault).ok().map(|v| v.with_agent("app")),
            picture: None,
            tool: 0,
            colour: 0,
            marks: Vec::new(),
            before: Vec::new(),
            after: Vec::new(),
            draft: None,
            versions: Vec::new(),
            viewing: None,
            bounds: Rc::new(Cell::new(None)),
            menu_open: false,
            saving: None,
            text: None,
            said: None,
            error: None,
            busy: false,
        }
    }

    fn key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        match key {
            "ctrl-z" => self.undo(cx),
            "ctrl-shift-z" => self.redo(cx),
            _ => false,
        }
    }

    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(pic) = take_picture(cx) {
            let path = std::path::Path::new(&pic);
            if path.is_absolute() {
                self.open_file(path);
            } else {
                self.open(&pic);
            }
        }
        let pal = theme::palette(cx);
        let Some(pic) = &self.picture else {
            let mut col = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(theme::s12())
                .child(empty_state(
                    "Snip with your snip hotkey and choose Mark up, or open a picture you copied from Clipboard.",
                    pal,
                ));
            if allowed(cx).file_picker {
                col = col.child(
                    div().flex().child(
                        Button::new("markup-choose", "Choose a picture…", pal)
                            .on_click(listener(cx, |this, _, w, cx| this.choose(w, cx))),
                    ),
                );
            }
            if let Some(e) = &self.error {
                col = col.child(crate::components::saved::saved_error(e.clone(), pal));
            }
            return col.into_any_element();
        };

        let mut shown = self.marks.clone();
        if let Some(d) = &self.draft {
            shown.push(d.clone());
        }
        let toolbar = MarkupToolbar::new(
            pal,
            TOOLS.iter().map(|k| tool_label(*k).into()).collect(),
            self.tool,
            MARK_COLOURS.iter().map(|c| c.to_string()).collect(),
            self.colour,
            !self.before.is_empty() || !self.marks.is_empty(),
            self.menu_open,
            self.busy,
        )
        .on_tool(listener(cx, |this, i: &usize, _, cx| {
            // Words being typed become a mark rather than vanish.
            this.commit_text(cx);
            this.tool = *i;
            cx.notify();
        }))
        .on_colour(listener(cx, |this, i: &usize, _, cx| {
            this.colour = *i;
            cx.notify();
        }))
        .on_undo(listener(cx, |this, _, _, cx| {
            this.undo(cx);
        }))
        .on_copy(listener(cx, |this, _, _, cx| this.copy(cx)))
        .on_menu(listener(cx, |this, _, _, cx| {
            this.menu_open = !this.menu_open;
            cx.notify();
        }))
        .on_save(listener(cx, |this, choice: &SaveChoice, window, cx| {
            this.menu_open = false;
            this.choose_save(*choice, window, cx);
        }));

        let text_overlay = self
            .text
            .as_ref()
            .map(|(at, input)| (*at, mark_text_field(input, pal)));
        let stage = MarkupStage::new(pal, pic.path.clone(), pic.size, shown, self.bounds.clone())
            .text_overlay(text_overlay)
            .on_down(listener(cx, |this, p: &(f32, f32), window, cx| {
                this.down(*p, window, cx)
            }))
            .on_drag(listener(cx, |this, p: &(f32, f32), _, cx| {
                this.drag(*p, cx)
            }))
            .on_up(listener(cx, |this, p: &(f32, f32), _, cx| this.up(*p, cx)));

        let mut col = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::s16())
            .child(toolbar);
        if let Some(saving) = self.saving_row(pal, cx) {
            col = col.child(saving);
        }
        col = col.child(stage);
        if let Some(e) = &self.error {
            col = col.child(crate::components::saved::saved_error(e.clone(), pal));
        } else if let Some(s) = &self.said {
            col = col.child(crate::components::saved::saved_muted(s.clone(), pal));
        }
        let dir = pic
            .path
            .parent()
            .map(|d| d.to_path_buf())
            .unwrap_or_default();
        let mut thumbs = vec![VersionThumb {
            label: "Original".into(),
            path: pic.path.clone(),
            current: self.viewing.is_none(),
        }];
        for (i, v) in self.versions.iter().enumerate() {
            thumbs.push(VersionThumb {
                label: format!("Version {}", i + 1),
                path: dir.join(&v.file),
                current: self.viewing == Some(i),
            });
        }
        if thumbs.len() > 1 {
            col = col.child(Versions::new(pal, thumbs).on_pick(listener(
                cx,
                |this, i: &usize, _, cx| {
                    this.text = None;
                    this.before.clear();
                    this.after.clear();
                    this.viewing = i.checked_sub(1);
                    this.marks = match this.viewing {
                        Some(v) => this
                            .versions
                            .get(v)
                            .map(|v| v.marks.clone())
                            .unwrap_or_default(),
                        None => Vec::new(),
                    };
                    this.said = None;
                    cx.notify();
                },
            )));
        }
        let _ = window;
        col.into_any_element()
    }
}

impl MarkupPlugin {
    fn add(&mut self, mark: Mark) {
        self.before.push(self.marks.clone());
        self.after.clear();
        self.marks.push(mark);
    }

    /// Back one change. Marks that were there when it opened go one at a time after that.
    fn undo(&mut self, cx: &mut Context<Self>) -> bool {
        let was = match self.before.pop() {
            Some(was) => was,
            None if self.marks.is_empty() => return false,
            None => self.marks[..self.marks.len() - 1].to_vec(),
        };
        self.after.push(std::mem::replace(&mut self.marks, was));
        self.said = None;
        cx.notify();
        true
    }

    fn redo(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(then) = self.after.pop() else {
            return false;
        };
        self.before.push(std::mem::replace(&mut self.marks, then));
        self.said = None;
        cx.notify();
        true
    }

    fn open(&mut self, rel: &str) {
        let Some(vault) = &self.vault else { return };
        let path = vault.root().join(rel);
        self.error = None;
        self.said = None;
        self.marks.clear();
        self.before.clear();
        self.after.clear();
        self.draft = None;
        self.text = None;
        self.saving = None;
        self.viewing = None;
        match image_size(&path) {
            Ok(size) => {
                let markup = vault.markup(rel).ok();
                let own = markup.as_ref().map(|m| m.marks.clone()).unwrap_or_default();
                self.versions = markup.map(|m| m.versions).unwrap_or_default();
                // Open again where it was left: the picture's own marks, which are the newest
                // version's unless they were drawn on a board since.
                let newest = self.versions.last().map(|v| v.marks.clone());
                if own.is_empty() || newest.as_ref() == Some(&own) {
                    self.viewing = self.versions.len().checked_sub(1);
                    self.marks = newest.unwrap_or_default();
                } else {
                    self.marks = own;
                }
                self.picture = Some(Picture {
                    rel: rel.to_string(),
                    path,
                    size,
                });
            }
            Err(e) => {
                self.picture = None;
                self.error = Some(e.to_string());
            }
        }
    }

    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reply = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Mark up".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = reply.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.open_file(&path);
                cx.notify();
            });
        })
        .detach();
    }

    /// A picture from outside the vault is kept with the copied ones first, so its versions
    /// have somewhere to live.
    fn open_file(&mut self, path: &std::path::Path) {
        let Some(vault) = &self.vault else { return };
        if let Some(rel) = super::vault_rel(vault.root(), path) {
            self.open(&rel);
            return;
        }
        let kept = std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|b| vault.keep_clip(&b).map_err(|e| e.to_string()));
        match kept {
            Ok(clip) => {
                if let Some(rel) = super::vault_rel(vault.root(), &clip.path) {
                    self.open(&rel);
                }
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn new_mark(&self, p: (f32, f32)) -> Option<Mark> {
        let pic = self.picture.as_ref()?;
        let kind = TOOLS[self.tool];
        let base = pic.size.0.max(pic.size.1) as f32;
        let width = match kind {
            MarkKind::Text => (base / 40.0).clamp(16.0, 96.0),
            _ => (base / 320.0).clamp(3.0, 16.0),
        };
        Some(Mark {
            kind,
            x1: p.0,
            y1: p.1,
            x2: p.0,
            y2: p.1,
            colour: MARK_COLOURS[self.colour].to_string(),
            width,
            text: None,
        })
    }

    fn down(&mut self, p: (f32, f32), window: &mut Window, cx: &mut Context<Self>) {
        self.said = None;
        self.error = None;
        if TOOLS[self.tool] == MarkKind::Text {
            self.commit_text(cx);
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Words"));
            cx.subscribe_in(&input, window, |this, _, ev, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.commit_text(cx);
                }
            })
            .detach();
            input.update(cx, |i, cx| i.focus(window, cx));
            self.text = Some((p, input));
            cx.notify();
            return;
        }
        self.draft = self.new_mark(p);
        cx.notify();
    }

    fn drag(&mut self, p: (f32, f32), cx: &mut Context<Self>) {
        if let Some(d) = self.draft.as_mut() {
            d.x2 = p.0;
            d.y2 = p.1;
            cx.notify();
        }
    }

    fn up(&mut self, p: (f32, f32), cx: &mut Context<Self>) {
        let Some(mut d) = self.draft.take() else {
            return;
        };
        d.x2 = p.0;
        d.y2 = p.1;
        // A click without a drag leaves nothing.
        if (d.x2 - d.x1).abs() + (d.y2 - d.y1).abs() >= 4.0 {
            self.add(d);
        }
        cx.notify();
    }

    fn commit_text(&mut self, cx: &mut Context<Self>) {
        let Some((at, input)) = self.text.take() else {
            return;
        };
        let words = input.read(cx).value().trim().to_string();
        if !words.is_empty()
            && let Some(mut m) = self.new_mark(at)
        {
            m.kind = MarkKind::Text;
            m.text = Some(words);
            self.add(m);
        }
        cx.notify();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        self.commit_text(cx);
        let (Some(vault), Some(pic)) = (self.vault.clone(), &self.picture) else {
            return;
        };
        let rel = pic.rel.clone();
        let marks = self.marks.clone();
        let task = cx.background_spawn(async move { vault.markup_png(&rel, &marks) });
        cx.spawn(async move |this, cx| {
            let png = task.await;
            let _ = this.update(cx, |this, cx| {
                match png {
                    Ok(bytes) => {
                        if allowed(cx).clipboard {
                            cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
                                ImageFormat::Png,
                                bytes,
                            )));
                        }
                        this.said = Some("Copied, with your marks.".into());
                    }
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_save(&mut self, choice: SaveChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_text(cx);
        let Some(vault) = self.vault.clone() else {
            return;
        };
        match choice {
            SaveChoice::Version => self.save(None, cx),
            SaveChoice::Liked => self.save(Some(Then::Liked), cx),
            SaveChoice::Note => {
                let notes = vault
                    .recent_notes(5)
                    .into_iter()
                    .map(|n| (n.id.clone(), n.title()))
                    .collect();
                self.saving = Some(Saving::Note(notes));
            }
            SaveChoice::Dislike => {
                let profiles: Vec<(String, String)> = vault
                    .profile_list()
                    .map(|ps| ps.into_iter().map(|p| (p.name, p.title)).collect())
                    .unwrap_or_default();
                let input = cx.new(|cx| {
                    InputState::new(window, cx).placeholder("What don't you like about it?")
                });
                input.update(cx, |i, cx| i.focus(window, cx));
                let choice = profiles.iter().position(|(n, _)| n == "ui").unwrap_or(0);
                self.saving = Some(Saving::Dislike {
                    profiles,
                    choice,
                    input,
                });
            }
        }
        cx.notify();
    }

    fn saving_row(&self, pal: theme::Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let row = div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(theme::s8());
        let cancel = Button::new("markup-cancel", "Cancel", pal)
            .kind(ButtonKind::Quiet)
            .on_click(listener(cx, |this, _, _, cx| {
                this.saving = None;
                cx.notify();
            }));
        match self.saving.as_ref()? {
            Saving::Note(notes) => {
                let mut row = row.child(crate::components::saved::saved_muted(
                    if notes.is_empty() {
                        "There are no notes yet. Start one in Notes.".to_string()
                    } else {
                        "Add it to".to_string()
                    },
                    pal,
                ));
                for (i, (id, title)) in notes.iter().enumerate() {
                    let id = id.clone();
                    row = row.child(
                        Button::new(
                            SharedString::from(format!("markup-note-{i}")),
                            title.clone(),
                            pal,
                        )
                        .on_click(listener(cx, move |this, _, _, cx| {
                            this.saving = None;
                            this.save(Some(Then::Note(id.clone())), cx);
                        })),
                    );
                }
                Some(row.child(cancel).into_any_element())
            }
            Saving::Dislike {
                profiles,
                choice,
                input,
            } => {
                let seg = Segmented::new(
                    "markup-dislike-profile",
                    profiles
                        .iter()
                        .map(|(_, t)| SharedString::from(t.clone()))
                        .collect(),
                    *choice,
                    pal,
                )
                .on_select(listener(cx, |this, i: &usize, _, cx| {
                    if let Some(Saving::Dislike { choice, .. }) = this.saving.as_mut() {
                        *choice = *i;
                    }
                    cx.notify();
                }));
                Some(
                    row.child(crate::components::saved::saved_muted(
                        "A dislike in".into(),
                        pal,
                    ))
                    .child(seg)
                    .child(row_field(input, pal))
                    .child(
                        Button::new("markup-dislike-save", "Save dislike", pal)
                            .kind(ButtonKind::Main)
                            .on_click(listener(cx, |this, _, _, cx| {
                                let Some(Saving::Dislike {
                                    profiles,
                                    choice,
                                    input,
                                }) = this.saving.as_ref()
                                else {
                                    return;
                                };
                                let words = input.read(cx).value().trim().to_string();
                                if words.is_empty() {
                                    this.error = Some("Say what you don't like about it.".into());
                                    cx.notify();
                                    return;
                                }
                                let Some((profile, _)) = profiles.get(*choice).cloned() else {
                                    return;
                                };
                                this.saving = None;
                                this.save(Some(Then::Dislike(profile, words)), cx);
                            })),
                    )
                    .child(cancel)
                    .into_any_element(),
                )
            }
        }
    }

    /// Saves a version, then does what was asked with it, off the UI thread.
    fn save(&mut self, then: Option<Then>, cx: &mut Context<Self>) {
        let (Some(vault), Some(pic)) = (self.vault.clone(), &self.picture) else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        let rel = pic.rel.clone();
        let saved_for = rel.clone();
        let marks = self.marks.clone();
        let task = cx.background_spawn(async move {
            let said = save_and(&vault, &rel, &marks, then);
            let versions = vault.markup(&rel).map(|m| m.versions).unwrap_or_default();
            (said, versions)
        });
        cx.spawn(async move |this, cx| {
            let (said, versions) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                // Another picture may be open by now.
                if this.picture.as_ref().is_some_and(|p| p.rel == saved_for) {
                    // The version is kept even when the next step failed.
                    if versions.len() > this.versions.len() {
                        this.viewing = versions.len().checked_sub(1);
                    }
                    this.versions = versions;
                    match said {
                        Ok(said) => this.said = Some(said),
                        Err(e) => this.error = Some(e),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// Saves the marks as a version, then puts it where it was asked to go. Says what it did.
fn save_and(
    vault: &Vault,
    rel: &str,
    marks: &[Mark],
    then: Option<Then>,
) -> Result<String, String> {
    let path = vault.save_markup(rel, marks).map_err(|e| e.to_string())?;
    Ok(match then {
        None => "Saved as a new version beside the original.".to_string(),
        Some(Then::Liked) => {
            vault
                .save_item(NewSaved {
                    image: Some(ImageInput::Path(path.clone())),
                    ..Default::default()
                })
                .map_err(|e| e.to_string())?;
            "Saved as a thing you like, and kept as a version.".to_string()
        }
        Some(Then::Note(id)) => {
            let saved = vault
                .append_note(
                    &format!("id:{id}"),
                    "",
                    Some(ImageInput::Path(path.clone())),
                )
                .map_err(|e| e.to_string())?;
            let _ = saved;
            "Added to the note, and kept as a version.".to_string()
        }
        Some(Then::Dislike(profile, words)) => {
            vault
                .add_photo(&profile, false, ImageInput::Path(path.clone()), &words)
                .map_err(|e| e.to_string())?;
            "Saved as a dislike with your marks, and kept as a version.".to_string()
        }
    })
}

enum Then {
    Liked,
    Note(String),
    Dislike(String, String),
}

#[cfg(test)]
mod tests {
    use gpui::{
        AppContext, Context, Entity, IntoElement, Modifiers, MouseButton, Render, TestAppContext,
        Window, point,
    };
    use inline_core::MarkKind;
    use inline_ui::plugin::{Plugin, PluginContext};

    use super::MarkupPlugin;

    struct Host {
        plugin: Entity<MarkupPlugin>,
    }

    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.plugin.update(cx, |p, cx| p.page(window, cx))
        }
    }

    /// A drag on the picture draws an arrow in the picture's own pixels; Undo takes it away.
    #[gpui::test]
    fn a_drag_draws_an_arrow_and_undo_takes_it_away(cx: &mut TestAppContext) {
        let tmp = tempfile::tempdir().unwrap();
        let png = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/pictures/shot.png"
        );
        std::fs::create_dir_all(tmp.path().join("pics")).unwrap();
        std::fs::copy(png, tmp.path().join("pics/shot.png")).unwrap();
        let ctx = PluginContext {
            vault: tmp.path().to_path_buf(),
            data: tmp.path().join("data"),
            cache: tmp.path().join("cache"),
        };
        let plugin = cx.update(|cx| cx.new(|cx| MarkupPlugin::new(ctx, cx)));
        plugin.update(cx, |p, _| p.open("pics/shot.png"));
        let (_host, vcx) = cx.add_window_view(|_, _| Host {
            plugin: plugin.clone(),
        });
        vcx.run_until_parked();
        // The first frame learns the stage's width; the next one has the right height.
        vcx.update(|window, _| window.refresh());
        vcx.run_until_parked();
        let b = plugin
            .read_with(vcx, |p, _| p.bounds.get())
            .expect("the stage was laid out");
        let ratio = f32::from(b.size.height) / f32::from(b.size.width);
        assert!(
            (ratio - 800.0 / 1280.0).abs() < 0.01,
            "the stage keeps the picture's shape"
        );
        let at = |fx: f32, fy: f32| {
            point(
                b.origin.x + b.size.width * fx,
                b.origin.y + b.size.height * fy,
            )
        };
        vcx.simulate_mouse_down(at(0.25, 0.25), MouseButton::Left, Modifiers::none());
        vcx.simulate_mouse_move(at(0.5, 0.5), MouseButton::Left, Modifiers::none());
        vcx.simulate_mouse_up(at(0.75, 0.75), MouseButton::Left, Modifiers::none());
        vcx.run_until_parked();
        let (marks, size) = plugin.read_with(vcx, |p, _| {
            (p.marks.clone(), p.picture.as_ref().map(|p| p.size))
        });
        let (w, h) = size.unwrap();
        assert_eq!(marks.len(), 1, "{marks:?}");
        let m = &marks[0];
        assert_eq!(m.kind, MarkKind::Arrow);
        assert!((m.x1 - w as f32 * 0.25).abs() < 4.0, "{m:?}");
        assert!((m.y2 - h as f32 * 0.75).abs() < 4.0, "{m:?}");
        // Save keeps the original exactly as it was and adds version 1 beside it.
        let before = std::fs::read(tmp.path().join("pics/shot.png")).unwrap();
        plugin.update(vcx, |p, cx| p.save(None, cx));
        vcx.run_until_parked();
        let (versions, said) = plugin.read_with(vcx, |p, _| (p.versions.clone(), p.said.clone()));
        assert_eq!(versions.len(), 1, "{said:?}");
        assert!(tmp.path().join("pics/shot.v1.png").is_file());
        assert_eq!(
            std::fs::read(tmp.path().join("pics/shot.png")).unwrap(),
            before
        );

        plugin.update(vcx, |p, cx| {
            assert!(p.undo(cx) && p.redo(cx) && p.undo(cx));
            cx.notify();
        });
        assert!(plugin.read_with(vcx, |p, _| p.marks.is_empty()));
    }
}
