//! Every picture the app draws goes through here, so what's decoded stays within bounds.
//!
//! GPUI keeps what `img()` has decoded until the app closes, twice: once for itself and once on
//! the graphics card. A day of use added up to more than a gigabyte. Here:
//!
//! - What a window shows is never let go. Its last drawing still points at the picture's place
//!   on the graphics card, and GPUI may present that drawing again.
//! - Small copies stay for the pages left behind, up to a budget, so going back shows them at once.
//! - Full-size pictures, and the Clipboard's copies, go a few seconds after they were last shown.
//! - A big view draws the small copy until the full picture is there: `sharp`. Nothing here ever
//!   shows a loading symbol.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, Asset, Bounds, ContentMask, Corners, EntityId, Image, ImageAssetLoader, ImageCacheError,
    Img, InteractiveElement, IntoElement, ObjectFit, Pixels, RenderImage, Resource, SharedString,
    Stateful, Styled, StyledImage, Task, Window, WindowId, canvas, img,
};

use crate::thumbs::ThumbCache;

/// Decoded bytes of small copies kept for the pages that aren't in front. GPUI holds each twice.
const KEPT: usize = 40 << 20;
/// Bigger than this is a full picture, not a small copy (640 x 480, and a little).
const SMALL: usize = 1_400_000;
/// How long a full picture outlives the page that showed it.
const LINGER: Duration = Duration::from_secs(4);
/// The Clipboard's copies go sooner, also the ones scrolled past: all of them are read again in
/// about 50 ms.
const LINGER_PASSING: Duration = Duration::from_secs(1);
/// How far past the window a grid's pictures are read ahead, in windows.
const AHEAD: f32 = 0.5;
/// The two full pictures shown last stay longer, for stepping back and forth.
const LINGER_LAST: Duration = Duration::from_secs(20);
const LAST: usize = 2;
/// The graphics driver keeps the memory that carried a picture to the card until the window has
/// drawn some more, which an idle one never does: 80 MB after the Clipboard. So once this many
/// bytes came or went, everything is drawn again this many times, this far apart.
const SETTLE: usize = 8 << 20;
const SETTLE_DRAWS: usize = 24;
const SETTLE_APART: Duration = Duration::from_millis(40);
/// Drawn too soon after a picture came, the driver keeps the memory all the same. How soon that
/// is depends on how busy the machine is, so there are two rounds, each this long after the last.
const SETTLE_AFTER: [Duration; 2] = [Duration::from_millis(1200), Duration::from_millis(2200)];
/// A picture that couldn't be read is tried again after this.
const AGAIN: Duration = Duration::from_secs(3);

type Loaded = Result<Arc<RenderImage>, ImageCacheError>;

enum State {
    /// Dropping the task stops it.
    Loading(#[allow(dead_code)] Task<()>),
    Ready(Arc<RenderImage>),
    Failed(ImageCacheError, Instant),
}

struct Item {
    state: State,
    bytes: usize,
    /// The drawing of each window it was last in.
    drawn: Vec<(WindowId, u64)>,
    seen: Instant,
    /// Views to draw again when it's there.
    waiting: Vec<EntityId>,
}

#[derive(Default)]
struct Shelf {
    items: HashMap<PathBuf, Item>,
    windows: HashMap<WindowId, Drawing>,
    timer: bool,
    /// Bytes that came or went since the last settling.
    moved: usize,
    settling: bool,
}

#[derive(Default)]
struct Drawing {
    count: u64,
    under_way: bool,
    away: bool,
}

thread_local! {
    /// GPUI draws and frees pictures on the main thread only.
    static SHELF: RefCell<Shelf> = RefCell::default();
    /// Where each picture's small copy is; `None` while it's being made.
    static COPIES: RefCell<HashMap<(PathBuf, Copies), Option<PathBuf>>> = RefCell::default();
}

/// Which small copies: the app's (640 px), or the Clipboard's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Copies {
    Small,
    Tiles,
}

