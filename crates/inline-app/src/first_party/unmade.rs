//! Unmade with AI: takes the "made with AI" label out of pictures that Photoshop and image
//! generators put in. The cleaning is inline-core's `unmade.rs`; the picture
//! itself is never saved again, so it loses nothing.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement, PathPromptOptions, Window};
use inline_core::{UnmadeFile, unmake_file};
use inline_ui::plugin::{Plugin, PluginContext, PluginInfo, background, listener};

use super::{allowed, say};
use crate::components::unmade_stage::{
    InStrip, Shown, UnmadeEvent, UnmadeHandler, UnmadeStage, UnmadeWords,
};
use crate::theme;

pub const ID: &str = "unmade";

/// The most pictures kept on the page; the oldest go first. Their files stay.
const KEPT: usize = 40;

/// One picture dropped in, and what came of it.
struct Done {
    original: PathBuf,
    result: Result<UnmadeFile, String>,
    shown: Option<Shown>,
}

impl Done {
    fn name(&self) -> String {
        name(&self.original)
    }

    /// The file to hand on: the clean copy, or the original when it had no label.
    fn clean(&self) -> Option<&Path> {
        let file = self.result.as_ref().ok()?;
        Some(file.clean.as_deref().unwrap_or(&file.original))
    }

    fn words(&self, details: bool) -> UnmadeWords {
        match &self.result {
            Err(e) => UnmadeWords {
                title: format!("Couldn't clean {}", self.name()),
                says: e.clone(),
                wrong: true,
                ..Default::default()
            },
            Ok(f) => {
                let (title, says) = match &f.clean {
                    Some(clean) => (
                        "The AI label is gone".to_string(),
                        format!(
                            "{} Saved as {}, next to the original.",
                            f.said(),
                            name(clean)
                        ),
                    ),
                    None => (
                        "There's no AI label in it".to_string(),
                        format!("{} is fine as it is.", self.name()),
                    ),
                };
                UnmadeWords {
                    title,
                    says,
                    wrong: false,
                    labels: f
                        .labels
                        .iter()
                        .map(|l| (l.kind.clone(), l.words.clone()))
                        .collect(),
                    details,
                    can_copy: true,
                    can_show: true,
                }
            }
        }
    }
}

fn name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub struct UnmadePlugin {
    cache: PathBuf,
    done: Vec<Done>,
    current: usize,
    details: bool,
    /// Batches being cleaned.
    working: usize,
}

impl Plugin for UnmadePlugin {
    fn info() -> PluginInfo {
        PluginInfo {
            id: ID,
            name: "Unmade with AI",
            about: "Takes the hidden \u{201c}made with AI\u{201d} label out of a picture.",
        }
    }

    fn new(ctx: PluginContext, _cx: &mut Context<Self>) -> Self {
        Self {
            cache: ctx.cache,
            done: Vec::new(),
            current: 0,
            details: false,
            working: 0,
        }
    }

    fn wide() -> bool {
        true
    }

    fn page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let on: UnmadeHandler = Rc::new(listener(cx, |this, e: &UnmadeEvent, w, cx| {
            this.does(*e, w, cx)
        }));
        let current = self.done.get(self.current);
        UnmadeStage::new(theme::palette(cx))
            .pictures(
                self.done
                    .iter()
                    .map(|d| InStrip {
                        name: d.name(),
                        shown: d.shown.clone(),
                    })
                    .collect(),
                self.current,
            )
            .words(current.map(|d| d.words(self.details)))
            .working(self.working > 0)
            .on_event(on)
            .into_any_element()
    }

    fn dropped(&mut self, files: &[PathBuf], cx: &mut Context<Self>) -> bool {
        self.clean(files.to_vec(), cx);
        true
    }
}

impl UnmadePlugin {
    fn does(&mut self, e: UnmadeEvent, window: &mut Window, cx: &mut Context<Self>) {
        match e {
            UnmadeEvent::Choose => self.choose(window, cx),
            UnmadeEvent::Copy => {
                if let Some(f) = self.done.get(self.current).and_then(Done::clean) {
                    let file = vec![f.to_path_buf()];
                    self.copy(file, "Copied. Paste it anywhere.".into(), cx);
                }
            }
            UnmadeEvent::CopyAll => {
                let all: Vec<PathBuf> = self
                    .done
                    .iter()
                    .filter_map(Done::clean)
                    .map(Path::to_path_buf)
                    .collect();
                let said = format!("Copied {} pictures. Paste them anywhere.", all.len());
                self.copy(all, said, cx);
            }
            UnmadeEvent::ShowInFolder => {
                if let Some(f) = self.done.get(self.current).and_then(Done::clean)
                    && allowed(cx).file_picker
                    && let Err(e) = crate::platform::select_in_explorer(f)
                {
                    say(e, None, cx);
                }
            }
            UnmadeEvent::Details => self.details = !self.details,
            UnmadeEvent::Pick(i) => self.current = i,
        }
        cx.notify();
    }

