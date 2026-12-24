//! What the Recorder made, in Saved: the clips in `Videos\Inline`, each with a still. They're
//! plain files, not things in the vault, so what's done to them is done to the file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use gpui::{AnyElement, AppContext, Context, IntoElement, Window};
use inline_core::{Recording, recordings, size_words};

use super::places::Named;
use super::{ActivePage, MainWindow};
use crate::components::saved::{
    SavedDetails, saved_actions, saved_button, saved_button_kind, saved_detail_title, saved_muted,
};
use crate::components::{ButtonKind, ClickHandler, How, TileFace, WallTile};
use crate::first_party::recorder::{self, ClipsMade};
use crate::platform;
use crate::player::{PlayerAsks, PlayerView};
use crate::tabs::Address;

/// Before a clip's path in the ids Saved uses for its things.
const CLIP: &str = "clip:";

#[derive(Default)]
pub(super) struct ClipsUi {
    all: Vec<Recording>,
    stills: HashMap<PathBuf, PathBuf>,
    /// Stills big enough for the viewer, made when a clip is opened.
    large: HashMap<PathBuf, PathBuf>,
    /// How many had been recorded when the folder was read last.
    made: Option<u64>,
}

pub(super) fn is_clip_id(id: &str) -> bool {
    id.starts_with(CLIP)
}

/// The file a recording's id stands for.
pub(super) fn clip_file(id: &str) -> Option<PathBuf> {
    id.strip_prefix(CLIP).map(PathBuf::from)
}

/// Where a recording plays.
pub(super) fn clip_address(file: &Path) -> Address {
    let name = file.file_stem().unwrap_or_default();
    Address::Recording(name.to_string_lossy().into_owned())
}

fn id(clip: &Recording) -> String {
    clip_id(&clip.path)
}

pub(super) fn clip_id(file: &Path) -> String {
    format!("{CLIP}{}", file.display())
}