/// The small copy to draw for a picture, which may be a copy already. `None` while it's made:
/// the original isn't opened for a small box, since a page of those took a gigabyte.
fn copy_of(path: &Path, which: Copies, window: &Window, cx: &mut App) -> Option<PathBuf> {
    let key = (path.to_path_buf(), which);
    if let Some(known) = COPIES.with_borrow(|c| c.get(&key).cloned()) {
        return known;
    }
    let cache = ThumbCache::default();
    if path.starts_with(cache.dir()) {
        return Some(path.to_path_buf());
    }
    let cache = match which {
        Copies::Small => cache,
        Copies::Tiles => cache.tiles(),
    };
    if let Some(copy) = cache.lookup(path) {
        COPIES.with_borrow_mut(|c| c.insert(key, Some(copy.clone())));
        return Some(copy);
    }
    COPIES.with_borrow_mut(|c| c.insert(key.clone(), None));
    let view = window.current_view();
    let from = path.to_path_buf();
    let making = cx
        .background_executor()
        .spawn(async move { cache.ensure_all(std::slice::from_ref(&from)).remove(&from) });
    cx.spawn(async move |cx| {
        let made = making.await;
        let _ = cx.update(|cx| {
            COPIES.with_borrow_mut(|c| {
                // Not there (yet): asked again the next time it's drawn.
                match made.filter(|m| m.is_file()) {
                    Some(m) => c.insert(key, Some(m)),
                    None => c.remove(&key),
                }
            });
            cx.notify(view);
        });
    })
    .detach();
    None
}

/// A picture file. Use this instead of `gpui::img`, which never lets go (a test checks).
pub fn show(path: impl Into<PathBuf>) -> Img {
    let path = path.into();
    img(move |window: &mut Window, cx: &mut App| load(&path, window, cx))
}

/// A picture in a small box: its small copy.
pub fn small(path: impl Into<PathBuf>) -> Img {
    let path = path.into();
    img(move |window: &mut Window, cx: &mut App| {
        let copy = copy_of(&path, Copies::Small, window, cx)?;
        load(&copy, window, cx)
    })
}

/// A picture filling a box of a known size: its small copy until the full one is there.
pub fn sharp(full: impl Into<PathBuf>) -> Img {
    let full = full.into();
    img(
        move |window: &mut Window, cx: &mut App| match load(&full, window, cx) {
            Some(Ok(image)) => Some(Ok(image)),
            other => match ThumbCache::default()
                .lookup(&full)
                .or_else(|| ThumbCache::default().tiles().lookup(&full))
                .and_then(|s| load(&s, window, cx))
            {
                Some(Ok(image)) => Some(Ok(image)),
                _ => other,
            },
        },
    )
}

/// Shows all of it, as big as its parent lets it be. The parent has to be `relative`: only laid
/// over its room does a picture taller than that stay inside, since in the flow its own shape
/// wins over a height of 100 %.
pub fn whole(picture: Img) -> Img {
    picture
        .absolute()
        .inset_0()
        .size_full()
        .object_fit(ObjectFit::Contain)
}

/// One that's decoded already, and kept by whoever decoded it: a frame of a film, a cut.
pub fn decoded(image: Arc<RenderImage>) -> Img {
    img(image)
}

/// Gives a picture an id, which is what makes a GIF play. `which` is the file or the picture
/// itself: GPUI remembers how far a GIF is by its id, and asks the next picture with the same
/// id for that frame, which stops the app when it has fewer. A test checks that
/// nothing gives a picture an id of its own.
pub fn moving(picture: Img, id: &str, which: impl std::fmt::Debug) -> Stateful<Img> {
    picture.id(SharedString::from(format!("{id} {which:?}")))
}

/// A picture that isn't in a file yet: pasted, or just captured.
pub fn pasted(image: Arc<Image>) -> Img {
    img(move |window: &mut Window, cx: &mut App| {
        let key = PathBuf::from(format!("pasted:{}", image.id()));
        find(&key, Some(&image), window, cx)
    })
}

/// A grid's picture, filling its box as `cover` does. It's only read once it's on screen or
/// half a screen from it, so a long page costs what shows. Until then its box stays plain.
pub fn tile(path: impl Into<PathBuf>, grey: bool) -> impl IntoElement {
    near(path.into(), Copies::Small, grey)
}

