use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{Error, Result};

static IDS: Mutex<ulid::Generator> = Mutex::new(ulid::Generator::new());

/// A new ULID. Monotonic within one process, so items created together keep their order.
pub fn new_id() -> String {
    let mut g = IDS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(id) = g.generate().ok().map(|u| u.to_string()) {
        return id;
    }
    // The random part overflowed within one millisecond: move to the next one.
    let later = SystemTime::now() + std::time::Duration::from_millis(1);
    g.generate_from_datetime(later)
        .map(|u| u.to_string())
        .unwrap_or_default()
}

/// The short id people say and paste, `#7k2m`: the last four of a thing's id. Those are
/// random, so with a few hundred things two hardly ever share one, and `find_any` says so
/// when they do.
pub fn short_code(id: &str) -> String {
    let tail = id.len().saturating_sub(4);
    format!("#{}", id.get(tail..).unwrap_or(id).to_ascii_lowercase())
}

/// Whether a path written in a file of the vault stays inside it.
pub(crate) fn inside_the_vault(rel: &str) -> bool {
    !rel.contains("..") && !rel.contains(':') && !rel.starts_with(['/', '\\'])
}

/// Whether a path names another computer.
pub(crate) fn on_another_pc(path: &str) -> bool {
    let mut c = path.chars();
    let slash = |c: Option<char>| matches!(c, Some('/' | '\\'));
    // `\\?\C:\…` is this one's own way of writing a long path.
    slash(c.next()) && slash(c.next()) && !path.get(2..4).is_some_and(|s| s == "?\\")
        || path
            .get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case(r"\\?\UNC\"))
}

/// How an id is asked for: `#7k2m`, or its last four alone, is a short id. Anything else is
/// the id from its start.
pub(crate) fn is_short_code(asked: &str) -> bool {
    let bare = asked.strip_prefix('#');
    let n = bare.unwrap_or(asked).len();
    (bare.is_some() && n >= 4) || n == 4
}

/// Whether `id` is the one asked for, in either way.
pub(crate) fn id_matches(id: &str, asked: &str) -> bool {
    let bare = asked.strip_prefix('#').unwrap_or(asked);
    let part = if is_short_code(asked) {
        id.len().checked_sub(bare.len()).and_then(|at| id.get(at..))
    } else {
        id.get(..bare.len())
    };
    part.is_some_and(|p| p.eq_ignore_ascii_case(bare))
}

/// Current UTC time as RFC 3339, to the second: `2026-12-10T19:02:11Z`.
pub fn now_rfc3339() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    rfc3339(secs)
}

pub fn rfc3339(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem / 60) % 60,
        rem % 60
    )
}

/// Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// A day written `YYYY-MM-DD` as days since 1970.
fn day_number(day: &str) -> Option<i64> {
    let day = check_day(day)?;
    let part = |r: std::ops::Range<usize>| day.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (part(0..4)?, part(5..7)?, part(8..10)?);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    Some(era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468)
}

/// The same text when it's a day, `YYYY-MM-DD`.
pub(crate) fn check_day(day: &str) -> Option<String> {
    crate::notes::check_date(day).ok()
}

/// How many days `to` is after `from`.
pub(crate) fn days_between(from: &str, to: &str) -> Option<i64> {
    Some(day_number(to)? - day_number(from)?)
}

/// Runs a console program without a window of its own. The desktop app has no console, so
/// without this every program it starts (ffmpeg, cargo, claude) would flash one.
pub fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// A short file-name slug: lowercase words joined by `-`, at most 48 characters.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for word in text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        let w = word.to_ascii_lowercase();
        if !out.is_empty() && out.len() + 1 + w.len() > 48 {
            break;
        }
        if !out.is_empty() {
            out.push('-');
        }
        out.push_str(&w[..w.len().min(48)]);
        if out.len() >= 40 {
            break;
        }
    }
    if out.is_empty() {
        "item".to_string()
    } else {
        out
    }
}

