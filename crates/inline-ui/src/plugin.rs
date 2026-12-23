//! Tier 2 plugins: Rust crates with their own screens, built into
//! Inline with `inl plugin build`.
//!
//! A plugin is a GPUI entity that implements [`Plugin`]. Inline calls it only through this
//! module, which contains its panics where GPUI allows: rendering, event handlers made with
//! [`listener`], and background work started with [`background`]. A panic there shows one
//! sentence instead of the plugin and turns it off, so Inline keeps running. A plugin that
//! takes Inline down while starting is turned off on the next launch (see [`Breadcrumb`]).

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use gpui::{AnyElement, App, AppContext, Context, Entity, Subscription, Window};

/// Who a plugin is, as Settings › Plugins and the Plugins menu show it.
#[derive(Debug, Clone, Copy)]
pub struct PluginInfo {
    /// Its folder name: lowercase letters, digits and dashes.
    pub id: &'static str,
    pub name: &'static str,
    /// One sentence on what it does.
    pub about: &'static str,
}

/// Where a plugin keeps things.
#[derive(Debug, Clone)]
pub struct PluginContext {
    /// The vault folder.
    pub vault: PathBuf,
    /// Durable data: `<vault>/plugins/<id>/data/`. Write through the files you own.
    pub data: PathBuf,
    /// Caches: `%LOCALAPPDATA%\Inline\plugins\<id>\`. Safe to delete any time.
    pub cache: PathBuf,
}

/// What a plugin puts on the line with its name.
#[derive(Default)]
pub struct Top {
    /// Next to the name: which part of the page is showing.
    pub beside: Option<AnyElement>,
    /// At the right end: what you can do there.
    pub end: Option<AnyElement>,
}