/// `tile` for the Clipboard, whose copies leave with the page.
pub fn clip(path: impl Into<PathBuf>) -> impl IntoElement {
    near(path.into(), Copies::Tiles, false)
}

fn near(path: PathBuf, which: Copies, grey: bool) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let room = window.viewport_size().height;
            let (top, bottom) = (bounds.top(), bounds.bottom());
            if bottom < -room * AHEAD || top > room * (1.0 + AHEAD) {
                return;
            }
            let Some(copy) = copy_of(&path, which, window, cx) else {
                return;
            };
            let Some(Ok(image)) = load(&copy, window, cx) else {
                return;
            };
            let over: Bounds<Pixels> = ObjectFit::Cover.get_bounds(bounds, image.size(0));
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                let _ = window.paint_image(over, Corners::default(), image, 0, grey);
            });
        },
    )
    .size_full()
}

/// The page's root says it's drawing, so what an earlier page showed counts as left behind
/// even when this one has no pictures. `away` is a window nobody can see: it gets small copies.
pub fn drawing(window: &Window, away: bool, cx: &mut App) {
    let id = window.window_handle().window_id();
    let first = SHELF.with_borrow_mut(|s| {
        let d = s.windows.entry(id).or_default();
        d.away = away;
        begin(d)
    });
    if first {
        after(id, cx);
    }
}

fn begin(d: &mut Drawing) -> bool {
    if d.under_way {
        return false;
    }
    d.under_way = true;
    d.count += 1;
    true
}

/// Once the drawing is done, looks at what can go.
fn after(id: WindowId, cx: &mut App) {
    cx.defer(move |cx| {
        SHELF.with_borrow_mut(|s| {
            if let Some(d) = s.windows.get_mut(&id) {
                d.under_way = false;
            }
        });
        sweep(cx);
    });
}

/// The decoded picture, or `None` while it's on its way; the view is drawn again then.
pub fn load(path: &Path, window: &mut Window, cx: &mut App) -> Option<Loaded> {
    find(path, None, window, cx)
}

