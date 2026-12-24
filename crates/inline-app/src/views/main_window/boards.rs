//! Boards in the shell: the list, a board in a tab, the viewer
//! over a board, and boards on Home. The board itself is `components::BoardView`, an entity
//! of its own, so it keeps its place while another tab shows and draws nothing then.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui::{
    AnyElement, App, AppContext, Context, Entity, IntoElement, ParentElement, Styled, Subscription,
    Window, div,
};
use inline_core::{BoardSummary, NodeKind, Target, Thing, Vault};

use super::places::Named;
use super::shell::MenuPick;
use super::{ActivePage, MainWindow};
use crate::components::board;
use crate::components::things::{Thing as Tile, ThingCard, grid};
use crate::components::{
    BoardEvent, BoardView, Button, ButtonKind, How, Mini, PageHeader, Viewer, empty_state,
    guide_part, guide_width, picture_panel,
};
use crate::theme;
use crate::thumbs::ThumbCache;

/// How many boards Home shows, and how many things each draws at most.
pub(super) const ON_HOME: usize = 1;
const MINIS: usize = 240;
/// Of those, how many show their picture; the rest are plain tiles.
const MINI_PICTURES: usize = 24;
/// The Boards page puts two boards to a row while each can be at least this wide.
const BOARD_MIN_PX: f32 = 300.0;

/// A board as Home draws it.
#[derive(Clone)]
pub(super) struct HomeBoard {
    pub slug: String,
    pub title: String,
    pub minis: Vec<Mini>,
    /// The board's own shape, wide over tall, which its tile keeps.
    pub aspect: f32,
    stamp: Option<std::time::SystemTime>,
}
use crate::platform;
use crate::tabs::{Address, ProfileView};

#[derive(Default)]
pub(super) struct BoardsUi {
    /// Every board, most recently changed first.
    pub list: Vec<BoardSummary>,
    open: HashMap<String, (Entity<BoardView>, Subscription)>,
    /// The picture open over the board, and what it is.
    pub(super) viewer: Option<(PathBuf, Option<Thing>)>,
    /// The boards changed last, drawn small for Home.
    pub home: Vec<HomeBoard>,
    /// A map for Home is being drawn in the background.
    home_busy: bool,
    /// Each profile's or project's own board, by its place (`profile:ui`).
    place: HashMap<String, String>,
    /// A project shows its board under its cover instead of its Overview.
    pub(super) project_board: bool,
    /// The place board was asked for and is being opened, or couldn't be; asked again
    /// after the vault changes.
    place_asked: Option<String>,
    /// Boards in front most recently, newest first: the one before keeps its pictures.
    recent: Vec<String>,
    /// Where a board page was last drawn, so the next one opens already in place.
    page_bounds: Option<gpui::Bounds<gpui::Pixels>>,
}

/// Two boards to a row, big enough to see what's on them; one in a narrow window.
fn board_tile_px(width: f32) -> f32 {
    let cols = if width >= 2.0 * BOARD_MIN_PX + theme::PAPER_GAP_PX {
        2.0
    } else {
        1.0
    };
    (width - theme::PAPER_GAP_PX * (cols - 1.0)) / cols
}

impl MainWindow {
    pub(super) fn refresh_board_list(&mut self) {
        self.boards.list = self.vault.boards();
    }

    /// The board you were last on that's still there, else the first in the list.
    pub(super) fn last_board(&self) -> Option<String> {
        let there = |slug: &String| self.boards.list.iter().any(|b| &b.slug == slug);
        self.boards
            .recent
            .iter()
            .find(|s| there(s))
            .or_else(|| self.boards.list.first().map(|b| &b.slug))
            .cloned()
    }

