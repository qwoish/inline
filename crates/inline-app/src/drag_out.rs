//! Dragging pictures out of Inline, into a chat, a browser or a folder. What's handed over is
//! a copy in the temporary folder with your marks on it, so nothing in the vault can be moved
//! or changed by whoever takes it.
//!
//! Windows runs a drag in a message loop of its own, which calls back into GPUI's windows. So
//! it's started from a task, where GPUI has nothing borrowed, never from a mouse handler.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, AppContext, InteractiveElement, MouseButton, MouseMoveEvent, Pixels, Point, Window,
};
use inline_core::{Mark, Vault};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_COPY, IDropSource, IDropSource_Impl};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{
    BHID_DataObject, ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHParseDisplayName,
};
use windows::core::{BOOL, HRESULT, HSTRING, implement};

use crate::platform;

/// How far the mouse goes, held down, before it's a drag and no click, in design px.
const FAR: f32 = 8.0;
/// A bigger file is handed over as it is: a copy would take too long to wait for.
const COPY_UP_TO: u64 = 64 * 1024 * 1024;
/// How long the copies stay, for programs that read them later.
const KEEP: Duration = Duration::from_secs(24 * 60 * 60);

/// The files to hand over, and what each is called.
pub type Files = Vec<(PathBuf, String)>;
/// The press a drag can start from: where it was, and what it would take along.
type Press = (Point<Pixels>, Rc<dyn Fn() -> Files>);

thread_local! {
    static PRESS: RefCell<Option<Press>> = const { RefCell::new(None) };
    static OUT: Cell<bool> = const { Cell::new(false) };
}

/// Something being dragged out is over Windows now. Dropped back on Inline it does nothing:
/// it's here already.
pub fn is_out() -> bool {
    OUT.get()
}

/// A tile whose picture can be dragged out of Inline.
pub trait DragsOut: InteractiveElement + Sized {
    fn drags_out(self, files: impl Fn() -> Files + 'static) -> Self {
        let files: Rc<dyn Fn() -> Files> = Rc::new(files);
        self.on_mouse_down(MouseButton::Left, move |ev, _, _| {
            PRESS.with(|p| *p.borrow_mut() = Some((ev.position, files.clone())));
        })
    }
}

impl<T: InteractiveElement> DragsOut for T {}

/// The mouse moved over the window: held down and far enough from the press, it's a drag.
pub fn moved(ev: &MouseMoveEvent, window: &Window, cx: &mut App) {
    if PRESS.with(|p| p.borrow().is_none()) {
        return;
    }
    if ev.pressed_button != Some(MouseButton::Left) {
        PRESS.with(|p| p.borrow_mut().take());
        return;
    }
    let far = PRESS.with(|p| {
        p.borrow().as_ref().is_some_and(|(from, _)| {
            let by = ev.position - *from;
            f32::from(by.x).hypot(f32::from(by.y)) > FAR
        })
    });
    if far && let Some((_, files)) = PRESS.with(|p| p.borrow_mut().take()) {
        start(files(), window, cx);
    }
}

/// How a drag may run here: the way it does for you, by itself in a test on a desktop of its
/// own, or not at all in other test runs, where the mouse is yours.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Real,
    ByItself,
    Not,
}

fn way(cx: &App) -> Way {
    if std::env::var_os("INLINE_DRAG_BY_ITSELF").is_some() {
        return if platform::on_a_desktop_of_its_own() {
            Way::ByItself
        } else {
            Way::Not
        };
    }
    if crate::first_party::allowed(cx).file_picker {
        Way::Real
    } else {
        Way::Not
    }
}

/// Hands these files to Windows, for whatever the mouse is let go over.
pub fn start(files: Files, window: &Window, cx: &mut App) {
    let files = files.into_iter().map(|(p, n)| (p, n, None)).collect();
    start_drawn(files, window, cx);
}

/// Draws a picture that isn't a file yet, as a PNG, off the window's thread.
pub type Draw = Box<dyn FnOnce() -> Result<Vec<u8>, String> + Send>;

