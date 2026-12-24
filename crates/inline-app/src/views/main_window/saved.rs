use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext, Context, Entity, IntoElement, PathPromptOptions, SharedString,
    Window, prelude::FluentBuilder,
};
use gpui_component::input::InputState;
use inline_core::{ImageInput, NewSaved, Note, NotePart, Profile, Saved, SavedKind, Target, Vault};

use super::clips::{clip_address, clip_file};
use super::{ActivePage, MainWindow};
use crate::components::find_bar::matches;
use crate::components::saved::{
    SavedDetails, saved_actions, saved_button, saved_button_kind, saved_compact,
    saved_detail_title, saved_error, saved_muted, saved_pasted_preview, saved_picture, saved_row,
    saved_surface, saved_text, saved_url_link,
};
use crate::components::side_cover::Cover;
use crate::components::{
    Button, ButtonKind, Hero, How, PageTop, Segmented, StrHandler, TileFace, Wall, WallTile,
    at_the_edges, empty_state, page_stack,
};
use crate::model::display_author;
use crate::theme;
use crate::thumbs::ThumbCache;

#[derive(Default)]
pub(super) struct SavedUi {
    /// 0 everything, 1 pictures, 2 websites, 3 recordings.
    pub index: usize,
    /// Only what's about this profile or project, by its name on the page.
    about: Option<String>,
    /// Only what these words are in: typed after Ctrl+F.
    pub words: String,
    selected: Option<String>,
    editor: Option<SavedEditor>,
    /// Forms put away with edits in them, kept until you go back to one or discard it.
    drafts: Vec<SavedEditor>,
    entries: Vec<SavedEntryView>,
    confirm_remove: Option<String>,
    thumb_gen: u64,
    /// What stands for each profile and project with pictures (`profile:ui`), best first.
    covers: PlaceCovers,
    /// The same, as the sidebar draws them.
    side_covers: HashMap<String, Rc<Cover>>,
    covers_gen: u64,
}

type PlaceCovers = HashMap<String, PlaceCover>;

/// What stands for a place.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct PlaceCover {
    /// How many pictures the place has.
    count: usize,
    /// The best few.
    pictures: Vec<Copies>,
}

/// One picture's small copies: for a card, and cut square and wide for the sidebar.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Copies {
    card: PathBuf,
    square: PathBuf,
    wide: PathBuf,
}

/// The covers of the last time, in the small copies' folder: the sidebar opens with them
/// instead of growing a moment later. `vault` says whose they are.
#[derive(serde::Serialize, serde::Deserialize)]
struct LastCovers {
    vault: PathBuf,
    covers: PlaceCovers,
}

const LAST_COVERS: &str = "covers.json";

fn last_covers(vault: &Vault, thumbs: &ThumbCache) -> PlaceCovers {
    let last = std::fs::read(thumbs.dir().join(LAST_COVERS))
        .ok()
        .and_then(|t| serde_json::from_slice::<LastCovers>(&t).ok())
        .filter(|l| l.vault == vault.root());
    let mut covers = last.map(|l| l.covers).unwrap_or_default();
    for c in covers.values_mut() {
        c.pictures
            .retain(|p| [&p.card, &p.square, &p.wide].iter().all(|f| f.is_file()));
    }
    covers.retain(|_, c| !c.pictures.is_empty());
    covers
}

/// A failure only means the next start finds them itself.
fn keep_covers(vault: &Vault, thumbs: &ThumbCache, covers: &PlaceCovers) {
    let last = LastCovers {
        vault: vault.root().to_path_buf(),
        covers: covers.clone(),
    };
    if let Ok(text) = serde_json::to_vec(&last) {
        let _ = std::fs::write(thumbs.dir().join(LAST_COVERS), text);
    }
}

#[derive(Clone)]
struct SavedEntryView {
    note: Note,
    about_heading: (bool, String),
    parts: Vec<NotePart>,
    first_image: Option<PathBuf>,
    thumb_path: Option<PathBuf>,
    by_label: String,
}

struct SavedEditor {
    kind: SavedKind,
    address: Entity<InputState>,
    screenshot_path: Entity<InputState>,
    title: Entity<InputState>,
    body: Entity<InputState>,
    /// The profile or project it's about, as `profile:name` or `project:name`.
    about: Option<String>,
    original: Option<Note>,
    error: Option<String>,
    conflict: bool,
    pasted: Option<crate::clipboard::CapturedImage>,
    /// What the fields held when the form opened, to tell whether it has edits.
    start: [String; 4],
    start_about: Option<String>,
}

impl SavedEditor {
    fn values(&self, cx: &App) -> [String; 4] {
        [
            &self.address,
            &self.screenshot_path,
            &self.title,
            &self.body,
        ]
        .map(|i| i.read(cx).value().to_string())
    }

    /// Whether anything was typed, picked or pasted since it opened.
    fn edited(&self, cx: &App) -> bool {
        self.pasted.is_some() || self.about != self.start_about || self.values(cx) != self.start
    }

    /// How a kept draft is named: what it is, then what's in it.
    fn label(&self, cx: &App) -> String {
        let [address, _, title, body] = self.values(cx);
        let what = match (&self.original, self.kind) {
            (Some(n), _) => format!("Edit of {}", n.title()),
            (None, SavedKind::Picture) => "Picture".into(),
            (None, _) => "Website".into(),
        };
        let first = [title, address, body]
            .into_iter()
            .map(|s| s.trim().to_string())
            .find(|s| !s.is_empty())
            .or_else(|| self.pasted.as_ref().map(|_| "a pasted picture".into()));
        match first {
            Some(f) => format!("{what} draft: {}", short(&f, 60)),
            None => format!("{what} draft"),
        }
    }
}

/// At most `n` characters, with an ellipsis when it was longer.
fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let mut out: String = s.chars().take(n.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}

fn address_placeholder(kind: SavedKind) -> &'static str {
    match kind {
        SavedKind::Picture => "Picture file, or paste one with Ctrl+V",
        _ => "Website address",
    }
}

/// The kind of thing the Pictures and Websites modes add; Everything leaves it to the form.
fn kind_for_mode(index: usize) -> Option<SavedKind> {
    match index {
        1 => Some(SavedKind::Picture),
        2 => Some(SavedKind::Website),
        _ => None,
    }
}

impl SavedUi {
    pub(super) fn has_draft(&self) -> bool {
        self.editor.is_some()
    }

    /// A form with something typed in it, open or put away.
    pub(super) fn has_unsaved_form(&self, cx: &App) -> bool {
        !self.drafts.is_empty() || self.editor.as_ref().is_some_and(|e| e.edited(cx))
    }