fn find(
    path: &Path,
    pasted: Option<&Arc<Image>>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Loaded> {
    let id = window.window_handle().window_id();
    let view = window.current_view();
    let (found, first) = SHELF.with_borrow_mut(|s| {
        let d = s.windows.entry(id).or_default();
        let first = begin(d);
        let (count, away) = (d.count, d.away);
        let Some(item) = s.items.get_mut(path) else {
            return (if away { Found::No } else { Found::Missing }, first);
        };
        if away && item.bytes > SMALL {
            return (Found::No, first);
        }
        item.seen = Instant::now();
        match item.drawn.iter_mut().find(|(w, _)| *w == id) {
            Some(d) => d.1 = count,
            None => item.drawn.push((id, count)),
        }
        let found = match &item.state {
            State::Ready(image) => Found::Yes(Ok(image.clone())),
            State::Failed(_, at) if at.elapsed() > AGAIN => Found::Missing,
            State::Failed(e, _) => Found::Yes(Err(e.clone())),
            State::Loading(_) => {
                if !item.waiting.contains(&view) {
                    item.waiting.push(view);
                }
                Found::No
            }
        };
        (found, first)
    });
    if first {
        after(id, cx);
    }
    match found {
        Found::Yes(r) => Some(r),
        Found::No => None,
        Found::Missing => {
            fetch(path, pasted, id, view, cx);
            None
        }
    }
}

enum Found {
    Yes(Loaded),
    No,
    Missing,
}

fn fetch(path: &Path, pasted: Option<&Arc<Image>>, window: WindowId, view: EntityId, cx: &mut App) {
    let key = path.to_path_buf();
    let decoding = match pasted {
        Some(image) => {
            let (image, svg) = (image.clone(), cx.svg_renderer());
            cx.background_executor()
                .spawn(async move { image.to_image_data(svg).map_err(Into::into) })
        }
        None => {
            let read = ImageAssetLoader::load(Resource::Path(path.into()), cx);
            cx.background_executor().spawn(read)
        }
    };
    let task = cx.spawn({
        let key = key.clone();
        async move |cx| {
            let got = decoding.await;
            let _ = cx.update(|cx| arrived(&key, got, cx));
        }
    });
    SHELF.with_borrow_mut(|s| {
        let count = s.windows.get(&window).map_or(0, |d| d.count);
        s.items.insert(
            key,
            Item {
                state: State::Loading(task),
                bytes: 0,
                drawn: vec![(window, count)],
                seen: Instant::now(),
                waiting: vec![view],
            },
        );
    });
}

fn arrived(path: &Path, got: Loaded, cx: &mut App) {
    let waiting = SHELF.with_borrow_mut(|s| {
        let Some(item) = s.items.get_mut(path) else {
            return Vec::new();
        };
        // This drops the task that's running this, which has nothing left to do.
        item.state = match got {
            Ok(image) => {
                item.bytes = decoded_bytes(&image);
                s.moved += item.bytes;
                State::Ready(image)
            }
            Err(e) => State::Failed(e, Instant::now()),
        };
        std::mem::take(&mut item.waiting)
    });
    for view in waiting {
        cx.notify(view);
    }
}

/// Decodes these ahead of being shown. They count as left behind until then.
pub fn warm(paths: impl IntoIterator<Item = PathBuf>, cx: &mut App) {
    let nobody = EntityId::from(u64::MAX);
    for p in paths {
        if SHELF.with_borrow(|s| !s.items.contains_key(&p)) {
            fetch(&p, None, WindowId::from(u64::MAX), nobody, cx);
            SHELF.with_borrow_mut(|s| {
                if let Some(i) = s.items.get_mut(&p) {
                    i.drawn.clear();
                    i.waiting.clear();
                }
            });
        }
    }
}

/// Whether a picture can be drawn at once.
pub fn ready(path: &Path) -> bool {
    SHELF.with_borrow(|s| {
        s.items
            .get(path)
            .is_some_and(|i| matches!(i.state, State::Ready(_)))
    })
}

/// For test runs: whether everything the windows show is decoded, how many bytes are (one of
/// the two copies GPUI holds), and how many pictures.
pub fn state() -> (bool, usize, usize) {
    let making = COPIES.with_borrow(|c| c.values().any(Option::is_none));
    SHELF.with_borrow(|s| {
        let loading = s.items.values().any(|i| {
            matches!(i.state, State::Loading(_))
                && i.drawn
                    .iter()
                    .any(|(w, n)| s.windows.get(w).is_some_and(|d| d.count == *n))
        });
        let bytes = s.items.values().map(|i| i.bytes).sum();
        (!loading && !making, bytes, s.items.len())
    })
}

/// `INLINE_PICTURES_KEPT` in bytes makes the budget tiny, to test that what's on screen stays.
fn budget() -> usize {
    static KEEP: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *KEEP.get_or_init(|| {
        std::env::var("INLINE_PICTURES_KEPT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(KEPT)
    })
}

/// What a decoded picture takes in memory, every frame of a GIF included.
pub fn decoded_bytes(image: &RenderImage) -> usize {
    (0..image.frame_count())
        .map(|i| {
            let s = image.size(i);
            s.width.0.max(0) as usize * s.height.0.max(0) as usize * 4
        })
        .sum()
}

/// The Clipboard's own copies: its page is the only one with hundreds of pictures, so they
/// don't stay for it.
fn passing(path: &Path) -> bool {
    path.parent()
        .and_then(Path::file_name)
        .is_some_and(|d| d == crate::thumbs::TILES)
}

/// One picture nobody looks at, as `to_go` sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Left {
    bytes: usize,
    ago: Duration,
    passing: bool,
    /// Not decoded: still loading, or it failed.
    empty: bool,
}

/// Which of the pictures left behind go now, and whether to look again in a while.
fn to_go(left: &[Left], kept: usize) -> (Vec<usize>, bool) {
    let mut newest: Vec<usize> = (0..left.len()).collect();
    newest.sort_by_key(|&i| left[i].ago);
    let (mut go, mut again) = (Vec::new(), false);
    let (mut full, mut small) = (0, 0);
    for i in newest {
        let l = left[i];
        let linger = if l.bytes > SMALL {
            full += 1;
            if full <= LAST { LINGER_LAST } else { LINGER }
        } else if l.passing {
            LINGER_PASSING
        } else if l.empty {
            LINGER
        } else {
            small += l.bytes;
            if small > kept {
                go.push(i);
            }
            continue;
        };
        if l.ago >= linger {
            go.push(i);
        } else {
            again = true;
        }
    }
    (go, again)
}

fn settle(cx: &mut App) {
    let now = SHELF.with_borrow_mut(|s| {
        let loading = s
            .items
            .values()
            .any(|i| matches!(i.state, State::Loading(_)));
        let now = s.moved >= SETTLE && !loading && !s.settling;
        if now {
            s.moved = 0;
            s.settling = true;
        }
        now
    });
    if !now {
        return;
    }
    cx.spawn(async move |cx| {
        for wait in SETTLE_AFTER {
            cx.background_executor().timer(wait).await;
            for _ in 0..SETTLE_DRAWS {
                cx.background_executor().timer(SETTLE_APART).await;
                let _ = cx.update(|cx| cx.refresh_windows());
            }
        }
        let _ = cx.update(|cx| {
            SHELF.with_borrow_mut(|s| s.settling = false);
            sweep(cx);
        });
    })
    .detach();
}

fn sweep(cx: &mut App) {
    let open: Vec<WindowId> = cx.windows().iter().map(|w| w.window_id()).collect();
    let (gone, timer) = SHELF.with_borrow_mut(|s| {
        // A window that's drawing now may use any of them: it sweeps when it's done.
        if s.windows.values().any(|d| d.under_way) {
            return (Vec::new(), false);
        }
        s.windows.retain(|w, _| open.contains(w));
        let mut paths = Vec::new();
        let mut left = Vec::new();
        for (path, item) in &s.items {
            let on_screen = item
                .drawn
                .iter()
                .any(|(w, n)| s.windows.get(w).is_some_and(|d| d.count == *n));
            if !on_screen {
                paths.push(path.clone());
                left.push(Left {
                    bytes: item.bytes,
                    ago: item.seen.elapsed(),
                    passing: passing(path),
                    empty: !matches!(item.state, State::Ready(_)),
                });
            }
        }
        let (go, again) = to_go(&left, budget());
        let gone: Vec<Item> = go
            .into_iter()
            .filter_map(|i| s.items.remove(&paths[i]))
            .collect();
        s.moved += gone.iter().map(|i| i.bytes).sum::<usize>();
        let timer = again && !s.timer;
        s.timer |= again;
        (gone, timer)
    });
    for item in gone {
        if let State::Ready(image) = item.state {
            cx.drop_image(image, None);
        }
    }
    settle(cx);
    if timer {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = cx.update(|cx| {
                SHELF.with_borrow_mut(|s| s.timer = false);
                sweep(cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left(bytes: usize, ago: u64) -> Left {
        Left {
            bytes,
            ago: Duration::from_secs(ago),
            passing: false,
            empty: false,
        }
    }

    #[test]
    fn full_pictures_go_soon_and_the_last_two_later() {
        let full = SMALL * 4;
        let all = [left(full, 5), left(full, 6), left(full, 7), left(full, 1)];
        // Newest first: 3 and 0 are the last two, 1 and 2 have been away long enough.
        let (mut go, again) = to_go(&all, KEPT);
        go.sort();
        assert_eq!(go, [1, 2]);
        assert!(again, "the last two go too, a little later");
        let (go, again) = to_go(&[left(full, 30)], KEPT);
        assert_eq!((go, again), (vec![0], false));
    }

    #[test]
    fn small_copies_stay_until_the_budget_and_the_oldest_go_first() {
        let all = [left(1000, 300), left(1000, 10), left(1000, 20)];
        assert_eq!(to_go(&all, 3000), (vec![], false));
        assert_eq!(to_go(&all, 2000), (vec![0], false));
    }

    #[test]
    fn the_clipboards_copies_dont_stay_but_small_ones_of_other_pages_do() {
        let mut clip = left(1000, 5);
        clip.passing = true;
        assert_eq!(to_go(&[clip, left(1000, 5)], KEPT).0, [0]);
        clip.ago = Duration::from_millis(500);
        assert_eq!(to_go(&[clip], KEPT), (vec![], true));
    }
}