    /// Draws Home's board maps again when the boards changed, in the background and only
    /// while Home is showing, so an edit on a board never waits for them.
    fn refresh_home_boards(&mut self, cx: &mut Context<Self>) {
        let shown = match self.active_page {
            ActivePage::Home => ON_HOME,
            // The Boards page shows them all, a profile's Boards and a project some of them.
            ActivePage::Boards | ActivePage::ProfileBoards | ActivePage::Project(_) => usize::MAX,
            _ => return,
        };
        if self.boards.home_busy {
            return;
        }
        let place = match &self.active_page {
            ActivePage::ProfileBoards => Some(format!("profile:{}", self.page.profile_name)),
            ActivePage::Project(name) => Some(format!("project:{name}")),
            _ => None,
        };
        let mine = |b: &&BoardSummary| place.is_none() || b.about == place;
        let is = |b: &BoardSummary, h: &HomeBoard| {
            h.slug == b.slug && h.stamp == b.modified && h.title == b.title
        };
        // Only the ones that changed since they were drawn last.
        let wanted: Vec<BoardSummary> = self
            .boards
            .list
            .iter()
            .filter(mine)
            .take(shown)
            .filter(|b| !self.boards.home.iter().any(|h| is(b, h)))
            .cloned()
            .collect();
        if wanted.is_empty() {
            return;
        }
        self.boards.home_busy = true;
        let vault = self.vault.clone();
        cx.spawn(async move |this, cx| {
            let home = cx
                .background_spawn(async move {
                    wanted
                        .iter()
                        .filter_map(|s| MainWindow::home_board(&vault, s))
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let there = &this.boards.list;
                this.boards.home.retain(|h| {
                    there.iter().any(|b| b.slug == h.slug) && !home.iter().any(|n| n.slug == h.slug)
                });
                this.boards.home.extend(home);
                this.boards.home_busy = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// A board drawn small: where its things sit, and small copies of its pictures. This runs
    /// off the main thread, so copies that are missing are made here; a board you've never
    /// opened still shows what's on it.
    fn home_board(vault: &Vault, s: &BoardSummary) -> Option<HomeBoard> {
        let b = vault.find_board(&s.slug).ok()?;
        let things = vault.board_things(&b);
        let (mid, small) = (ThumbCache::default(), ThumbCache::default().smaller());
        let shown: Vec<_> = b
            .nodes
            .iter()
            .filter(|n| n.kind != NodeKind::Arrow)
            .take(MINIS)
            .collect();
        let mut minis = Vec::new();
        let mut aspect = 1.6;
        if let Some((x0, y0, x1, y1)) = shown.first().map(|_| {
            shown
                .iter()
                .fold((i64::MAX, i64::MAX, i64::MIN, i64::MIN), |a, n| {
                    (
                        a.0.min(n.x),
                        a.1.min(n.y),
                        a.2.max(n.x + n.w),
                        a.3.max(n.y + n.h),
                    )
                })
        }) {
            // As fractions of the board's own bounds: the tile draws them in a box of the
            // board's shape, so they keep it whatever the tile's width.
            let (bw, bh) = ((x1 - x0).max(1) as f32, (y1 - y0).max(1) as f32);
            aspect = bw / bh;
            // Frames first so what's in them draws over them.
            let mut order = shown.clone();
            order.sort_by_key(|n| n.kind != NodeKind::Frame);
            let source = |n: &&inline_core::BoardNode| {
                n.item
                    .as_ref()
                    .and_then(|i| things.get(&i.to_ascii_uppercase()))
                    .and_then(|t| t.path.clone())
                    .filter(|_| matches!(n.kind, NodeKind::Picture | NodeKind::Gif))
            };
            let wanted: Vec<PathBuf> = order
                .iter()
                .take(MINI_PICTURES)
                .filter_map(source)
                .filter(|p| mid.lookup(p).is_none())
                .collect();
            small.ensure_all(&wanted);
            for (i, n) in order.into_iter().take(MINIS).enumerate() {
                let picture = source(&n)
                    .filter(|_| i < MINI_PICTURES)
                    .and_then(|p| small.lookup(&p).or_else(|| mid.lookup(&p)));
                minis.push(Mini {
                    x: (n.x - x0) as f32 / bw,
                    y: (n.y - y0) as f32 / bh,
                    w: (n.w as f32 / bw).max(0.01),
                    h: (n.h as f32 / bh).max(0.01),
                    picture,
                    frame: n.kind == NodeKind::Frame,
                    round: n.kind == NodeKind::Circle,
                });
            }
        }
        Some(HomeBoard {
            slug: s.slug.clone(),
            title: s.title.clone(),
            minis,
            aspect,
            stamp: s.modified,
        })
    }

    fn board_entity(
        &mut self,
        slug: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<BoardView> {
        if let Some((e, _)) = self.boards.open.get(slug) {
            return e.clone();
        }
        let pal = self.theme_mode.palette();
        let vault = self.vault.clone();
        let slug_owned = slug.to_string();
        let e = cx.new(|cx| BoardView::new(vault, slug_owned, pal, cx));
        let words = self.messages.words.clone();
        e.update(cx, |b, cx| b.set_previews(words, cx));
        let sub = cx.subscribe_in(&e, window, |this, _, ev: &BoardEvent, window, cx| {
            this.board_event(ev.clone(), window, cx);
        });
        self.boards.open.insert(slug.to_string(), (e.clone(), sub));
        e
    }

    /// Everything written on every open board, in its file.
    pub(super) fn finish_boards(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let open: Vec<_> = self.boards.open.values().map(|(e, _)| e.clone()).collect();
        for b in open {
            b.update(cx, |b, cx| b.finish(cx))?;
        }
        Ok(())
    }

    /// Opens a board, and says whether it's there to open.
    pub(super) fn open_board(
        &mut self,
        slug: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.boards.list.iter().any(|b| b.slug == slug) {
            self.refresh_board_list();
            if !self.boards.list.iter().any(|b| b.slug == slug) {
                self.push_toast("That board isn't there any more.".into(), None, None, cx);
                return false;
            }
        }
        self.leave_page_state();
        self.boards.viewer = None;
        let e = self.board_entity(slug, window, cx);
        let seed = self.boards.page_bounds;
        e.update(cx, |b, cx| {
            if let Some(at) = seed {
                b.seed(at, window, cx);
            }
            b.show(cx)
        });
        self.active_page = ActivePage::Board(slug.to_string());
        cx.notify();
        true
    }

    /// A new board, opened with its name ready to type over.
    pub(super) fn new_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_board_for(None, window, cx)
    }

    /// The same, as one more of a profile's or a project's (`profile:ui`).
    pub(super) fn new_board_for(
        &mut self,
        place: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let made = match &place {
            Some(p) => self.vault.new_board_beside("New board", p),
            None => self.vault.new_board("New board", None, None),
        };
        match made {
            Ok(b) => {
                self.refresh_board_list();
                self.go_to(&Address::Board(b.slug.clone()), How::Here, window, cx);
                self.start_rename(Named::Board(b.slug.clone()), window, cx);
                // Empty, so typing names it. Enter on nothing keeps "New board".
                if let Some(r) = &self.renaming {
                    r.input.update(cx, |s, cx| {
                        s.set_value("", window, cx);
                        s.set_placeholder(b.title.clone(), window, cx);
                    });
                }
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    /// Rename, sharing or Remove, from a board's right-click menu.
    pub(super) fn board_pick(
        &mut self,
        slug: &str,
        pick: MenuPick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match pick {
            MenuPick::Rename => self.start_rename(Named::Board(slug.into()), window, cx),
            MenuPick::Share(on) => match self.vault.set_board(slug, None, Some(on)) {
                Ok(b) => {
                    self.reload_boards(cx);
                    let said = if on {
                        format!("Agents can read {} and add to it.", b.title)
                    } else {
                        format!("{} is private now.", b.title)
                    };
                    self.push_toast(said, None, None, cx);
                }
                Err(e) => self.push_toast(e.to_string(), None, None, cx),
            },
            MenuPick::Remove => match self.vault.remove_board(slug) {
                Ok((b, op)) => {
                    if let Some((e, _)) = self.boards.open.remove(slug) {
                        e.update(cx, |b, cx| b.let_go(window, cx));
                    }
                    self.shell.tabs.forget(&Address::Board(slug.to_string()));
                    self.refresh_board_list();
                    self.show_tab(window, cx);
                    self.push_toast(
                        format!("Removed {}. Its pictures are still in Inline", b.title),
                        Some("Undo".into()),
                        Some(op),
                        cx,
                    );
                }
                Err(e) => self.push_toast(e.to_string(), None, None, cx),
            },
            _ => {}
        }
    }

    fn board_event(&mut self, ev: BoardEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            BoardEvent::Picture { path, thing } => {
                self.boards.viewer = Some((path, thing));
                cx.notify();
            }
            BoardEvent::Note(id) => self.go_to(&Address::Note(id), How::Here, window, cx),
            BoardEvent::Preview(id) => self.open_preview(&id, window, cx),
            BoardEvent::Website(url) => {
                if let Err(e) = platform::open_url(&url) {
                    self.push_toast(e, None, None, cx);
                }
            }
            BoardEvent::Place(about) => {
                let to = match Target::parse(&about) {
                    Ok(Target::Profile(p)) => Address::Profile(p, ProfileView::Guide),
                    Ok(Target::Project(p)) => Address::Project(p, false),
                    _ => return,
                };
                self.go_to(&to, How::Here, window, cx);
            }
            BoardEvent::Play(path) => {
                // Test runs never start another program.
                if !crate::first_party::allowed(cx).file_picker {
                    self.push_toast("Opens in your player.".into(), None, None, cx);
                } else if let Err(e) = platform::open_file(&path) {
                    self.push_toast(e, None, None, cx);
                }
            }
            BoardEvent::CopyId(id) => self.copy_id(&id, cx),
            BoardEvent::Copy(files) => self.copy_from_board(files, cx),
            BoardEvent::CopyWords(words) => {
                if self.clipboard_allowed {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(words));
                    board::copied_at(platform::clipboard_sequence());
                }
                self.push_toast("Copied.".into(), None, None, cx);
            }
            BoardEvent::CopyDrawn(n) => self.copy_drawn(n, cx),
            BoardEvent::Paste => {
                self.paste_on_board(window, cx);
            }
            BoardEvent::Say(s) => self.push_toast(s, None, None, cx),
            BoardEvent::Refocus => self.focus_handle.focus(window),
        }
    }

    /// Draws what's selected on the board in front as one picture, in the background, and
    /// puts it on the clipboard.
    fn copy_drawn(&mut self, n: usize, cx: &mut Context<Self>) {
        let sheet = self
            .front_board()
            .and_then(|b| b.update(cx, |b, _| b.take_sheet()));
        let Some(sheet) = sheet else {
            return;
        };
        // A test run draws it all the same, and leaves it in a file when it's told to.
        let allowed = self.clipboard_allowed;
        let test = std::env::var_os("INLINE_COPY_TO");
        let done = cx.background_spawn(async move {
            let d = board::draw_sheet(sheet)?;
            let png = d.png().ok_or("Couldn't make the picture.")?;
            if let Some(to) = test {
                std::fs::write(to, &png).map_err(|e| e.to_string())?;
            }
            if allowed {
                crate::clipboard::copy_picture(&png, d.width, d.height, &d.rgb)?;
                return Ok::<_, String>(Some(platform::clipboard_sequence()));
            }
            Ok(None)
        });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            let _ = this.update(cx, |this, cx| {
                let said = match done {
                    Ok(at) => {
                        if let Some(at) = at {
                            board::copied_at(at);
                        }
                        match n {
                            1 => "Copied.".to_string(),
                            n => format!("Copied {n} things as one picture."),
                        }
                    }
                    Err(e) => e,
                };
                this.push_toast(said, None, None, cx);
            });
        })
        .detach();
    }

    /// One picture is copied as you see it, with its marks; several, and videos, as files.
    pub(super) fn copy_from_board(&mut self, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        if !self.clipboard_allowed {
            return;
        }
        if let [one] = &files[..]
            && let Some(marks) = crate::marks::of(one).map(|m| m.marks.clone())
            && !marks.is_empty()
            && let Some(rel) = crate::marks::rel_of(one)
        {
            let vault = self.vault.clone();
            let png = cx.background_spawn(async move { vault.markup_png(&rel, &marks) });
            cx.spawn(async move |this, cx| {
                let png = png.await;
                let _ = this.update(cx, |this, cx| {
                    let said = match png {
                        Ok(bytes) => {
                            let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes);
                            cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
                            board::copied_at(platform::clipboard_sequence());
                            "Copied, with its marks.".into()
                        }
                        Err(e) => e.to_string(),
                    };
                    this.push_toast(said, None, None, cx);
                });
            })
            .detach();
            return;
        }
        let said = match files.len() {
            1 => "Copied.".to_string(),
            n => format!("Copied {n}."),
        };
        let done = cx.background_spawn(async move { crate::clipboard::copy_files(&files) });
        cx.spawn(async move |this, cx| {
            let said = done.await.err().unwrap_or(said);
            let _ = this.update(cx, |this, cx| {
                board::copied_at(platform::clipboard_sequence());
                this.push_toast(said, None, None, cx);
            });
        })
        .detach();
    }

    /// The list: your own boards, then the ones that belong to a profile or project.
    /// Every board, drawn small: your own, then the ones that belong to a profile or project.
    pub(super) fn render_boards_index(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let pal = self.theme_mode.palette();
        let drawn: HashMap<&str, &HomeBoard> = self
            .boards
            .home
            .iter()
            .map(|h| (h.slug.as_str(), h))
            .collect();
        let width = guide_width(window);
        let tile_px = board_tile_px(width);
        let tile = |b: &BoardSummary, cx: &mut Context<Self>| {
            let drawn = drawn.get(b.slug.as_str()).copied();
            self.board_tile(b, drawn, tile_px, cx)
        };
        let own: Vec<AnyElement> = self
            .boards
            .list
            .iter()
            .filter(|b| b.about.is_none())
            .map(|b| tile(b, cx))
            .collect();
        let placed: Vec<AnyElement> = self
            .boards
            .list
            .iter()
            .filter(|b| b.about.is_some())
            .map(|b| tile(b, cx))
            .collect();
        let new = Button::new("boards-new", "New board", pal)
            .kind(ButtonKind::Main)
            .on_click(cx.listener(|this, _, window, cx| this.new_board(window, cx)));
        let mut parts = vec![
            PageHeader::new(pal, "Boards")
                .trailing(new)
                .into_any_element(),
        ];
        if own.is_empty() && placed.is_empty() {
            parts.push(empty_state(
                "No boards yet. Make one with New board, or drop pictures on a profile's Board.",
                pal,
            ));
        }
        for (heading, tiles) in [("Your own", own), ("For a profile or project", placed)] {
            if tiles.is_empty() {
                continue;
            }
            parts.push(guide_part(
                heading,
                None,
                pal,
                // Just under a tile's width, so the grid makes exactly `cols` columns.
                grid(tiles, tile_px - 1.0, width, theme::PAPER_GAP_PX, false),
            ));
        }
        parts
    }

    /// The boards changed last that are drawn already.
    pub(super) fn home_boards(&self) -> Vec<&HomeBoard> {
        let drawn = |b: &BoardSummary| self.boards.home.iter().find(|h| h.slug == b.slug);
        let last = self.boards.list.iter().take(ON_HOME);
        last.filter_map(drawn).collect()
    }

    /// A board drawn small, to open.
    fn board_tile(
        &self,
        b: &BoardSummary,
        drawn: Option<&HomeBoard>,
        tile_px: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (minis, aspect) = drawn.map_or((Vec::new(), 1.6), |h| (h.minis.clone(), h.aspect));
        ThingCard::new(
            self.theme_mode.palette(),
            format!("boards-{}", b.slug),
            Address::Board(b.slug.clone()),
            Tile::Board {
                title: b.title.clone(),
                minis,
                aspect,
            },
        )
        .board_px(tile_px)
        .on_go(self.go_handler(cx))
        .on_menu(self.go_menu_handler(cx))
        .into_any_element()
    }

    /// The boards of a place, drawn small.
    pub(super) fn board_tiles(
        &self,
        about: &str,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mut mine: Vec<&BoardSummary> = self
            .boards
            .list
            .iter()
            .filter(|b| b.about.as_deref() == Some(about))
            .collect();
        if mine.is_empty() {
            return None;
        }
        mine.sort_by_key(|b| b.beside);
        let tile_px = board_tile_px(width);
        let tiles: Vec<AnyElement> = mine
            .into_iter()
            .map(|b| {
                let drawn = self.boards.home.iter().find(|h| h.slug == b.slug);
                self.board_tile(b, drawn, tile_px, cx)
            })
            .collect();
        Some(grid(tiles, tile_px - 1.0, width, theme::PAPER_GAP_PX, false).into_any_element())
    }

    /// A profile's Boards: the one its references are on, and the ones you made beside it.
    pub(super) fn open_profile_boards(&mut self, cx: &mut Context<Self>) {
        self.active_page = ActivePage::ProfileBoards;
        self.review_mode = false;
        self.search_open = false;
        self.inbox_open = false;
        self.profile_add_open = false;
        self.copied = false;
        self.gallery.selected_id = None;
        self.scroll_handle.set_offset(gpui::Point::default());
        cx.notify();
    }

    pub(super) fn render_profile_boards(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let pal = self.theme_mode.palette();
        let about = format!("profile:{}", self.page.profile_name);
        let mine: Vec<&BoardSummary> = self
            .boards
            .list
            .iter()
            .filter(|b| b.about.as_deref() == Some(about.as_str()))
            .collect();
        let new = |id: &'static str, kind, cx: &mut Context<Self>| {
            let about = about.clone();
            Button::new(id, "New board", pal)
                .kind(kind)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.keyboard_focus = false;
                    this.new_board_for(Some(about.clone()), window, cx)
                }))
        };
        let n = self.page.photos.len();
        // Its own board is made the first time it's opened, with every reference on it.
        let place = self.page.profile_name.clone();
        let lay_out = (n > 0 && !mine.iter().any(|b| b.is_place_board(&about))).then(|| {
            let says = match n {
                1 => "Put its reference on a board".to_string(),
                n => format!("Put all {n} references on a board"),
            };
            Button::new("profile-boards-all", says, pal).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.keyboard_focus = false;
                    match this.vault.place_board(&Target::Profile(place.clone())) {
                        Ok(b) => {
                            this.refresh_board_list();
                            this.go_to(&Address::Board(b.slug), How::Here, window, cx);
                        }
                        Err(e) => this.push_toast(e.to_string(), None, None, cx),
                    }
                },
            ))
        });
        if mine.is_empty() {
            return vec![
                empty_state(
                    format!(
                        "No boards in {} yet. One holds its pictures, notes and drawings together.",
                        self.page.title
                    ),
                    pal,
                ),
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(theme::s8())
                    .child(new("profile-boards-new", ButtonKind::Main, cx))
                    .children(lay_out)
                    .into_any_element(),
            ];
        }
        let tiles = self.board_tiles(&about, guide_width(window), cx);
        vec![
            div()
                .flex()
                .justify_end()
                .gap(theme::s8())
                .children(lay_out)
                .child(new("profile-boards-new", ButtonKind::Default, cx))
                .into_any_element(),
            tiles.unwrap_or_else(|| div().into_any_element()),
        ]
    }

    /// The board in front, or the page that points at the list.
    pub(super) fn render_board_page(&self) -> AnyElement {
        let pal = self.theme_mode.palette();
        match &self.active_page {
            ActivePage::Board(slug) => match self.boards.open.get(slug) {
                Some((e, _)) => e.clone().into_any_element(),
                None => empty_state("This board isn't open.", pal),
            },
            _ => empty_state(
                if self.boards.list.is_empty() {
                    "Make a board with New board in the list."
                } else {
                    "Pick a board from the list, or make a new one."
                },
                pal,
            ),
        }
    }

    /// A picture opened from a board, over the board.
    pub(super) fn render_board_viewer(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.front_slug()?;
        let (path, thing) = self.boards.viewer.clone()?;
        let pal = self.theme_mode.palette();
        let title = thing.as_ref().map_or_else(
            || {
                path.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default()
            },
            |t| t.title.clone(),
        );
        let words = thing.as_ref().map(|t| t.words.clone()).unwrap_or_default();
        let about = thing.as_ref().and_then(|t| t.about.as_ref()).and_then(|a| {
            Target::parse(a)
                .ok()
                .map(|t| format!("About {}", self.vault.about_label(&t)))
        });
        let panel = picture_panel(pal, title, words, about, window);
        Some(
            Viewer::new(
                pal,
                Some(path),
                panel,
                Box::new(cx.listener(|this, _, _, cx| {
                    this.boards.viewer = None;
                    cx.notify();
                })),
            )
            .into_any_element(),
        )
    }

    /// Boards that aren't in front let their pictures go; ones no tab shows are closed.
    pub(super) fn tidy_boards(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_home_boards(cx);
        self.refresh_faces(cx);
        self.seen_front_board();
        let front = self.front_slug();
        let in_tabs: HashSet<String> = self
            .shell
            .tabs
            .all()
            .iter()
            .filter_map(|t| match t.here() {
                Address::Board(s) => Some(s.clone()),
                _ => None,
            })
            .collect();
        if let Some(f) = &front {
            if self.boards.recent.first() != Some(f) {
                self.boards.recent.retain(|s| s != f);
                self.boards.recent.insert(0, f.clone());
                self.boards.recent.truncate(8);
            }
            if matches!(self.active_page, ActivePage::Board(_))
                && let Some(b) = self
                    .boards
                    .open
                    .get(f)
                    .and_then(|(e, _)| e.read(cx).bounds())
            {
                self.boards.page_bounds = Some(b);
            }
        }
        // The board in front and the one before it keep their pictures, so going back and
        // forth between two boards never reloads them. The one before stays open for that
        // even when its tab has moved on.
        let before = self
            .boards
            .recent
            .iter()
            .find(|s| front.as_ref() != Some(*s))
            .cloned();
        let closed: Vec<String> = self
            .boards
            .open
            .keys()
            .filter(|slug| {
                !in_tabs.contains(*slug)
                    && front.as_ref() != Some(*slug)
                    && before.as_ref() != Some(*slug)
            })
            .cloned()
            .collect();
        for slug in closed {
            // Its pictures leave the graphics card with it.
            if let Some((e, _)) = self.boards.open.remove(&slug) {
                e.update(cx, |b, cx| b.let_go(window, cx));
            }
        }
        let pal = self.theme_mode.palette();
        for (slug, (e, _)) in &self.boards.open {
            if front.as_ref() == Some(slug) {
                e.update(cx, |b, cx| b.set_palette(pal, cx));
            } else if before.as_ref() == Some(slug) {
                e.update(cx, |b, cx| b.hide(cx));
            } else {
                e.update(cx, |b, cx| b.let_go(window, cx));
            }
        }
    }

    /// Keys for the board in front. Says whether it took one.
    pub(super) fn board_key(
        &mut self,
        ev: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(slug) = self.front_slug() else {
            return false;
        };
        let slug = &slug;
        if self.search_open || self.inbox_open {
            return false;
        }
        if self.boards.viewer.is_some() {
            if ev.keystroke.key == "escape" {
                self.boards.viewer = None;
                cx.notify();
                return true;
            }
            let m = ev.keystroke.modifiers;
            if ev.keystroke.key == "c"
                && m.control
                && !m.alt
                && !m.shift
                && let Some((path, _)) = &self.boards.viewer
            {
                let path = path.clone();
                self.copy_from_board(vec![path], cx);
                cx.stop_propagation();
                return true;
            }
            return false;
        }
        let Some((e, _)) = self.boards.open.get(slug) else {
            return false;
        };
        let e = e.clone();
        let took = e.update(cx, |b, cx| b.key(&ev.keystroke, window, cx));
        if took {
            cx.stop_propagation();
        }
        took
    }

    pub(super) fn pick_board_again(&self, slug: &str, cx: &mut Context<Self>) {
        if let Some((e, _)) = self.boards.open.get(slug) {
            e.update(cx, |b, cx| b.show(cx));
        }
    }

    pub(super) fn delete_means_board(&self, slug: &str, cx: &App) -> bool {
        self.boards.viewer.is_none()
            && self
                .boards
                .open
                .get(slug)
                .is_some_and(|(e, _)| e.read(cx).delete_means_board())
    }

    /// Puts a note, saved thing or reference on a board, in the first free spot.
    pub(super) fn put_on_board(&mut self, item: &str, slug: &str, cx: &mut Context<Self>) {
        let edit = inline_core::BoardEdit::Add(inline_core::NewNode::new(inline_core::What::Item(
            item.to_string(),
        )));
        match self.vault.edit_board(slug, vec![edit]) {
            Ok(done) => {
                let title = done.board.title.clone();
                self.reload_boards(cx);
                self.push_toast(format!("On {title}."), None, None, cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    /// Opens Drawings on a picture that was put there, with the pen in your hand.
    pub(super) fn draw_on(
        &mut self,
        on: inline_core::Result<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match on {
            Ok((slug, node)) => {
                self.reload_from_vault(cx);
                self.go_to(&Address::Board(slug.clone()), How::Here, window, cx);
                if let Some((e, _)) = self.boards.open.get(&slug) {
                    e.update(cx, |b, cx| b.draw_on(node, cx));
                }
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    /// What each preview says under it, to every open board.
    pub(super) fn boards_preview_words(
        &mut self,
        words: HashMap<String, (String, String)>,
        cx: &mut Context<Self>,
    ) {
        for (e, _) in self.boards.open.values() {
            let words = words.clone();
            e.update(cx, |b, cx| b.set_previews(words, cx));
        }
    }

    /// The board of a project, if it has one: the tab of a project shows its board's dot.
    pub(super) fn project_news(&self, name: &str) -> bool {
        let about = format!("project:{name}");
        self.boards
            .list
            .iter()
            .filter(|b| b.about.as_deref() == Some(about.as_str()))
            .any(|b| self.board_news(&b.slug))
    }

    /// The board in front, if a board is in front.
    pub(super) fn front_board(&self) -> Option<Entity<BoardView>> {
        let slug = self.front_slug()?;
        self.boards.open.get(&slug).map(|(e, _)| e.clone())
    }

    /// An agent added something to the board since you last had it in front.
    pub(super) fn board_news(&self, slug: &str) -> bool {
        let Some(b) = self.boards.list.iter().find(|b| b.slug == slug) else {
            return false;
        };
        b.newest.as_ref().is_some_and(|n| {
            self.settings
                .boards_seen
                .get(slug)
                .is_none_or(|seen| n > seen)
        })
    }

    /// The board in front has been seen: its dot goes until an agent adds more.
    fn seen_front_board(&mut self) {
        let Some(slug) = self.front_slug() else {
            return;
        };
        let Some(newest) = self
            .boards
            .list
            .iter()
            .find(|b| b.slug == slug)
            .and_then(|b| b.newest.clone())
        else {
            return;
        };
        if self.settings.boards_seen.get(&slug) != Some(&newest) {
            self.settings.boards_seen.insert(slug, newest);
            self.persist_settings();
        }
    }

    /// The profile or project whose own board shows under its cover, if one does.
    pub(super) fn place_shown(&self) -> Option<String> {
        match &self.active_page {
            ActivePage::Gallery => {
                let t = format!("profile:{}", self.page.profile_name);
                // A picture waiting to be added is on the page, and so is where to add the first.
                let on_page = self.gallery.add_image.is_some() || !self.page.has_photos();
                (!on_page && self.settings.boards_for.contains(&t)).then_some(t)
            }
            ActivePage::Project(n) if self.boards.project_board => Some(format!("project:{n}")),
            _ => None,
        }
    }

    /// Which board is in front: one opened on its own, or a place's under its cover.
    pub(super) fn front_slug(&self) -> Option<String> {
        match &self.active_page {
            ActivePage::Board(s) => Some(s.clone()),
            _ => {
                let t = self.place_shown()?;
                self.boards.place.get(&t).cloned()
            }
        }
    }

    /// Opens the board of the place in front, with any pictures it doesn't have yet
    /// waiting in To place. Asked once for each place until the vault changes.
    pub(super) fn ask_place_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.place_shown() else { return };
        let open = self
            .boards
            .place
            .get(&t)
            .is_some_and(|s| self.boards.open.contains_key(s));
        if self.boards.place_asked.as_ref() == Some(&t) {
            // Closed since it was opened (another page was in front): open it again as it was.
            if !open && let Some(slug) = self.boards.place.get(&t).cloned() {
                let e = self.board_entity(&slug, window, cx);
                e.update(cx, |b, cx| b.show(cx));
                cx.notify();
            }
            return;
        }
        self.boards.place_asked = Some(t.clone());
        let Ok(target) = Target::parse(&t) else {
            return;
        };
        match self.vault.place_board(&target) {
            Ok(b) => {
                self.boards.place.insert(t, b.slug.clone());
                self.refresh_board_list();
                let e = self.board_entity(&b.slug, window, cx);
                e.update(cx, |b, cx| b.show(cx));
                cx.notify();
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    /// The vault changed: a place's board is looked at again the next time it shows.
    pub(super) fn place_boards_stale(&mut self) {
        self.boards.place_asked = None;
    }

    /// Grid or Board for a profile's References, remembered.
    pub(super) fn set_references_board(&mut self, on: bool, cx: &mut Context<Self>) {
        let t = format!("profile:{}", self.page.profile_name);
        self.settings.boards_for.retain(|x| x != &t);
        if on {
            self.settings.boards_for.push(t);
        }
        self.boards.place_asked = None;
        self.persist_settings();
        // Grid or Board, it opens at its top, so the cover doesn't move.
        self.scroll_handle.set_offset(gpui::Point::default());
        cx.notify();
    }

    /// The place's board under its cover, filling the rest of the page.
    pub(super) fn render_place_page(&self, cover: AnyElement) -> AnyElement {
        let pal = self.theme_mode.palette();
        let board = match self.front_slug().and_then(|s| self.boards.open.get(&s)) {
            Some((e, _)) => e.clone().into_any_element(),
            None => empty_state("Opening the board…", pal),
        };
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(cover)
            .child(div().flex_1().min_h_0().w_full().flex().child(board))
            .into_any_element()
    }

    /// Ctrl+V on a board: a link becomes a saved website on it, a picture a saved picture.
    /// Says whether a board took it.
    pub(super) fn paste_on_board(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(board) = self.front_board() else {
            return false;
        };
        if board.read(cx).is_writing() {
            return false;
        }
        // Copied on a board, here or on another: the things themselves.
        if board::has_copied(platform::clipboard_sequence()) {
            board.update(cx, |b, cx| b.paste_copied(window, cx));
            return true;
        }
        if !self.clipboard_allowed {
            return false;
        }
        cx.spawn_in(window, async move |this, cx| {
            let (url, image) = cx
                .background_executor()
                .spawn(async {
                    let url = crate::clipboard::read_pasted_url();
                    let image = if url.is_none() {
                        crate::clipboard::read_pasted_image().map(|i| i.to_vec())
                    } else {
                        None
                    };
                    (url, image)
                })
                .await;
            let _ = this.update_in(cx, |view, window, cx| {
                let Some(board) = view.front_board() else {
                    return;
                };
                match (url, image) {
                    (Some(url), _) => board.update(cx, |b, cx| b.put_url(url, window, cx)),
                    (None, Some(bytes)) => board.update(cx, |b, cx| b.put_image(bytes, window, cx)),
                    _ => view.push_toast(
                        "There's no picture or link to paste.".into(),
                        None,
                        None,
                        cx,
                    ),
                }
            });
        })
        .detach();
        true
    }

    /// For test runs (`drive.rs`), which never touch the clipboard: what a paste of this text
    /// would do. A path to a picture is put on like a dropped file.
    pub(super) fn drive_paste(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = self.front_board() else {
            return;
        };
        let path = PathBuf::from(text);
        board.update(cx, |b, cx| {
            if path.is_file() {
                b.put_files(vec![path], None, window, cx)
            } else {
                b.put_url(text.to_string(), window, cx)
            }
        });
    }

    /// For test runs: what dropping these files at this window point would do.
    pub(super) fn drive_drop(
        &mut self,
        at: gpui::Point<gpui::Pixels>,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drop_on_spells(&paths, window, cx) || self.drop_on_plugin(&paths, cx) {
            return;
        }
        if let Some(board) = self.front_board() {
            board.update(cx, |b, cx| b.put_files(paths, Some(at), window, cx));
        } else if matches!(self.active_page, ActivePage::Profile | ActivePage::Gallery) {
            self.add_files(&paths, window, cx);
        }
    }

    /// Something in the vault changed: read the list and every open board again.
    pub(super) fn reload_boards(&mut self, cx: &mut Context<Self>) {
        self.refresh_board_list();
        for (e, _) in self.boards.open.values() {
            e.update(cx, |b, cx| b.reload(cx));
        }
    }
}