/// The same, with pictures among them that are drawn first. Those need no path.
pub fn start_drawn(files: Vec<(PathBuf, String, Option<Draw>)>, window: &Window, cx: &mut App) {
    let way = way(cx);
    let Some(hwnd) = platform::hwnd_of(window) else {
        return;
    };
    if OUT.get() || files.is_empty() {
        return;
    }
    if way == Way::Not {
        let n = files.len();
        crate::first_party::say(format!("Would drag {n} out."), None, cx);
        return;
    }
    OUT.set(true);
    // Windows keeps the button's release to itself, and GPUI would wait for it. Told now,
    // outside the window, it ends the press without clicking anything.
    platform::post_mouse_to_own(
        hwnd,
        platform::Mouse::Up,
        Some(MouseButton::Left),
        (-10, -10),
    );
    let jobs: Vec<Job> = files
        .into_iter()
        .map(|(path, name, draw)| Job {
            marks: crate::marks::to_draw(&path).filter(|_| draw.is_none()),
            path,
            name,
            draw,
        })
        .collect();
    let ready = cx.background_spawn(async move { hand_over(jobs) });
    cx.spawn(async move |cx| {
        let made = ready.await;
        let done = match made {
            // Let go while the copies were made: there's nothing left to drag.
            Ok(_) if way == Way::Real && !platform::left_button_held() => Ok(()),
            Ok(files) => drag(&files, way == Way::ByItself),
            Err(e) => Err(e),
        };
        OUT.set(false);
        if let Err(e) = done {
            let _ = cx.update(|cx| crate::first_party::say(e, None, cx));
        }
    })
    .detach();
}

struct Job {
    path: PathBuf,
    name: String,
    marks: Option<(Vault, String, Vec<Mark>)>,
    draw: Option<Draw>,
}

fn folder() -> PathBuf {
    std::env::temp_dir().join("Inline").join("Dragged")
}

/// A name Windows takes, with nothing in it that means something in a path.
fn file_name(name: &str, ext: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .take(80)
        .collect();
    let mut clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = format!(".{ext}");
    if clean.to_ascii_lowercase().ends_with(&end) {
        clean.truncate(clean.len() - end.len());
    }
    let clean = clean.trim_end_matches(['.', ' ']);
    let first = clean.split('.').next().unwrap_or_default();
    let taken = ["con", "prn", "aux", "nul"]
        .iter()
        .any(|t| first.eq_ignore_ascii_case(t))
        || (first.len() == 4
            && ["com", "lpt"]
                .iter()
                .any(|t| first.get(..3).is_some_and(|f| f.eq_ignore_ascii_case(t))));
    if clean.is_empty() || taken {
        format!("Picture{end}")
    } else {
        format!("{clean}{end}")
    }
}

/// Copies what's dragged into a folder of its own and gives the files there.
fn hand_over(jobs: Vec<Job>) -> Result<Vec<PathBuf>, String> {
    let root = folder();
    tidy(&root, KEEP);
    let to = root.join(inline_core::new_change_id());
    let failed = |e: std::io::Error| format!("Couldn't get it ready to drag: {e}");
    std::fs::create_dir_all(&to).map_err(failed)?;
    let mut out: Vec<PathBuf> = Vec::new();
    for job in jobs {
        let drawn = job.marks.is_some() || job.draw.is_some();
        if !drawn && std::fs::metadata(&job.path).map_err(failed)?.len() > COPY_UP_TO {
            out.push(job.path);
            continue;
        }
        let ext = match drawn {
            true => "png".to_string(),
            false => job
                .path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_else(|| "png".into()),
        };
        let name = file_name(&job.name, &ext);
        let mut file = to.join(&name);
        let mut n = 2;
        while out.contains(&file) {
            let stem = name.trim_end_matches(&format!(".{ext}")).to_string();
            file = to.join(format!("{stem} {n}.{ext}"));
            n += 1;
        }
        match (job.draw, &job.marks) {
            (Some(draw), _) => std::fs::write(&file, draw()?).map_err(failed)?,
            (None, Some((vault, rel, marks))) => {
                let png = vault.markup_png(rel, marks).map_err(|e| e.to_string())?;
                std::fs::write(&file, png).map_err(failed)?;
            }
            (None, None) => {
                std::fs::copy(&job.path, &file).map_err(failed)?;
            }
        }
        out.push(file);
    }
    Ok(out)
}