    fn copy(&mut self, files: Vec<PathBuf>, said: String, cx: &mut Context<Self>) {
        if files.is_empty() {
            return;
        }
        if !allowed(cx).clipboard {
            say(said, None, cx);
            return;
        }
        background(
            cx,
            move || crate::clipboard::copy_files(&files),
            move |_, done, cx| say(done.err().unwrap_or(said), None, cx),
        );
    }

    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !allowed(cx).file_picker {
            return;
        }
        let reply = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Take the label out".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = reply.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.clean(paths, cx));
        })
        .detach();
    }

    /// Cleans these, and shows the first of them.
    fn clean(&mut self, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        if files.is_empty() {
            return;
        }
        self.working += 1;
        cx.notify();
        let cache = self.cache.clone();
        background(
            cx,
            move || {
                files
                    .into_iter()
                    .take(KEPT)
                    .map(|original| {
                        let result = if original.is_dir() {
                            Err("That's a folder. Drop the pictures in it instead.".into())
                        } else {
                            unmake_file(&original).map_err(|e| e.to_string())
                        };
                        let shown = result.as_ref().ok().and_then(|f| {
                            to_show(f.clean.as_deref().unwrap_or(&f.original), &cache)
                        });
                        Done {
                            original,
                            result,
                            shown,
                        }
                    })
                    .collect::<Vec<_>>()
            },
            |this, new, cx| {
                this.working = this.working.saturating_sub(1);
                // Dropped again: it's the same picture, not one more.
                this.done
                    .retain(|d| !new.iter().any(|n| n.original == d.original));
                this.done.splice(0..0, new);
                this.done.truncate(KEPT);
                this.current = 0;
                cx.notify();
            },
        );
    }
}

/// A file the page can draw. A picture that's turned by its camera's note, or of a kind only
/// Windows can read, is drawn from a copy in the cache.
fn to_show(path: &Path, cache: &Path) -> Option<Shown> {
    use image::ImageDecoder;
    let drawn = image::ImageReader::open(path)
        .ok()
        .and_then(|r| r.with_guessed_format().ok())
        .and_then(|r| {
            let plain = matches!(
                r.format()?,
                image::ImageFormat::Jpeg
                    | image::ImageFormat::Png
                    | image::ImageFormat::WebP
                    | image::ImageFormat::Gif
            );
            let mut d = r.into_decoder().ok()?;
            let upright = d
                .orientation()
                .is_ok_and(|o| o == image::metadata::Orientation::NoTransforms);
            (plain && upright).then(|| d.dimensions())
        });
    if let Some(size) = drawn {
        return Some(Shown {
            path: path.to_path_buf(),
            size,
        });
    }
    const SIDE: u32 = 2400;
    let picture = crate::clipboard::picture_of(path, SIDE)?;
    let picture = if picture.width().max(picture.height()) > SIDE {
        picture.thumbnail(SIDE, SIDE)
    } else {
        picture
    };
    let dir = cache.join("shown");
    std::fs::create_dir_all(&dir).ok()?;
    let stamp = std::fs::metadata(path).ok()?.modified().ok()?;
    let mut key = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&(path, stamp), &mut key);
    let to = dir.join(format!("{:016x}.png", std::hash::Hasher::finish(&key)));
    if !to.exists() {
        picture.save(&to).ok()?;
    }
    Some(Shown {
        path: to,
        size: (picture.width(), picture.height()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clean_copy_is_said_and_shown_and_a_wrong_file_too() {
        let tmp = tempfile::tempdir().unwrap();
        let png = tmp.path().join("poster.png");
        image::RgbImage::new(8, 4).save(&png).unwrap();
        // A generator's note, put in front of the picture's end.
        let mut bytes = std::fs::read(&png).unwrap();
        let text = b"tEXtparameters\0Steps: 20, Sampler: Euler a, CFG scale: 7";
        let mut chunk = ((text.len() - 4) as u32).to_be_bytes().to_vec();
        chunk.extend_from_slice(text);
        chunk.extend_from_slice(&[0; 4]);
        let end = bytes.len() - 12;
        bytes.splice(end..end, chunk);
        std::fs::write(&png, bytes).unwrap();

        let file = unmake_file(&png).unwrap();
        let clean = file.clean.clone().unwrap();
        let done = Done {
            original: png.clone(),
            shown: to_show(&clean, tmp.path()),
            result: Ok(file),
        };
        assert_eq!(done.clean(), Some(clean.as_path()));
        assert_eq!(done.shown.as_ref().unwrap().size, (8, 4));
        let w = done.words(false);
        assert_eq!(w.title, "The AI label is gone");
        assert!(
            w.says
                .contains("Saved as poster clean.png, next to the original."),
            "{}",
            w.says
        );

        let words = tmp.path().join("notes.txt");
        std::fs::write(&words, "hello").unwrap();
        let bad = Done {
            original: words.clone(),
            result: unmake_file(&words).map_err(|e| e.to_string()),
            shown: None,
        };
        assert!(bad.clean().is_none() && bad.words(false).wrong);
    }
}