/// Seconds since 1970, to put clips among everything else.
fn made_at(clip: &Recording) -> u64 {
    clip.made
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl MainWindow {
    /// Reads the folder when Saved is opened, or something was recorded since.
    pub(super) fn read_new_clips(&mut self, cx: &mut Context<Self>) {
        let made = cx.try_global::<ClipsMade>().map_or(0, |m| m.0);
        if self.clips.made != Some(made) {
            self.clips.made = Some(made);
            self.read_clips(cx);
        }
    }

    pub(super) fn read_clips(&mut self, cx: &mut Context<Self>) {
        let thumbs = self.thumbs.clone();
        let task = cx.background_spawn(async move {
            let folder = platform::recordings_folder();
            for old in inline_core::removed_too_long(&folder, &inline_core::today()) {
                // One Windows won't take stays, and is tried again next time.
                let _ = platform::recycle(&old);
                let _ = old.parent().map(std::fs::remove_dir);
            }
            let mut all = recordings(&folder);
            // One that was cut off, by a crash or the PC going off, becomes a video again.
            if all.iter().filter(|r| inline_record::mend(&r.path)).count() > 0 {
                all = recordings(&folder);
            }
            let files: Vec<PathBuf> = all.iter().map(|r| r.path.clone()).collect();
            let stills = thumbs.ensure_all(&files);
            (all, stills)
        });
        cx.spawn(async move |this, cx| {
            let (all, stills) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.clips.all = all;
                this.clips.stills = stills;
                if this.saved.selected_id().is_some_and(is_clip_id)
                    && this.selected_clip().is_none()
                {
                    this.close_saved();
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Whether Saved has a place for recordings: the Recorder is on, or there are some.
    pub(super) fn has_recordings(&self) -> bool {
        self.recorder_on() || !self.clips.all.is_empty()
    }

    pub(super) fn recorder_on(&self) -> bool {
        self.tier2.iter().any(|r| r.info().id == recorder::ID)
            && !self.settings.plugins_off.iter().any(|o| o == recorder::ID)
    }

    /// Every clip as a tile, with when it was made.
    pub(super) fn clip_tiles(&self) -> Vec<(u64, WallTile)> {
        self.clips
            .all
            .iter()
            .map(|c| {
                let path = self.clips.stills.get(&c.path).unwrap_or(&c.path).clone();
                let tile = WallTile {
                    id: id(c),
                    face: TileFace::Picture {
                        shape: crate::thumbs::shape(&path),
                        path,
                        words: c.name.clone(),
                        said: false,
                        under: size_words(c.bytes),
                        disliked: false,
                        marks: None,
                        plays: true,
                    },
                };
                (made_at(c), tile)
            })
            .collect()
    }

    /// A recording's still and name, for its menu.
    pub(super) fn clip_face(&self, id: &str) -> Option<(Option<PathBuf>, String)> {
        let path = clip_file(id)?;
        let clip = self.clips.all.iter().find(|c| c.path == path)?;
        Some((self.clips.stills.get(&path).cloned(), clip.name.clone()))
    }

    pub(super) fn selected_clip(&self) -> Option<&Recording> {
        let path = self.saved.selected_id()?.strip_prefix(CLIP)?;
        self.clips.all.iter().find(|c| c.path == Path::new(path))
    }

    /// The still the viewer shows.
    pub(super) fn clip_picture(&self) -> Option<PathBuf> {
        let clip = self.selected_clip()?;
        self.clips
            .large
            .get(&clip.path)
            .or_else(|| self.clips.stills.get(&clip.path))
            .cloned()
    }

    /// Makes a big still of the open clip.
    pub(super) fn look_at_clip(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.selected_clip().map(|c| c.path.clone()) else {
            return;
        };
        if self.clips.large.contains_key(&path) {
            return;
        }
        let thumbs = self.thumbs.larger();
        let task = cx.background_spawn(async move { thumbs.ensure_all(&[path]) });
        cx.spawn(async move |this, cx| {
            let made = task.await;
            let _ = this.update(cx, |this, cx| {
                // One that couldn't be made stands for itself, which can't be drawn.
                this.clips
                    .large
                    .extend(made.into_iter().filter(|(clip, still)| clip != still));
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens a recording to play and cut. False when its file isn't there.
    pub(super) fn open_recording(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let file = platform::recordings_folder().join(format!("{name}.mp4"));
        let Some(clip) = Recording::of(&file) else {
            self.push_toast(
                "That recording isn't there any more.".into(),
                None,
                None,
                cx,
            );
            return false;
        };
        self.leave_page_state();
        let there = self
            .player
            .as_ref()
            .is_some_and(|p| p.read(cx).path() == file);
        if !there {
            let player = cx.new(|cx| PlayerView::new(clip, cx));
            cx.subscribe_in(&player, window, |this, player, asks, window, cx| {
                // One that finished saving after you left its page says so, and no more.
                if this.player.as_ref() != Some(player) {
                    return;
                }
                match asks {
                    PlayerAsks::Open(name) => {
                        this.go_to(&Address::Recording(name.clone()), How::Here, window, cx)
                    }
                    PlayerAsks::Back => this.go_to_recordings(window, cx),
                    PlayerAsks::Removed => {
                        if let Some(here) = this.address() {
                            this.shell.tabs.forget(&here);
                        }
                        this.show_tab(window, cx);
                    }
                }
            })
            .detach();
            self.player = Some(player);
        }
        self.active_page = ActivePage::Recording(name.to_string());
        cx.notify();
        true
    }

    fn go_to_recordings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.saved.index = 3;
        self.go_to(&Address::Saved, How::Here, window, cx);
    }

    /// The second click on Remove: the file waits in the folder's Removed for 30 days.
    pub(super) fn remove_clip(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(path) = clip_file(id) else {
            return false;
        };
        match inline_core::remove_recording(&path, &inline_core::today()) {
            Ok(to) => {
                let (words, op) = said_removed(&path, to, cx);
                self.push_toast(words, Some("Undo".into()), Some(op), cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
        self.read_clips(cx);
        true
    }

    pub(super) fn rename_clip(
        &mut self,
        file: &Path,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was = clip_address(file);
        // Its player has the file open, and Windows won't rename it then.
        let playing = self
            .player
            .as_ref()
            .is_some_and(|p| p.read(cx).path() == file);
        if playing {
            self.player = None;
        }
        match inline_core::rename_recording(file, name) {
            Ok(to) if to == file => {}
            Ok(to) => {
                let now = clip_address(&to);
                let said = format!("Renamed to {}", self.title_of(&now));
                let op = super::undo::file_done(said.clone(), file.into(), to.clone(), false, cx);
                self.shell.tabs.moved(&was, &now);
                if self.saved.selected_id() == Some(clip_id(file).as_str()) {
                    self.close_saved();
                }
                self.push_toast(said, Some("Undo".into()), Some(op), cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
        if playing {
            self.show_tab(window, cx);
        }
        self.keep_tabs();
        self.read_clips(cx);
    }

    /// A clip's name and what to do with it, beside its still.
    pub(super) fn render_clip_detail(
        &self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let clip = self.selected_clip()?;
        let pal = self.theme_mode.palette();
        let id = id(clip);
        let confirming = self.saved.confirms(&id);
        let play = clip_address(&clip.path);
        let (copy, show) = (clip.path.clone(), clip.path.clone());
        let step = |by: isize, cx: &mut Context<Self>| {
            Box::new(cx.listener(move |this, _, _, cx| {
                this.keyboard_focus = false;
                this.step_saved(by, cx);
            })) as ClickHandler
        };
        let can_step = self.saved_ids().len() > 1;
        let mut children = vec![
            saved_detail_title(clip.name.clone(), pal),
            saved_muted(size_words(clip.bytes), pal),
        ];
        let mut actions = vec![saved_button_kind(
            "play-clip",
            "Play",
            ButtonKind::Main,
            pal,
            cx.listener(move |this, _, window, cx| this.go_to(&play, How::Here, window, cx)),
        )];
        actions.push(saved_button(
            "copy-clip",
            "Copy",
            pal,
            cx.listener(move |_, _, _, cx| recorder::copy_clip(copy.clone(), cx)),
        ));
        actions.push(saved_button(
            "show-clip",
            "Show in folder",
            pal,
            cx.listener(move |this, _, _, cx| {
                if this.file_picker_allowed
                    && let Err(e) = platform::select_in_explorer(&show)
                {
                    this.push_toast(e, None, None, cx);
                }
            }),
        ));
        let file = clip.path.clone();
        actions.push(saved_button(
            "rename-clip",
            "Rename",
            pal,
            cx.listener(move |this, _, window, cx| {
                this.start_rename(Named::Recording(file.clone()), window, cx)
            }),
        ));
        children.push(saved_actions(actions));
        children.push(saved_actions(vec![saved_button_kind(
            "remove-clip",
            if confirming {
                "Click again to remove"
            } else {
                "Remove"
            },
            if confirming {
                ButtonKind::Danger
            } else {
                ButtonKind::Quiet
            },
            pal,
            cx.listener(move |this, _, _, cx| this.remove_saved_click(&id, cx)),
        )]));
        let (on_prev, on_next) = (
            can_step.then(|| step(-1, cx)),
            can_step.then(|| step(1, cx)),
        );
        Some(
            SavedDetails {
                palette: pal,
                back_label: "Saved".into(),
                children,
                can_step,
                on_prev,
                on_next,
                wide,
                on_close: Box::new(cx.listener(|this, _, _, cx| {
                    this.close_saved();
                    cx.notify();
                })),
            }
            .into_any_element(),
        )
    }
}

/// What to say about a clip that was removed, and what Undo carries.
pub(crate) fn said_removed(from: &Path, to: PathBuf, cx: &mut gpui::App) -> (String, String) {
    let name = from.file_stem().unwrap_or_default().to_string_lossy();
    let said = format!("Removed {name}");
    let op = super::undo::file_done(said.clone(), from.to_path_buf(), to, true, cx);
    (said, op)
}

/// Newest first, whatever they are.
pub(super) fn by_time(mut all: Vec<(u64, WallTile)>) -> Vec<WallTile> {
    all.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    all.into_iter().map(|(_, t)| t).collect()
}