/// Clears away the folders of drags from longer ago than `keep`.
fn tidy(root: &Path, keep: Duration) {
    let Ok(all) = std::fs::read_dir(root) else {
        return;
    };
    for e in all.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > keep);
        if old && e.path().is_dir() {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Files as Explorer hands them over.
fn data_of(files: &[PathBuf]) -> windows::core::Result<IDataObject> {
    let mut ids = Vec::with_capacity(files.len());
    // SAFETY: each id list is made by the shell from a string that lives through the call, is
    // only read by the array made from them, and is freed once after that.
    unsafe {
        let made = (|| {
            for f in files {
                let mut id = std::ptr::null_mut();
                SHParseDisplayName(&HSTRING::from(f.as_os_str()), None, &mut id, 0, None)?;
                ids.push(id.cast_const());
            }
            SHCreateShellItemArrayFromIDLists(&ids)?.BindToHandler(None, &BHID_DataObject)
        })();
        for id in ids {
            ILFree(Some(id));
        }
        made
    }
}

/// Runs the drag until it's let go or cancelled. Call it from a task: other windows' messages
/// are handled meanwhile, GPUI's among them.
fn drag(files: &[PathBuf], by_itself: bool) -> Result<(), String> {
    let failed = |e: windows::core::Error| format!("Couldn't drag it out: {}", e.message());
    let data = data_of(files).map_err(failed)?;
    // Windows' own source watches the mouse and draws the picture under it.
    let source: Option<IDropSource> = by_itself.then(|| LetsGo::default().into());
    // SAFETY: both objects outlive the call, which runs on the thread GPUI started OLE on.
    unsafe { SHDoDragDrop(None, &data, source.as_ref(), DROPEFFECT_COPY) }
        .map(|_| ())
        .map_err(failed)
}

/// A drag with nobody holding the mouse, for tests: it lets go by itself after a few looks.
#[implement(IDropSource)]
#[derive(Default)]
struct LetsGo {
    looks: Cell<u32>,
}

impl IDropSource_Impl for LetsGo_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, _: MODIFIERKEYS_FLAGS) -> HRESULT {
        use windows::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, S_OK};
        self.looks.set(self.looks.get() + 1);
        match self.looks.get() {
            _ if escape.as_bool() => DRAGDROP_S_CANCEL,
            0..3 => S_OK,
            _ => DRAGDROP_S_DROP,
        }
    }

    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        windows::Win32::Foundation::DRAGDROP_S_USEDEFAULTCURSORS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_file_gets_a_name_windows_takes() {
        assert_eq!(file_name("Rusty panel", "png"), "Rusty panel.png");
        assert_eq!(file_name("a/b: \"c\"?", "jpg"), "a b c.jpg");
        assert_eq!(file_name("shot.PNG", "png"), "shot.png");
        assert_eq!(file_name("..", "png"), "Picture.png");
        assert_eq!(file_name("NUL", "png"), "Picture.png");
        assert_eq!(file_name("com1", "png"), "Picture.png");
        assert_eq!(file_name("  \n ", "gif"), "Picture.gif");
        assert!(file_name(&"x".repeat(500), "png").len() < 100);
    }

    #[test]
    fn copies_are_named_apart_and_windows_takes_them_as_files() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.png");
        std::fs::write(&a, b"picture").unwrap();
        let job = |name: &str| Job {
            path: a.clone(),
            name: name.into(),
            marks: None,
            draw: None,
        };
        let made = hand_over(vec![job("Same"), job("Same"), job("Other")]).unwrap();
        let names: Vec<String> = made
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["Same.png", "Same 2.png", "Other.png"]);
        assert_eq!(std::fs::read(&made[1]).unwrap(), b"picture");
        // SAFETY: started on this test's own thread, as GPUI does on the window's, and ended
        // there after everything made from it is gone.
        unsafe { windows::Win32::System::Ole::OleInitialize(None) }.unwrap();
        let data = data_of(&made).map(drop);
        // SAFETY: as above.
        unsafe { windows::Win32::System::Ole::OleUninitialize() };
        data.unwrap();
        let own = made[0].parent().unwrap().to_path_buf();
        // Today's copies stay for programs that read them late; old ones go.
        tidy(&folder(), KEEP);
        assert!(own.is_dir());
        std::fs::remove_dir_all(own).unwrap();
        assert!(
            hand_over(vec![Job {
                path: tmp.path().join("gone.png"),
                name: "x".into(),
                marks: None,
                draw: None
            }])
            .is_err()
        );
    }
}