/// Text cut to `max` characters on a word boundary, with an ellipsis when cut.
pub fn truncate(text: &str, max: usize) -> String {
    let one_line = one_line(text);
    if one_line.chars().count() <= max {
        return one_line;
    }
    let cut: String = one_line.chars().take(max).collect();
    let cut = match cut.rfind(' ') {
        Some(i) if i > max / 2 => &cut[..i],
        _ => &cut[..],
    };
    format!("{}…", cut.trim_end_matches([',', '.', ';', ':', ' ']))
}

/// Small counts as words, the way Inline's sentences say them: "two", then 10 and up as digits.
pub fn count_word(n: usize) -> String {
    const WORDS: [&str; 10] = [
        "no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
    ];
    WORDS
        .get(n)
        .map(|w| w.to_string())
        .unwrap_or_else(|| n.to_string())
}

/// Joins lines into one, collapsing whitespace.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Writes a file atomically: a temp file in the same folder, then a rename.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    write_then_rename(path, bytes, true)
}

/// Like [`atomic_write`] without waiting for the disk, for disposable caches that check
/// themselves on read (a torn file after a crash is rebuilt).
pub(crate) fn cache_write(path: &Path, bytes: &[u8]) -> Result<()> {
    write_then_rename(path, bytes, false)
}

fn write_then_rename(path: &Path, bytes: &[u8], sync: bool) -> Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| Error::Invalid(format!("no parent folder for {}", path.display())))?;
    fs::create_dir_all(dir).map_err(|e| Error::io(dir.display(), e))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.tmp", new_id()));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        if sync {
            f.sync_all()?;
        }
        drop(f);
        rename_with_retry(&tmp, path)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(Error::io(path.display(), e));
    }
    Ok(())
}

/// Renames `from` to `to`, retrying briefly on transient Windows sharing/access violations
/// caused by concurrent readers or antivirus scanners briefly holding the destination file.
fn rename_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let delays_ms = [5u64, 10, 20, 40, 80];
    let mut attempt = 0;
    loop {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if attempt < delays_ms.len() && is_transient_sharing_err(&e) => {
                std::thread::sleep(std::time::Duration::from_millis(delays_ms[attempt]));
                attempt += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

fn is_transient_sharing_err(e: &std::io::Error) -> bool {
    #[cfg(windows)]
    {
        // ERROR_ACCESS_DENIED (5) or ERROR_SHARING_VIOLATION (32)
        matches!(e.raw_os_error(), Some(5 | 32))
    }
    #[cfg(not(windows))]
    {
        let _ = e;
        false
    }
}

/// Lowercased, backslash-separated, no trailing separator. Used to compare folders on Windows.
pub fn norm_folder(p: &str) -> String {
    let mut s = p.trim().replace('/', "\\").to_lowercase();
    if let Some(rest) = s.strip_prefix("\\\\?\\") {
        s = rest.to_string();
    }
    while s.ends_with('\\') && s.len() > 3 {
        s.pop();
    }
    s
}

/// True when `cwd` is `folder` or inside it.
pub fn folder_contains(folder: &str, cwd: &Path) -> bool {
    let f = norm_folder(folder);
    let c = norm_folder(&cwd.to_string_lossy());
    if f.is_empty() {
        return false;
    }
    c == f || c.starts_with(&format!("{}\\", f.trim_end_matches('\\')))
}

/// Makes a folder path absolute without touching the file system (no `\\?\` prefix).
pub fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Guesses an image type from its first bytes.
pub fn image_ext(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("png", "image/png"))
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(("jpg", "image/jpeg"))
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(("gif", "image/gif"))
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(("webp", "image/webp"))
    } else {
        None
    }
}