/// A Tier 2 plugin. Keep `new` quick and free of work that can fail: load files later, in
/// [`background`].
pub trait Plugin: Sized + 'static {
    fn info() -> PluginInfo;
    fn new(ctx: PluginContext, cx: &mut Context<Self>) -> Self;
    /// Its page, opened from the Plugins menu or its tab.
    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement;
    /// What stands on the line with its name.
    fn top(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> Top {
        Top::default()
    }
    /// Whether its page uses the window's whole width instead of a column.
    fn wide() -> bool {
        false
    }
    /// Whether its page takes what's left of the window and scrolls by itself, inside.
    fn fills() -> bool {
        false
    }
    /// What stands over the whole window, such as a box to fill in. While it does, the window's
    /// own keys rest and Esc calls [`Plugin::close_over`].
    fn over(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
    /// Takes away what [`Plugin::over`] shows.
    fn close_over(&mut self, _cx: &mut Context<Self>) {}
    /// What floats over the foot of its page, such as what to do with the things picked on it.
    fn float(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
    /// A key pressed on its page while nothing else has it, by its name: `escape`, `delete`. Of the ones with
    /// Ctrl it gets only `ctrl-c`, `ctrl-z` and `ctrl-shift-z` (which Ctrl+Y is too).
    /// `false` when it has no use for it.
    fn key(&mut self, _key: &str, _cx: &mut Context<Self>) -> bool {
        false
    }
    /// What was typed after Ctrl+F on its page: show only what matches, everything again when
    /// it's empty, and say how many there are. `None` when there's nothing to find on it.
    fn find(&mut self, _words: &str, _cx: &mut Context<Self>) -> Option<usize> {
        None
    }
    /// Files dropped on its page. `false` when it has no use for them.
    fn dropped(&mut self, _files: &[PathBuf], _cx: &mut Context<Self>) -> bool {
        false
    }
    /// What would be lost if Inline quit now, as a sentence. Inline asks before it quits.
    fn unsaved(&self, _cx: &App) -> Option<String> {
        None
    }
    /// One small control right of the tabs while something runs, such as "Recording 0:42 ·
    /// Stop". `None` the rest of the time.
    fn live(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
}

/// A built-in or built plugin, before it starts.
pub struct Registration {
    pub info: PluginInfo,
    start: fn(PluginContext, &mut App) -> Box<dyn Running>,
}

/// The registration a plugin crate exports as `pub fn registration()`.
pub fn registration<P: Plugin>() -> Registration {
    Registration {
        info: P::info(),
        start: |ctx, cx| {
            let entity = cx.new(|cx| P::new(ctx, cx));
            Box::new(Started { entity })
        },
    }
}

impl Registration {
    /// Starts the plugin. Call it between [`Breadcrumb::starting`] and
    /// [`Breadcrumb::started`], so a crash here turns the plugin off at the next launch.
    pub fn start(&self, ctx: PluginContext, cx: &mut App) -> Box<dyn Running> {
        (self.start)(ctx, cx)
    }
}

/// A started plugin, as Inline holds it.
pub trait Running {
    fn info(&self) -> PluginInfo;
    /// Its page, or the one sentence that replaced it after a panic.
    fn page(&self, window: &mut Window, cx: &mut App) -> Result<AnyElement, String>;
    fn live(&self, window: &mut Window, cx: &mut App) -> Result<Option<AnyElement>, String>;
    /// What stands on the line with its name: nothing once it was stopped.
    fn top(&self, window: &mut Window, cx: &mut App) -> Top;
    fn over(&self, window: &mut Window, cx: &mut App) -> Option<AnyElement>;
    fn close_over(&self, cx: &mut App);
    fn float(&self, window: &mut Window, cx: &mut App) -> Option<AnyElement>;
    fn key(&self, key: &str, cx: &mut App) -> bool;
    fn find(&self, words: &str, cx: &mut App) -> Option<usize>;
    fn wide(&self) -> bool;
    fn fills(&self) -> bool;
    fn dropped(&self, files: &[PathBuf], cx: &mut App) -> bool;
    fn unsaved(&self, cx: &App) -> Option<String>;
    /// Calls `f` whenever the plugin redraws (`cx.notify()`), so the host redraws with it.
    fn on_change(&self, cx: &mut App, f: Box<dyn Fn(&mut App)>) -> Subscription;
}

struct Started<P: Plugin> {
    entity: Entity<P>,
}

impl<P: Plugin> Running for Started<P> {
    fn info(&self) -> PluginInfo {
        P::info()
    }

    fn page(&self, window: &mut Window, cx: &mut App) -> Result<AnyElement, String> {
        let id = P::info().id;
        if let Some(why) = stopped(id) {
            return Err(why);
        }
        // The panic is caught inside GPUI's update, so GPUI finishes its own bookkeeping.
        self.entity
            .update(cx, |p, cx| contain(id, || p.page(window, cx)))
    }

    fn live(&self, window: &mut Window, cx: &mut App) -> Result<Option<AnyElement>, String> {
        let id = P::info().id;
        if let Some(why) = stopped(id) {
            return Err(why);
        }
        self.entity
            .update(cx, |p, cx| contain(id, || p.live(window, cx)))
    }

    fn top(&self, window: &mut Window, cx: &mut App) -> Top {
        let id = P::info().id;
        if stopped(id).is_some() {
            return Top::default();
        }
        self.entity
            .update(cx, |p, cx| contain(id, || p.top(window, cx)))
            .unwrap_or_default()
    }

    fn over(&self, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let id = P::info().id;
        if stopped(id).is_some() {
            return None;
        }
        self.entity
            .update(cx, |p, cx| contain(id, || p.over(window, cx)))
            .ok()
            .flatten()
    }

    fn float(&self, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let id = P::info().id;
        if stopped(id).is_some() {
            return None;
        }
        self.entity
            .update(cx, |p, cx| contain(id, || p.float(window, cx)))
            .ok()
            .flatten()
    }

    fn key(&self, key: &str, cx: &mut App) -> bool {
        let id = P::info().id;
        if stopped(id).is_some() {
            return false;
        }
        self.entity
            .update(cx, |p, cx| contain(id, || p.key(key, cx)))
            .unwrap_or_default()
    }

    fn find(&self, words: &str, cx: &mut App) -> Option<usize> {
        let id = P::info().id;
        if stopped(id).is_some() {
            return None;
        }
        self.entity
            .update(cx, |p, cx| contain(id, || p.find(words, cx)))
            .unwrap_or_default()
    }

    fn close_over(&self, cx: &mut App) {
        let id = P::info().id;
        if stopped(id).is_none() {
            let _ = self
                .entity
                .update(cx, |p, cx| contain(id, || p.close_over(cx)));
        }
    }

    fn wide(&self) -> bool {
        P::wide()
    }

    fn fills(&self) -> bool {
        P::fills()
    }

    fn dropped(&self, files: &[PathBuf], cx: &mut App) -> bool {
        let id = P::info().id;
        if stopped(id).is_some() {
            return false;
        }
        self.entity
            .update(cx, |p, cx| contain(id, || p.dropped(files, cx)))
            .unwrap_or_default()
    }

    fn unsaved(&self, cx: &App) -> Option<String> {
        let id = P::info().id;
        if stopped(id).is_some() {
            return None;
        }
        contain(id, || self.entity.read(cx).unsaved(cx))
            .ok()
            .flatten()
    }

    fn on_change(&self, cx: &mut App, f: Box<dyn Fn(&mut App)>) -> Subscription {
        cx.observe(&self.entity, move |_, cx| f(cx))
    }
}

/// Plugins that panicked this session, with the sentence Inline shows for each.
static STOPPED: Mutex<Option<HashMap<&'static str, String>>> = Mutex::new(None);
/// Panics not yet reported to the host, which turns those plugins off for good.
static NEWLY_STOPPED: Mutex<Vec<(&'static str, String)>> = Mutex::new(Vec::new());

/// Why a plugin was stopped this session, if it was.
pub fn why_stopped(id: &str) -> Option<String> {
    stopped(id)
}

fn stopped(id: &str) -> Option<String> {
    STOPPED
        .lock()
        .ok()
        .and_then(|m| m.as_ref().and_then(|m| m.get(id).cloned()))
}

fn stop(id: &'static str, why: String) {
    if let Ok(mut m) = STOPPED.lock() {
        m.get_or_insert_with(HashMap::new).insert(id, why.clone());
    }
    if let Ok(mut v) = NEWLY_STOPPED.lock() {
        v.push((id, why));
    }
}

/// Plugins that panicked since the last call: the host says so once and turns them off.
pub fn take_stopped() -> Vec<(&'static str, String)> {
    NEWLY_STOPPED
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default()
}

thread_local! {
    static CONTAINING: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Whether plugin code is running inside [`contain`] on this thread: a panic now turns that
/// plugin off and Inline carries on, so the crash log shouldn't say Inline stopped.
pub fn containing() -> bool {
    CONTAINING.with(|c| c.get() > 0)
}

/// Runs plugin code, turning a panic into the sentence Inline shows.
pub fn contain<R>(id: &'static str, f: impl FnOnce() -> R) -> Result<R, String> {
    struct Inside;
    impl Drop for Inside {
        fn drop(&mut self) {
            CONTAINING.with(|c| c.set(c.get().saturating_sub(1)));
        }
    }
    CONTAINING.with(|c| c.set(c.get() + 1));
    let inside = Inside;
    let result = catch_unwind(AssertUnwindSafe(f));
    drop(inside);
    result.map_err(|payload| {
        let detail = payload
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let why = if detail.is_empty() {
            "It stopped working, so Inline turned it off.".to_string()
        } else {
            format!("It stopped working ({detail}), so Inline turned it off.")
        };
        stop(id, why.clone());
        why
    })
}

/// Like GPUI's `cx.listener`, with the plugin's panics contained. Use it for every event
/// handler a plugin registers.
pub fn listener<P, E, F>(cx: &Context<P>, f: F) -> impl Fn(&E, &mut Window, &mut App) + use<P, E, F>
where
    P: Plugin,
    E: ?Sized,
    F: Fn(&mut P, &E, &mut Window, &mut Context<P>) + 'static,
{
    let id = P::info().id;
    let view = cx.weak_entity();
    move |e: &E, window: &mut Window, app: &mut App| {
        if stopped(id).is_some() {
            return;
        }
        let failed = view
            .update(app, |p, cx| contain(id, || f(p, e, window, cx)).is_err())
            .unwrap_or(false);
        if failed {
            app.refresh_windows();
        }
    }
}

/// Runs `work` on a background thread, then `done` with its result on the plugin. A panic in
/// either is contained like one in rendering.
pub fn background<P, R>(
    cx: &mut Context<P>,
    work: impl FnOnce() -> R + Send + 'static,
    done: impl FnOnce(&mut P, R, &mut Context<P>) + 'static,
) where
    P: Plugin,
    R: Send + 'static,
{
    let id = P::info().id;
    let task = cx.background_spawn(async move { contain(id, work) });
    cx.spawn(async move |this, cx| {
        let Ok(result) = task.await else {
            let _ = cx.update(|cx| cx.refresh_windows());
            return;
        };
        let failed = this
            .update(cx, |p, cx| contain(id, || done(p, result, cx)).is_err())
            .unwrap_or(false);
        if failed {
            let _ = cx.update(|cx| cx.refresh_windows());
        }
    })
    .detach();
}

/// A file that names the plugin Inline is starting. It's removed once the plugin has
/// started; if Inline finds it at launch, that plugin took Inline down last time.
pub struct Breadcrumb {
    path: PathBuf,
}

impl Breadcrumb {
    pub fn new(cache_root: &Path) -> Breadcrumb {
        Breadcrumb {
            path: cache_root.join("plugins").join("starting"),
        }
    }

    /// The plugin that was starting when Inline last stopped, if any. Clears the record.
    pub fn left_over(&self) -> Option<String> {
        let id = std::fs::read_to_string(&self.path).ok()?;
        let _ = std::fs::remove_file(&self.path);
        Some(id.trim().to_string()).filter(|s| !s.is_empty())
    }

    pub fn starting(&self, id: &str) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&self.path, id);
    }

    pub fn started(&self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_becomes_a_sentence_and_stops_the_plugin_once() {
        let r = contain("test-panics", || -> u32 { panic!("bad index") });
        assert_eq!(
            r.unwrap_err(),
            "It stopped working (bad index), so Inline turned it off."
        );
        assert!(stopped("test-panics").is_some());
        assert!(stopped("test-fine").is_none());
        assert_eq!(contain("test-fine", || 7).unwrap(), 7);
        let taken = take_stopped();
        assert!(taken.iter().any(|(id, _)| *id == "test-panics"));
        assert!(take_stopped().iter().all(|(id, _)| *id != "test-panics"));
    }

    #[test]
    fn the_breadcrumb_names_a_plugin_that_never_finished_starting() {
        let dir = std::env::temp_dir().join(format!("inline-ui-crumb-{}", std::process::id()));
        let crumb = Breadcrumb::new(&dir);
        assert_eq!(crumb.left_over(), None);
        crumb.starting("snip");
        crumb.started();
        assert_eq!(crumb.left_over(), None);
        crumb.starting("voice");
        // Inline went down here.
        let next = Breadcrumb::new(&dir);
        assert_eq!(next.left_over().as_deref(), Some("voice"));
        assert_eq!(next.left_over(), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