    pub(super) fn selected_id(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// Whether Remove was clicked once for this one.
    pub(super) fn confirms(&self, id: &str) -> bool {
        self.confirm_remove.as_deref() == Some(id)
    }
}

/// How many of a place's newest pictures are looked at for its cover, and how many are kept.
const COVER_FROM: usize = 24;
const COVER_KEEP: usize = 5;

/// The liveliest pictures first: at the size of a row a grey one says nothing.
fn covers_now(
    vault: &Vault,
    thumbs: &ThumbCache,
    profiles: &[Profile],
    saved: &[Note],
) -> PlaceCovers {
    let mut found = vault.covers(profiles, saved);
    let counts: HashMap<String, usize> = found
        .iter()
        .map(|(place, c)| (place.clone(), c.pictures.len()))
        .collect();
    for c in found.values_mut() {
        c.pictures.truncate(COVER_FROM);
    }
    let all: Vec<PathBuf> = found.values().flat_map(|c| c.pictures.clone()).collect();
    let small = thumbs.squares().ensure_all(&all);
    let picked: HashMap<String, Vec<PathBuf>> = found
        .into_iter()
        .map(|(place, c)| {
            // One that couldn't be made smaller can't be drawn either.
            let mut p: Vec<PathBuf> = c.pictures;
            p.retain(|p| small.get(p).is_some_and(|s| s != p));
            p.sort_by_key(|p| std::cmp::Reverse(crate::thumbs::colour(&small[p])));
            let pairs = p.iter().map(|p| (p.as_path(), p.as_path()));
            let mut p = crate::thumbs::different(pairs, COVER_KEEP);
            // The profile inside has the first on its own row, right below.
            if c.borrowed && p.len() > 1 {
                p.rotate_left(1);
            }
            (place, p)
        })
        .filter(|(_, p)| !p.is_empty())
        .collect();
    let few: Vec<PathBuf> = picked.values().flat_map(|p| p.iter().cloned()).collect();
    let cards = thumbs.ensure_all(&few);
    let wides = thumbs.wides().ensure_all(&few);
    picked
        .into_iter()
        .map(|(place, p)| {
            let copies = |p: PathBuf| {
                let of = |made: &HashMap<PathBuf, PathBuf>| made.get(&p).unwrap_or(&p).clone();
                Copies {
                    card: of(&cards),
                    square: of(&small),
                    wide: of(&wides),
                }
            };
            let count = counts.get(&place).copied().unwrap_or(p.len());
            let pictures = p.into_iter().map(copies).collect();
            (place, PlaceCover { count, pictures })
        })
        .collect()
}

/// Everything a saved thing says, to find it by.
fn all_words(e: &SavedEntryView) -> String {
    let mut all = format!(
        "{}\n{}\n{}",
        e.note.title(),
        e.about_heading.1,
        e.note.saved_url().unwrap_or_default()
    );
    for p in &e.parts {
        all.push('\n');
        all.push_str(&p.text);
    }
    all
}

impl MainWindow {
    pub(super) fn can_paste_saved(&self) -> bool {
        !self.search_open
            && !self.inbox_open
            && self.edit_input.is_none()
            && self.project_editor.is_none()
            && self.gallery.add_image.is_none()
            && !self.saved.has_draft()
            && (self.active_page != ActivePage::Workflows || !self.workflows.has_draft())
            && matches!(
                self.active_page,
                ActivePage::Home
                    | ActivePage::Saved
                    | ActivePage::Notes
                    | ActivePage::Profile
                    | ActivePage::Gallery
                    | ActivePage::AgentView
                    | ActivePage::Workflows
                    | ActivePage::Project(_)
                    | ActivePage::ProjectAgent(_)
            )
    }

    fn capture_about(&self) -> Option<String> {
        match &self.active_page {
            ActivePage::Project(name) | ActivePage::ProjectAgent(name) => {
                Some(format!("project:{name}"))
            }
            ActivePage::Profile
            | ActivePage::Gallery
            | ActivePage::AgentView
            | ActivePage::Workflows => Some(format!("profile:{}", self.page.profile_name)),
            _ => None,
        }
    }

    fn set_saved_draft_about(
        &mut self,
        about: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = window;
        if let (Some(editor), Some(about)) = (&mut self.saved.editor, about) {
            editor.about = Some(about);
            cx.notify();
        }
    }