pub fn mime_for_ext(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

/// A minimal line diff for showing a config change: the common head and tail
/// are skipped, the changed middle is shown with `-` and `+`.
pub fn simple_diff(old: &str, new: &str) -> String {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let mut start = 0;
    while start < a.len() && start < b.len() && a[start] == b[start] {
        start += 1;
    }
    let mut end_a = a.len();
    let mut end_b = b.len();
    while end_a > start && end_b > start && a[end_a - 1] == b[end_b - 1] {
        end_a -= 1;
        end_b -= 1;
    }
    let mut out = String::new();
    if start == end_a && start == end_b {
        return "  (no change)\n".to_string();
    }
    out.push_str(&format!("  @@ line {} @@\n", start + 1));
    for line in &a[start..end_a] {
        out.push_str(&format!("  - {line}\n"));
    }
    for line in &b[start..end_b] {
        out.push_str(&format!("  + {line}\n"));
    }
    out
}

/// Maps `items` with `f`, using scoped worker threads only when the batch is large enough
/// to benefit from parallel file I/O/parsing (preserving input order).
pub(crate) fn par_map<T, R, F>(items: Vec<T>, f: F) -> Vec<R>
where
    T: Send,
    R: Send,
    F: Fn(T) -> R + Sync,
{
    const MIN_PARALLEL: usize = 64;
    if items.len() < MIN_PARALLEL {
        return items.into_iter().map(f).collect();
    }
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 12)
        .min(items.len());
    let chunk_size = items.len().div_ceil(workers);
    let mut iter = items.into_iter();
    let mut batches: Vec<Vec<T>> = Vec::with_capacity(workers);
    loop {
        let batch: Vec<T> = iter.by_ref().take(chunk_size).collect();
        if batch.is_empty() {
            break;
        }
        batches.push(batch);
    }
    let f_ref = &f;
    std::thread::scope(|s| {
        let handles: Vec<_> = batches
            .into_iter()
            .map(|batch| s.spawn(move || batch.into_iter().map(f_ref).collect::<Vec<R>>()))
            .collect();
        let mut out = Vec::new();
        for h in handles {
            if let Ok(part) = h.join() {
                out.extend(part);
            }
        }
        out
    })
}

/// Whether `text` holds every word of `query`, in any case and any order. No words: yes.
pub fn has_every_word(text: &str, query: &str) -> bool {
    let text = text.to_lowercase();
    query
        .split_whitespace()
        .all(|w| text.contains(w.to_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_pc_is_told_from_a_long_path() {
        for there in [
            r"\\nas\x.png",
            "//nas/x.png",
            r"/\nas\x.png",
            r"\\?\UNC\nas\x.png",
        ] {
            assert!(on_another_pc(there), "{there}");
        }
        for here in [
            r"C:\x.png",
            r"\\?\C:\x.png",
            "x.png",
            "/x.png",
            "/9j/4AAQ",
            "",
        ] {
            assert!(!on_another_pc(here), "{here}");
        }
    }

    #[test]
    fn dates() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_796_929_331), "2026-12-10T19:02:11Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("No tall pills, please!"), "no-tall-pills-please");
        assert_eq!(slug("!!!"), "item");
        assert!(slug(&"word ".repeat(40)).len() <= 48);
    }

    #[test]
    fn folders() {
        assert!(folder_contains(
            r"C:\Games\Obby",
            Path::new(r"c:\games\obby\src")
        ));
        assert!(folder_contains(
            r"C:\Games\Obby\",
            Path::new(r"C:\Games\Obby")
        ));
        assert!(!folder_contains(
            r"C:\Games\Obby",
            Path::new(r"C:\Games\Obby2")
        ));
    }

    #[test]
    fn ids_sort_in_creation_order() {
        let a = new_id();
        let b = new_id();
        assert!(a < b);
        assert_eq!(a.len(), 26);
    }

    #[test]
    fn diff_shows_only_the_change() {
        let d = simple_diff("a\nb\nc\n", "a\nx\nc\n");
        assert_eq!(d, "  @@ line 2 @@\n  - b\n  + x\n");
    }
}