    pub(super) fn paste_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.active_page.clone();
        let profile = self.page.profile_name.clone();
        let about = self.capture_about();
        cx.spawn_in(window, async move |this, cx| {
            let (url, image) = cx
                .background_executor()
                .spawn(async {
                    let url = crate::clipboard::read_pasted_url();
                    let image = if url.is_none() {
                        crate::clipboard::read_pasted_image()
                    } else {
                        None
                    };
                    (url, image)
                })
                .await;
            let _ = this.update_in(cx, |view, window, cx| {
                if view.active_page != page
                    || view.page.profile_name != profile
                    || !view.can_paste_saved()
                    || (url.is_none() && image.is_none())
                {
                    return;
                }
                if matches!(view.active_page, ActivePage::Profile | ActivePage::Gallery)
                    && let Some(image) = &image
                {
                    view.begin_add_photo(image.clone(), window, cx);
                    return;
                }
                if let Some(image) = &image
                    && view.keep_for_project(
                        vec![(
                            "Picture".into(),
                            inline_core::ImageInput::Bytes(image.to_vec()),
                        )],
                        window,
                        cx,
                    )
                {
                    return;
                }
                view.open_saved_tab(None, cx);
                let kind = if image.is_some() {
                    SavedKind::Picture
                } else {
                    SavedKind::Website
                };
                view.begin_saved_editor(kind, None, url, window, cx);
                view.set_saved_draft_about(about, window, cx);
                if let Some(editor) = &mut view.saved.editor {
                    editor.pasted = image;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn drop_saved_file(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.saved.has_draft() {
            return false;
        }
        let about = self.capture_about();
        if let Some(url) = super::notes::url_of_shortcut(path) {
            self.open_saved_tab(None, cx);
            self.begin_saved_editor(SavedKind::Website, None, Some(url), window, cx);
            self.set_saved_draft_about(about, window, cx);
            return true;
        }
        if !super::gallery::is_image_file(path) {
            return false;
        }
        self.open_saved_tab(None, cx);
        self.begin_saved_editor(
            SavedKind::Picture,
            None,
            Some(path.to_string_lossy().into_owned()),
            window,
            cx,
        );
        self.set_saved_draft_about(about, window, cx);
        true
    }

    pub(super) fn open_saved_tab(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        self.home.saved = self.vault.saved_items();
        self.rebuild_saved_entries();
        if let Some(id) = id {
            self.saved.selected = Some(id.to_owned());
            // Something picked by name shows whatever was filtered before.
            self.saved.index = 0;
            self.saved.about = None;
        }
        self.saved.confirm_remove = None;
        self.active_page = ActivePage::Saved;
        self.search_open = false;
        self.inbox_open = false;
        self.profile_add_open = false;
        self.ensure_saved_thumbs(cx);
        self.read_clips(cx);
        cx.notify();
    }

    pub(super) fn rebuild_saved_entries(&mut self) {
        let profile_titles: std::collections::HashMap<&str, String> = self
            .profiles_cache
            .iter()
            .map(|p| (p.name.as_str(), p.title()))
            .collect();
        self.saved.entries = self
            .home
            .saved
            .iter()
            .map(|note| {
                let about_heading = match note.about() {
                    Some(Target::Profile(p)) => (
                        false,
                        profile_titles
                            .get(p.as_str())
                            .cloned()
                            .unwrap_or_else(|| self.vault.profile_title(&p)),
                    ),
                    Some(Target::Project(p)) => (
                        false,
                        self.projects_cache
                            .iter()
                            .find(|x| x.name == p)
                            .map_or(p, |x| x.title()),
                    ),
                    _ => (true, "Other".into()),
                };
                let parts = self.vault.note_parts(note);
                let first_image = parts
                    .iter()
                    .flat_map(|part| part.images.iter())
                    .next()
                    .cloned();
                let thumb_path = first_image
                    .as_ref()
                    .map(|p| self.thumbs.lookup(p).unwrap_or_else(|| p.clone()));
                let by_label = display_author(note.by());
                SavedEntryView {
                    note: note.clone(),
                    about_heading,
                    parts,
                    first_image,
                    thumb_path,
                    by_label,
                }
            })
            .collect();
        if let Some(ref sel) = self.saved.selected
            && !self.saved.entries.iter().any(|e| &e.note.id == sel)
            && self.selected_clip().is_none()
        {
            self.saved.selected = None;
        }
        if let Some(ref cid) = self.saved.confirm_remove
            && !self.saved.entries.iter().any(|e| &e.note.id == cid)
            && self.selected_clip().is_none()
        {
            self.saved.confirm_remove = None;
        }
    }

    /// The small copy of a saved thing's picture.
    pub(super) fn saved_picture(&self, id: &str) -> Option<PathBuf> {
        let entry = self.saved.entries.iter().find(|e| e.note.id == id)?;
        entry.thumb_path.clone()
    }

    /// A saved picture's own file, or a website's screenshot.
    pub(super) fn saved_file(&self, id: &str) -> Option<PathBuf> {
        let entry = self.saved.entries.iter().find(|e| e.note.id == id)?;
        entry.first_image.clone()
    }

    /// A saved website's address.
    pub(super) fn saved_url(&self, id: &str) -> Option<String> {
        let entry = self.saved.entries.iter().find(|e| e.note.id == id)?;
        entry.note.saved_url()
    }

    pub(super) fn saved_name(&self, id: &str) -> Option<String> {
        let entry = self.saved.entries.iter().find(|e| e.note.id == id)?;
        Some(entry.note.title())
    }

    pub(super) fn newest_saved_picture(&self) -> Option<PathBuf> {
        let newest = self
            .saved
            .entries
            .iter()
            .filter(|e| e.note.saved_kind() == Some(SavedKind::Picture))
            .max_by(|a, b| a.note.id.cmp(&b.note.id))?;
        newest.thumb_path.clone()
    }

    /// Starts decoding Saved's small pictures without showing them, so the page opens whole.
    /// Only small copies already made: a full photo isn't worth holding for a page not open.
    pub(super) fn warm_saved(&mut self, cx: &mut Context<Self>) {
        const WARM: usize = 48;
        if self.saved.entries.is_empty() {
            self.home.saved = self.vault.saved_items();
            self.rebuild_saved_entries();
        }
        let small: Vec<PathBuf> = self
            .saved
            .entries
            .iter()
            .take(WARM)
            .filter_map(|e| e.thumb_path.clone())
            .collect();
        crate::pictures::warm(small, cx);
    }

    pub(super) fn ensure_saved_thumbs(&mut self, cx: &mut Context<Self>) {
        let missing: Vec<PathBuf> = self
            .saved
            .entries
            .iter()
            .filter_map(|e| {
                let img = e.first_image.as_ref()?;
                let cur = e.thumb_path.as_ref()?;
                (cur == img && img.is_file()).then(|| img.clone())
            })
            .collect();
        if missing.is_empty() {
            return;
        }
        self.saved.thumb_gen += 1;
        let generation = self.saved.thumb_gen;
        let thumbs = self.thumbs.clone();
        cx.spawn(async move |this, cx| {
            let built = cx
                .background_executor()
                .spawn(async move { thumbs.ensure_all(&missing) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.saved.thumb_gen == generation {
                    for entry in &mut view.saved.entries {
                        if let Some(ref img) = entry.first_image
                            && let Some(t) = built.get(img)
                        {
                            entry.thumb_path = Some(t.clone());
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn refresh_saved_media(&mut self, cx: &mut Context<Self>) {
        self.rebuild_saved_entries();
        self.find_covers(cx);
        if self.active_page == ActivePage::Gallery {
            self.ensure_gallery_thumbs(cx);
        } else if self.active_page == ActivePage::Saved {
            self.ensure_saved_thumbs(cx);
        }
        self.recent = self.vault.recent_notes(super::RECENT);
        cx.notify();
    }

    fn selected_saved(&self) -> Option<&SavedEntryView> {
        let selected = if self.active_page == ActivePage::Gallery {
            self.selected_photo()
                .filter(|p| p.is_saved)
                .map(|p| p.item_id)
        } else {
            self.saved.selected.clone()
        }?;
        self.saved
            .entries
            .iter()
            .find(|entry| entry.note.id == selected)
    }

    /// What the wall shows, newest first.
    fn shown_saved(&self) -> Vec<&SavedEntryView> {
        let about = self.saved.about.as_ref();
        let mut shown: Vec<&SavedEntryView> = self
            .saved
            .entries
            .iter()
            .filter(|e| match self.saved.index {
                1 => e.note.saved_kind() == Some(SavedKind::Picture),
                2 => e.note.saved_kind() == Some(SavedKind::Website),
                3 => false,
                _ => true,
            })
            .filter(|e| about.is_none_or(|a| &e.about_heading.1 == a))
            .filter(|e| self.saved.words.is_empty() || matches(&self.saved.words, &all_words(e)))
            .collect();
        shown.sort_by(|a, b| b.note.id.cmp(&a.note.id));
        shown
    }

    /// The wall: what's saved, and the recordings among it by when they were made. Clips
    /// aren't about anything, so picking a profile or project leaves them out.
    fn wall_tiles(&self) -> Vec<WallTile> {
        let saved = self.shown_saved();
        let clips = match self.saved.index {
            3 => self.clip_tiles(),
            0 if self.saved.about.is_none() => self.clip_tiles(),
            _ => Vec::new(),
        };
        let clips: Vec<(u64, WallTile)> = clips
            .into_iter()
            .filter(|(_, t)| match &t.face {
                TileFace::Picture { words, .. } => matches(&self.saved.words, words),
                _ => true,
            })
            .collect();
        if clips.is_empty() {
            return saved.into_iter().map(saved_tile).collect();
        }
        let when = |e: &SavedEntryView| {
            let created = e.note.created();
            created
                .and_then(|c| crate::model::parse_rfc3339_secs(&c))
                .unwrap_or(0)
        };
        let mut all: Vec<(u64, WallTile)> = saved
            .into_iter()
            .map(|e| (when(e), saved_tile(e)))
            .collect();
        all.extend(clips);
        super::clips::by_time(all)
    }

    /// What the wall shows, in its order.
    pub(super) fn saved_ids(&self) -> Vec<String> {
        self.wall_tiles().into_iter().map(|t| t.id).collect()
    }

    /// The newest picture kept about a place, and everything else kept about it.
    pub(super) fn saved_about(&self, target: &Target) -> (Option<Hero>, Vec<WallTile>) {
        let mut about: Vec<&SavedEntryView> = self
            .saved
            .entries
            .iter()
            .filter(|e| e.note.about().as_ref() == Some(target))
            .collect();
        about.sort_by(|a, b| b.note.id.cmp(&a.note.id));
        let first = about
            .iter()
            .position(|e| e.note.saved_kind() == Some(SavedKind::Picture));
        let hero = first.map(|i| about.remove(i)).and_then(|e| {
            let path = e.first_image.clone()?;
            Some(Hero {
                id: e.note.id.clone(),
                name: e.note.title(),
                shape: crate::thumbs::shape(e.thumb_path.as_ref().unwrap_or(&path)),
                path,
            })
        });
        (hero, about.into_iter().map(saved_tile).collect())
    }

    /// Finds what stands for each place and makes its small copies, off the window's thread.
    pub(super) fn find_covers(&mut self, cx: &mut Context<Self>) {
        self.saved.covers_gen += 1;
        let generation = self.saved.covers_gen;
        let (vault, thumbs) = (self.vault.clone(), self.thumbs.clone());
        let (profiles, saved) = (self.profiles_cache.clone(), self.home.saved.clone());
        let before = self.saved.covers.clone();
        cx.spawn(async move |this, cx| {
            let covers = cx
                .background_executor()
                .spawn(async move {
                    let covers = covers_now(&vault, &thumbs, &profiles, &saved);
                    if covers != before {
                        keep_covers(&vault, &thumbs, &covers);
                    }
                    covers
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.saved.covers_gen == generation && view.saved.covers != covers {
                    view.set_covers(covers);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The covers there were the last time, until the ones of now are found.
    pub(super) fn remember_covers(&mut self) {
        self.set_covers(last_covers(&self.vault, &self.thumbs));
    }

    fn set_covers(&mut self, covers: PlaceCovers) {
        self.saved.side_covers = covers
            .iter()
            .map(|(place, c)| {
                let cover = Cover {
                    pictures: c.pictures.iter().map(|p| p.square.clone()).collect(),
                    wide: c.pictures.iter().map(|p| p.wide.clone()).collect(),
                    count: c.count,
                    word: if place.starts_with("profile:") {
                        "reference"
                    } else {
                        "picture"
                    },
                };
                (place.clone(), Rc::new(cover))
            })
            .collect();
        self.saved.covers = covers;
    }

    /// What stands for a place in the sidebar.
    pub(super) fn place_cover(&self, target: &Target) -> Option<Rc<Cover>> {
        self.saved.side_covers.get(&target.to_string()).cloned()
    }

    /// How many references a profile has of its own: not those of one inside it, whose
    /// pictures it may be shown by.
    pub(super) fn reference_count(&self, p: &Profile) -> usize {
        let own = p.references.len();
        let seen = self.saved.covers.get(&format!("profile:{}", p.name));
        match seen {
            Some(c) if own > 0 || p.children.is_empty() => own.max(c.count),
            _ => own,
        }
    }

    /// Small copies of the pictures that stand for a place, up to three, for its tile: its
    /// references first. Until those are found, the newest kept about it.
    pub(super) fn place_pictures(&self, target: &Target) -> Vec<PathBuf> {
        if let Some(c) = self.saved.covers.get(&target.to_string()) {
            let cards = c.pictures.iter().take(3);
            return cards.map(|p| p.card.clone()).collect();
        }
        let mut about: Vec<&SavedEntryView> = self
            .saved
            .entries
            .iter()
            .filter(|e| {
                e.note.saved_kind() == Some(SavedKind::Picture)
                    && e.note.about().as_ref() == Some(target)
            })
            .collect();
        about.sort_by(|a, b| b.note.id.cmp(&a.note.id));
        about
            .into_iter()
            .filter_map(|e| e.thumb_path.clone().or_else(|| e.first_image.clone()))
            .take(3)
            .collect()
    }

    pub(super) fn open_saved_image(&self) -> Option<PathBuf> {
        self.clip_picture()
            .or_else(|| self.selected_saved()?.first_image.clone())
    }

    pub(super) fn close_saved(&mut self) {
        self.saved.selected = None;
        self.saved.confirm_remove = None;
    }

    pub(super) fn step_saved(&mut self, delta: isize, cx: &mut Context<Self>) {
        let ids = self.saved_ids();
        let n = ids.len();
        if n == 0 {
            return;
        }
        let next = match self
            .saved
            .selected
            .as_deref()
            .and_then(|id| ids.iter().position(|x| x == id))
        {
            Some(i) => ((i as isize + delta).rem_euclid(n as isize)) as usize,
            None => 0,
        };
        self.saved.selected = Some(ids[next].clone());
        self.saved.confirm_remove = None;
        self.look_at_clip(cx);
        cx.notify();
    }

    pub(super) fn begin_saved_editor(
        &mut self,
        kind: SavedKind,
        original: Option<Note>,
        input: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saved.has_draft() {
            return;
        }
        let editor = self.saved_editor(kind, original, input, window, cx);
        self.saved.editor = Some(editor);
        cx.notify();
    }

    /// A form, empty or holding a saved thing to edit, with its first field focused.
    fn saved_editor(
        &self,
        kind: SavedKind,
        original: Option<Note>,
        input: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SavedEditor {
        let make =
            |value: String, hint: &'static str, window: &mut Window, cx: &mut Context<Self>| {
                cx.new(|cx| {
                    let mut input = InputState::new(window, cx).placeholder(hint);
                    input.set_value(value, window, cx);
                    input
                })
            };
        let title = original.as_ref().map(Note::title).unwrap_or_default();
        let about = original
            .as_ref()
            .and_then(Note::about)
            .map(|target| target.to_string());
        let body = original.as_ref().map(Note::saved_note).unwrap_or_default();
        let kind = original.as_ref().and_then(Note::saved_kind).unwrap_or(kind);
        let address = input
            .or_else(|| original.as_ref().and_then(Note::saved_url))
            .unwrap_or_default();
        let address_input = make(address, address_placeholder(kind), window, cx);
        let title_input = make(title, "Title (optional)", window, cx);
        if original.is_some() {
            title_input.update(cx, |s, cx| s.focus(window, cx));
        } else {
            address_input.update(cx, |s, cx| s.focus(window, cx));
        }
        let body_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .auto_grow(1, 8)
                .placeholder("Note (optional)");
            input.set_value(body, window, cx);
            input
        });
        let mut editor = SavedEditor {
            kind,
            address: address_input,
            screenshot_path: make(String::new(), "Screenshot file (optional)", window, cx),
            title: title_input,
            body: body_input,
            start_about: about.clone(),
            about,
            original,
            error: None,
            conflict: false,
            pasted: None,
            start: Default::default(),
        };
        editor.start = editor.values(cx);
        editor
    }

    /// Puts the open form away: kept as a draft when it has edits, let go when it hasn't.
    fn put_saved_form_away(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.saved.editor.take()
            && editor.edited(cx)
        {
            self.saved.drafts.push(editor);
        }
    }

    /// Everything, Pictures or Websites. A form for the other kind gives way at once to an
    /// empty one; if it had edits it's kept as a draft to go back to.
    pub(super) fn switch_saved_mode(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.saved.index = index;
        self.close_saved();
        if let (Some(want), Some(editor)) = (kind_for_mode(index), &self.saved.editor)
            && editor.kind != want
        {
            self.put_saved_form_away(cx);
            let fresh = self.saved_editor(want, None, None, window, cx);
            self.saved.editor = Some(fresh);
        }
        cx.notify();
    }

    /// Back to a kept draft. The form that was open is kept in its turn if it had edits.
    fn resume_saved_draft(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if i >= self.saved.drafts.len() {
            return;
        }
        let draft = self.saved.drafts.remove(i);
        self.put_saved_form_away(cx);
        if self.saved.index != 0 {
            self.saved.index = if draft.kind == SavedKind::Picture {
                1
            } else {
                2
            };
        }
        self.close_saved();
        let first = if draft.original.is_some() {
            &draft.title
        } else {
            &draft.address
        };
        first.update(cx, |s, cx| s.focus(window, cx));
        self.saved.editor = Some(draft);
        cx.notify();
    }

    fn discard_saved_draft(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.saved.drafts.len() {
            self.saved.drafts.remove(i);
            cx.notify();
        }
    }

    fn browse_saved_image(
        &mut self,
        for_screenshot: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.file_picker_allowed || self.saved.editor.is_none() {
            return;
        }
        let reply = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(if for_screenshot {
                "Choose a screenshot".into()
            } else {
                "Choose a picture".into()
            }),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = reply.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |view, window, cx| {
                let Some(editor) = &mut view.saved.editor else {
                    return;
                };
                let value = path.to_string_lossy().into_owned();
                if for_screenshot {
                    editor
                        .screenshot_path
                        .update(cx, |s, cx| s.set_value(value, window, cx));
                } else {
                    editor.pasted = None;
                    editor
                        .address
                        .update(cx, |s, cx| s.set_value(value, window, cx));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reload_saved_edit_latest(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.saved.editor else {
            return;
        };
        let Some(id) = editor.original.as_ref().map(|n| n.id.clone()) else {
            editor.conflict = false;
            editor.error = None;
            cx.notify();
            return;
        };
        match self.vault.find_note(&format!("id:{id}")) {
            Ok(latest) => {
                editor.original = Some(latest);
                editor.conflict = false;
                editor.error = None;
                self.push_toast(
                    "Loaded the latest version. Click Save to apply your changes.".into(),
                    None,
                    None,
                    cx,
                );
            }
            Err(_) => {
                editor.original = None;
                editor.conflict = false;
                editor.error = Some(
                    "That saved item was removed. Click Save to save your draft as new.".into(),
                );
            }
        }
        cx.notify();
    }

    pub(super) fn dismiss_saved(&mut self, cx: &mut Context<Self>) -> bool {
        // Escape never loses typing: a form with edits is kept as a draft.
        if self.saved.editor.is_some() {
            self.put_saved_form_away(cx);
            cx.notify();
            return true;
        }
        if self.saved.selected.take().is_some() {
            self.saved.confirm_remove = None;
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn save_from_editor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.saved.editor else {
            return;
        };
        let address = editor.address.read(cx).value().trim().to_string();
        let title = editor.title.read(cx).value().to_string();
        let body = editor.body.read(cx).value().to_string();
        let about = editor.about.clone();
        let kind = editor.kind;
        let result = if let Some(original) = &editor.original {
            let url =
                (original.saved_kind() == Some(SavedKind::Website)).then_some(address.as_str());
            self.vault
                .edit_saved(original, &title, &body, about.as_deref(), url)
        } else {
            let picture = kind == SavedKind::Picture;
            self.vault.save_item(NewSaved {
                title: Some(title),
                body,
                about,
                share: Some(false),
                image: if let Some(image) = &editor.pasted {
                    Some(ImageInput::Bytes(image.to_vec()))
                } else {
                    let path = if picture {
                        address.clone()
                    } else {
                        editor.screenshot_path.read(cx).value().trim().to_string()
                    };
                    (!path.is_empty()).then(|| ImageInput::Path(PathBuf::from(path)))
                },
                url: (!picture).then_some(address),
            })
        };
        match result {
            Ok(saved) => {
                self.saved.index = 0;
                self.saved.about = None;
                self.saved.editor = None;
                self.saved.selected = Some(saved.id.clone());
                self.saved_write(Ok(saved), cx);
            }
            Err(inline_core::Error::Conflict(msg)) => {
                if let Some(editor) = &mut self.saved.editor {
                    editor.error = Some(msg);
                    editor.conflict = true;
                }
                self.reload_from_vault(cx);
                cx.notify();
            }
            Err(error) => {
                if let Some(editor) = &mut self.saved.editor {
                    editor.error = Some(error.to_string());
                    editor.conflict = false;
                }
                cx.notify();
            }
        }
    }

    pub(super) fn remove_saved_click(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.active_page == ActivePage::Gallery {
            self.remove_selected_photo(cx);
            return;
        }
        if self.saved.confirm_remove.as_deref() != Some(id) {
            let owned = id.to_string();
            self.saved.confirm_remove = Some(owned.clone());
            cx.notify();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(theme::REMOVE_CONFIRM_MS))
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view.saved.confirm_remove.as_deref() == Some(owned.as_str()) {
                        view.saved.confirm_remove = None;
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        }
        self.saved.confirm_remove = None;
        let ids = self.saved_ids();
        let next_sel = ids.iter().position(|x| x == id).and_then(|i| {
            let rem: Vec<&String> = ids.iter().filter(|x| x.as_str() != id).collect();
            rem.get(i).or_else(|| rem.last()).map(|s| (*s).clone())
        });
        if self.remove_clip(id, cx) {
            self.saved.selected = next_sel;
            self.look_at_clip(cx);
            return;
        }
        let result = self.vault.archive_note(&format!("id:{id}"), true);
        if result.is_ok() {
            self.saved.selected = next_sel;
        }
        self.saved_write(result, cx);
    }

    pub(super) fn saved_write(
        &mut self,
        result: inline_core::Result<Saved>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(saved) => {
                if saved.op.is_some() {
                    self.reload_from_vault(cx);
                }
                self.push_toast(
                    saved.message,
                    saved.op.as_ref().map(|_| "Undo".into()),
                    saved.op,
                    cx,
                );
            }
            Err(error) => self.push_toast(error.to_string(), None, None, cx),
        }
    }

    pub(super) fn render_saved(&self, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.theme_mode.palette();
        let recordings = self.saved.index == 3;
        let mut modes: Vec<SharedString> =
            vec!["Everything".into(), "Pictures".into(), "Websites".into()];
        if recordings || self.has_recordings() {
            modes.push("Recordings".into());
        }
        let switch = Segmented::new("saved-modes", modes, self.saved.index, pal)
            .keyboard()
            .on_select(cx.listener(|this, index: &usize, window, cx| {
                this.switch_saved_mode(*index, window, cx)
            }));
        let mut top = PageTop::new(pal, "Saved").beside(switch);
        let abouts: std::collections::BTreeSet<(bool, &str)> = self
            .saved
            .entries
            .iter()
            .map(|e| (e.about_heading.0, e.about_heading.1.as_str()))
            .collect();
        if abouts.len() > 1 && !recordings {
            for (i, (_, name)) in abouts.into_iter().enumerate() {
                let on = self.saved.about.as_deref() == Some(name);
                let pick = (!on).then(|| name.to_string());
                top = top.beside(
                    Button::new(
                        gpui::ElementId::NamedInteger("saved-about".into(), i as u64),
                        name.to_string(),
                        pal,
                    )
                    .kind(ButtonKind::Quiet)
                    .selected(on)
                    .keyboard()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.saved.about = pick.clone();
                        this.close_saved();
                        cx.notify();
                    })),
                );
            }
        }
        let tiles = self.wall_tiles();
        if !tiles.is_empty() {
            top = top.child(self.select_button(cx));
        }
        let top = if recordings {
            top.when(self.recorder_on(), |top| {
                top.child(
                    Button::new("record-saved", "Record", pal)
                        .keyboard()
                        .kind(ButtonKind::Main)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_plugin(crate::first_party::recorder::ID, cx)
                        })),
                )
            })
        } else {
            top.child(
                Button::new("add-saved", "Add", pal)
                    .keyboard()
                    .kind(ButtonKind::Main)
                    .on_click(cx.listener(|this, _, window, cx| {
                        let kind = if this.saved.index == 1 {
                            SavedKind::Picture
                        } else {
                            SavedKind::Website
                        };
                        this.begin_saved_editor(kind, None, None, window, cx)
                    })),
            )
        };
        let mut out = vec![top.into_any_element()];
        if let Some(bar) = self.render_saved_drafts(cx) {
            out.push(at_the_edges(bar).into_any_element());
        }
        if let Some(editor) = &self.saved.editor {
            out.push(at_the_edges(self.render_saved_form(editor, cx)).into_any_element());
        }
        if !wide
            && self.saved.editor.is_none()
            && let Some(detail) = self.render_saved_detail(false, cx)
        {
            out.push(at_the_edges(detail).into_any_element());
            return page_stack(out);
        }
        if tiles.is_empty() && self.saved.editor.is_none() {
            out.push(
                at_the_edges(empty_state(
                    if !self.saved.words.is_empty() {
                        "Nothing here has those words. Try fewer."
                    } else if recordings {
                        "Nothing here yet. What you record with the Recorder shows up here."
                    } else {
                        "Nothing here yet. Drop a picture, paste a picture or a link with Ctrl+V, or use Add."
                    },
                    pal,
                ))
                .into_any_element(),
            );
        }
        let select: StrHandler = Rc::new(cx.listener(|this, id: &str, window, cx| {
            if let Some(clip) = clip_file(id) {
                let at = clip_address(&clip);
                this.go_to(&at, How::Here, window, cx);
                return;
            }
            this.saved.selected = Some(id.to_string());
            this.saved.confirm_remove = None;
            cx.notify();
        }));
        out.push(
            Wall::new(pal, tiles)
                .on_select(select)
                .on_menu(self.item_menu_handler(cx))
                .picking(self.picking(cx))
                .into_any_element(),
        );
        page_stack(out)
    }

    /// Drafts put away with edits in them: go back to one, or let it go.
    fn render_saved_drafts(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.saved.drafts.is_empty() {
            return None;
        }
        let pal = self.theme_mode.palette();
        let rows: Vec<AnyElement> = self
            .saved
            .drafts
            .iter()
            .enumerate()
            .map(|(i, d)| {
                saved_row(
                    vec![saved_muted(d.label(cx), pal)],
                    vec![
                        Button::new(
                            gpui::ElementId::NamedInteger("saved-draft-back".into(), i as u64),
                            "Back to it",
                            pal,
                        )
                        .kind(ButtonKind::Quiet)
                        .keyboard()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.resume_saved_draft(i, window, cx)
                        }))
                        .into_any_element(),
                        Button::new(
                            gpui::ElementId::NamedInteger("saved-draft-discard".into(), i as u64),
                            "Discard",
                            pal,
                        )
                        .kind(ButtonKind::Quiet)
                        .keyboard()
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.discard_saved_draft(i, cx)),
                        )
                        .into_any_element(),
                    ],
                )
            })
            .collect();
        Some(crate::components::saved::saved_column(rows))
    }

    /// The Add or Edit form: the website or picture first, then what's optional, kept small.
    fn render_saved_form(&self, editor: &SavedEditor, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.theme_mode.palette();
        let mut fields = Vec::new();
        // Everything adds either kind, so the form says which; Pictures and Websites decide.
        if editor.original.is_none() && kind_for_mode(self.saved.index).is_none() {
            fields.push(saved_actions(vec![
                Segmented::new(
                    "saved-editor-kind",
                    vec!["Website".into(), "Picture".into()],
                    usize::from(editor.kind == SavedKind::Picture),
                    pal,
                )
                .keyboard()
                .on_select(cx.listener(|this, idx: &usize, window, cx| {
                    if let Some(editor) = &mut this.saved.editor {
                        editor.kind = if *idx == 0 {
                            SavedKind::Website
                        } else {
                            SavedKind::Picture
                        };
                        let hint = address_placeholder(editor.kind);
                        editor
                            .address
                            .update(cx, |s, cx| s.set_placeholder(hint, window, cx));
                        editor.error = None;
                        cx.notify();
                    }
                }))
                .into_any_element(),
            ]));
        }
        // First: the website or the picture.
        if let Some(pasted) = &editor.pasted {
            fields.push(saved_pasted_preview(pasted.preview(), pal));
            fields.push(saved_actions(vec![saved_button_kind(
                "clear-pasted-saved",
                "Use a file instead",
                ButtonKind::Quiet,
                pal,
                cx.listener(|this, _, _, cx| {
                    if let Some(editor) = &mut this.saved.editor {
                        editor.pasted = None;
                        cx.notify();
                    }
                }),
            )]));
        } else if editor.original.is_none() || editor.kind == SavedKind::Website {
            let mut beside = Vec::new();
            if editor.kind == SavedKind::Picture && self.file_picker_allowed {
                beside.push(saved_button_kind(
                    "browse-saved-picture",
                    "Choose\u{2026}",
                    ButtonKind::Quiet,
                    pal,
                    cx.listener(|this, _, window, cx| this.browse_saved_image(false, window, cx)),
                ));
            }
            fields.push(saved_row(
                vec![saved_compact(&editor.address, false, pal)],
                beside,
            ));
        }
        // Then what's optional, two to a row.
        let mut details = vec![saved_compact(&editor.title, false, pal)];
        if editor.kind == SavedKind::Website && editor.original.is_none() && editor.pasted.is_none()
        {
            details.push(saved_compact(&editor.screenshot_path, false, pal));
        }
        fields.push(saved_row(details, Vec::new()));
        fields.push(saved_compact(&editor.body, true, pal));
        // About: one pick of a profile or project; the picked one again takes it off.
        let mut places: Vec<(String, String)> = self
            .page
            .switcher
            .iter()
            .map(|p| (format!("profile:{}", p.name), p.title.clone()))
            .collect();
        places.extend(
            self.projects_cache
                .iter()
                .map(|p| (format!("project:{}", p.name), p.title())),
        );
        if let Some(a) = &editor.about
            && !places.iter().any(|(t, _)| t == a)
        {
            places.push((a.clone(), a.clone()));
        }
        if !places.is_empty() {
            let mut pills = vec![div_label("About", pal)];
            for (i, (target, title)) in places.into_iter().enumerate() {
                let on = editor.about.as_deref() == Some(target.as_str());
                pills.push(
                    Button::new(
                        gpui::ElementId::NamedInteger("saved-about-pick".into(), i as u64),
                        SharedString::from(title),
                        pal,
                    )
                    .kind(ButtonKind::Quiet)
                    .selected(on)
                    .keyboard()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(editor) = &mut this.saved.editor {
                            editor.about = (!on).then(|| target.clone());
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
                );
            }
            fields.push(saved_actions(pills));
        }
        if let Some(error) = &editor.error {
            fields.push(saved_error(error.clone(), pal));
        }
        let edited = editor.edited(cx);
        let mut actions = vec![
            saved_button_kind(
                "commit-saved",
                "Save",
                ButtonKind::Main,
                pal,
                cx.listener(|this, _, _, cx| this.save_from_editor(cx)),
            ),
            // With edits in it, letting the form go is said plainly.
            saved_button_kind(
                if edited {
                    "discard-saved"
                } else {
                    "cancel-saved"
                },
                if edited { "Discard" } else { "Cancel" },
                ButtonKind::Quiet,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.saved.editor = None;
                    cx.notify();
                }),
            ),
        ];
        if editor.conflict {
            actions.insert(
                1,
                saved_button(
                    "reload-saved-latest",
                    "Reload latest",
                    pal,
                    cx.listener(|this, _, _, cx| this.reload_saved_edit_latest(cx)),
                ),
            );
        }
        fields.push(saved_actions(actions));
        saved_surface(pal, fields)
    }

    pub(super) fn render_saved_detail(
        &self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.active_page == ActivePage::Saved && self.selected_clip().is_some() {
            return self.render_clip_detail(wide, cx);
        }
        let view = self.selected_saved()?;
        let entry = &view.note;
        let pal = self.theme_mode.palette();
        let id = entry.id.clone();
        let item = entry.clone();
        let in_gallery = self.active_page == ActivePage::Gallery;
        let confirming = if in_gallery {
            self.gallery.confirm_remove
        } else {
            self.saved.confirm_remove.as_deref() == Some(id.as_str())
        };
        let mut detail = Vec::new();
        for (idx, part) in view.parts.iter().enumerate() {
            for (img_idx, image) in part.images.iter().enumerate() {
                // The viewer has the first one, large.
                if wide && view.first_image.as_ref() == Some(image) {
                    continue;
                }
                let open_path = image.clone();
                detail.push(saved_picture(
                    format!("saved-pic-{id}-{idx}-{img_idx}"),
                    image.clone(),
                    pal,
                    Some(Box::new(cx.listener(move |this, _, _, cx| {
                        if let Err(error) = crate::platform::open_in_external_editor(&open_path) {
                            this.push_toast(error, None, None, cx);
                        }
                    }))),
                ));
            }
        }
        // Your words come first, then what it's called.
        let words: Vec<String> = view
            .parts
            .iter()
            .filter(|p| !p.text.trim().is_empty())
            .map(|p| p.text.trim().to_string())
            .collect();
        if words.is_empty() {
            detail.push(saved_detail_title(entry.title(), pal));
        } else {
            let words = words.join("\n");
            detail.push(saved_detail_title(format!("\u{201c}{words}\u{201d}"), pal));
            detail.push(saved_text(entry.title(), pal));
        }
        if let Some(url) = entry.saved_url() {
            let link_url = url.clone();
            detail.push(saved_url_link(
                format!("saved-url-{id}"),
                url.clone(),
                pal,
                Box::new(cx.listener(move |this, _, _, cx| {
                    if let Err(error) = crate::platform::open_url(&link_url) {
                        this.push_toast(error, None, None, cx);
                    }
                })),
            ));
        }
        detail.push(saved_muted(
            if view.about_heading.0 {
                format!("Saved by {}.", view.by_label)
            } else {
                format!(
                    "Saved by {}, about {}.",
                    view.by_label, view.about_heading.1
                )
            },
            pal,
        ));
        let mut primary_actions = Vec::new();
        if let Some(url) = entry.saved_url() {
            primary_actions.push(saved_button(
                "open-site",
                "Open in browser",
                pal,
                cx.listener(move |this, _, _, cx| {
                    if let Err(error) = crate::platform::open_url(&url) {
                        this.push_toast(error, None, None, cx);
                    }
                }),
            ));
        }
        if self.clipboard_allowed
            && entry.saved_kind() == Some(SavedKind::Picture)
            && let Some(path) = view.first_image.clone()
        {
            primary_actions.push(saved_button(
                "copy-saved-image",
                "Copy picture",
                pal,
                cx.listener(move |this, _, _, cx| {
                    if let Some(image) = crate::clipboard::ClipboardTracker::from_file(&path) {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image.preview()));
                        this.push_toast("Copied picture.".into(), None, None, cx);
                    }
                }),
            ));
        }
        let code_of = id.clone();
        primary_actions.push(
            Button::new("copy-saved-id", crate::components::copy_id_label(&id), pal)
                .keyboard()
                .on_click(cx.listener(move |this, _, _, cx| this.copy_id(&code_of, cx)))
                .into_any_element(),
        );
        if !primary_actions.is_empty() {
            detail.push(saved_actions(primary_actions));
        }
        let share_id = id.clone();
        let share_hint = if entry.is_shared() {
            "Agents can find it."
        } else {
            "Only you see it."
        };
        detail.push(saved_actions(vec![
            Segmented::new(
                "saved-share",
                vec!["Private".into(), "Shared".into()],
                usize::from(entry.is_shared()),
                pal,
            )
            .keyboard()
            .on_select(cx.listener(move |this, choice: &usize, _, cx| {
                let result = this
                    .vault
                    .set_note_share(&format!("id:{share_id}"), *choice == 1);
                this.saved_write(result, cx);
            }))
            .into_any_element(),
            saved_muted(share_hint.into(), pal),
        ]));
        let remove_id = id.clone();
        detail.push(saved_actions(vec![
            saved_button_kind(
                "edit-saved",
                "Edit or move",
                ButtonKind::Quiet,
                pal,
                cx.listener(move |this, _, window, cx| {
                    this.open_saved_tab(Some(&item.id), cx);
                    this.begin_saved_editor(
                        SavedKind::Picture,
                        Some(item.clone()),
                        None,
                        window,
                        cx,
                    );
                }),
            ),
            saved_button_kind(
                "remove-saved",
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
                cx.listener(move |this, _, _, cx| this.remove_saved_click(&remove_id, cx)),
            ),
        ]));
        let can_step = if in_gallery {
            self.page.photos.len() > 1
        } else {
            self.saved_ids().len() > 1
        };
        let on_prev = can_step.then(|| {
            Box::new(cx.listener(move |this, _, _, cx| {
                this.keyboard_focus = false;
                if in_gallery {
                    this.step_photo(-1, cx);
                } else {
                    this.step_saved(-1, cx);
                }
            })) as crate::components::ClickHandler
        });
        let on_next = can_step.then(|| {
            Box::new(cx.listener(move |this, _, _, cx| {
                this.keyboard_focus = false;
                if in_gallery {
                    this.step_photo(1, cx);
                } else {
                    this.step_saved(1, cx);
                }
            })) as crate::components::ClickHandler
        });
        Some(
            SavedDetails {
                palette: pal,
                back_label: if in_gallery { "Gallery" } else { "Saved" }.into(),
                children: detail,
                can_step,
                on_prev,
                on_next,
                wide,
                on_close: Box::new(cx.listener(|this, _, _, cx| {
                    this.saved.selected = None;
                    this.saved.confirm_remove = None;
                    this.close_photo_panel(cx);
                    cx.notify();
                })),
            }
            .into_any_element(),
        )
    }
}

/// A saved thing on a wall: its picture, or a website's name.
/// A small muted word leading a row of choices.
fn div_label(text: &'static str, pal: theme::Palette) -> AnyElement {
    use gpui::{ParentElement, Styled};
    use theme::TextStyled;
    gpui::div()
        .pr(theme::s4())
        .text_token(theme::SMALL)
        .text_color(pal.muted)
        .child(text)
        .into_any_element()
}

fn saved_tile(e: &SavedEntryView) -> WallTile {
    let title = e.note.title();
    let text = e.note.saved_note();
    let site = e
        .note
        .saved_url()
        .map(|u| super::home::site_name(&u))
        .unwrap_or_default();
    let face = match &e.thumb_path {
        Some(path) => TileFace::Picture {
            plays: false,
            path: path.clone(),
            shape: crate::thumbs::shape(path),
            said: !text.is_empty(),
            under: match (text.is_empty(), site.is_empty()) {
                (false, _) => title.clone(),
                (true, false) => site,
                (true, true) if e.about_heading.0 => String::new(),
                (true, true) => e.about_heading.1.clone(),
            },
            words: if text.is_empty() { title } else { text },
            disliked: false,
            marks: e.first_image.clone(),
        },
        None => TileFace::Site { site, title, text },
    };
    WallTile {
        id: e.note.id.clone(),
        face,
    }
}
