//! What's in the sidebar and in which order: one flat list of keys, headings
//! among them (`#library`), so anything can be moved anywhere. Drawing is in
//! components/sidebar.rs.
//!
//! Only what you moved is written to settings. What's new since then goes to the end of the
//! group it belongs to.

use std::collections::HashSet;

pub const PROJECTS: &str = "#projects";
pub const PROFILES: &str = "#profiles";
pub const LIBRARY: &str = "#library";

/// What the headings you make yourself start with: `#own:1`.
pub const OWN: &str = "#own:";

pub fn is_heading(key: &str) -> bool {
    key.starts_with('#')
}

/// Whether `inner` is a profile inside `outer`: `profile:games/roblox` in `profile:games`.
pub fn is_inside(inner: &str, outer: &str) -> bool {
    outer.starts_with("profile:")
        && inner
            .strip_prefix(outer)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// How many rows from `at` go together: a heading with its whole group, a profile with the
/// ones inside it, or one row.
fn block_len(order: &[String], at: usize) -> usize {
    let Some(key) = order.get(at) else { return 0 };
    let same = |k: &&String| {
        if is_heading(key) {
            !is_heading(k)
        } else {
            is_inside(k, key)
        }
    };
    1 + order[at + 1..].iter().take_while(same).count()
}

/// The order you left, with what's gone taken out and what's new put in: a profile inside
/// another after its siblings, anything else at the end of the group it belongs to.
pub fn arrange(natural: &[String], kept: &[String]) -> Vec<String> {
    let known: HashSet<&String> = natural.iter().collect();
    let mut seen = HashSet::new();
    let mut out: Vec<String> = kept
        .iter()
        .filter(|k| known.contains(k) && seen.insert((*k).clone()))
        .cloned()
        .collect();
    let mut group: Option<&String> = None;
    for key in natural {
        if is_heading(key) {
            group = Some(key);
        }
        if seen.contains(key) {
            continue;
        }
        let parent = out
            .iter()
            .enumerate()
            .filter(|(_, k)| is_inside(key, k))
            .max_by_key(|(_, k)| k.len())
            .map(|(i, _)| i);
        let head = group
            .filter(|g| *g != key)
            .and_then(|g| out.iter().position(|k| k == g));
        let at = match (parent.or(head), group) {
            (Some(i), _) => i + block_len(&out, i),
            // Home, which belongs to no group, leads.
            (None, None) => 0,
            (None, Some(_)) => out.len(),
        };
        out.insert(at, key.clone());
        seen.insert(key.clone());
    }
    out
}

/// Puts `key`, with what goes with it, before or after `target`. A group goes before or
/// after a whole group, and nothing lands between a profile and the ones inside it.
pub fn moved(order: &[String], key: &str, target: &str, after: bool) -> Vec<String> {
    let mut out = order.to_vec();
    let Some(from) = out.iter().position(|k| k == key) else {
        return out;
    };
    let block: Vec<String> = out.drain(from..from + block_len(order, from)).collect();
    let Some(mut to) = out.iter().position(|k| k == target) else {
        // Dropped on itself.
        return order.to_vec();
    };
    if is_heading(key) {
        let first = out.iter().position(|k| is_heading(k)).unwrap_or(out.len());
        let start = out[..=to].iter().rposition(|k| is_heading(k));
        to = match start {
            None => first,
            Some(s) if s == to && !after => s,
            Some(s) => s + block_len(&out, s),
        };
    } else if after {
        to += if is_heading(target) {
            1
        } else {
            block_len(&out, to)
        };
    }
    // Out of another profile's insides, unless it belongs there.
    if !is_heading(key) {
        while let Some(next) = out.get(to) {
            let splits = out[..to]
                .iter()
                .any(|k| is_inside(next, k) && !is_inside(key, k));
            if !splits {
                break;
            }
            to += 1;
        }
    }
    out.splice(to..to, block);
    out
}

/// Puts `key`, with what goes with it, last under a heading.
pub fn put_under(order: &[String], key: &str, head: &str) -> Vec<String> {
    let mut out = order.to_vec();
    let Some(from) = out.iter().position(|k| k == key) else {
        return out;
    };
    let block: Vec<String> = out.drain(from..from + block_len(order, from)).collect();
    match out.iter().position(|k| k == head) {
        Some(h) => {
            let to = h + block_len(&out, h);
            out.splice(to..to, block);
            out
        }
        None => order.to_vec(),
    }
}

/// A heading's own rows, without the heading.
pub fn under<'a>(order: &'a [String], head: &str) -> &'a [String] {
    match order.iter().position(|k| k == head) {
        Some(at) => &order[at + 1..at + block_len(order, at)],
        None => &[],
    }
}

/// A row to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    /// A profile under the one it's inside steps in.
    pub depth: usize,
}

/// A heading's key, none for what stands above the first one, with its rows: the bookmarked
/// first, each with the profiles inside it.
pub fn groups(
    order: &[String],
    bookmarked: impl Fn(&str) -> bool,
) -> Vec<(Option<String>, Vec<Row>)> {
    let mut out: Vec<(Option<String>, Vec<String>)> = vec![(None, Vec::new())];
    for key in order {
        if is_heading(key) {
            out.push((Some(key.clone()), Vec::new()));
        } else if let Some((_, rows)) = out.last_mut() {
            rows.push(key.clone());
        }
    }
    out.into_iter()
        .map(|(head, keys)| {
            let (mut first, mut rest): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
            let mut led: Option<String> = None;
            for key in keys {
                if led.as_ref().is_some_and(|l| is_inside(&key, l)) {
                    first.push(key);
                } else if bookmarked(&key) {
                    led = Some(key.clone());
                    first.push(key);
                } else {
                    led = None;
                    rest.push(key);
                }
            }
            first.extend(rest);
            (head, deep(first))
        })
        .collect()
}

/// Works out how far each row steps in, from the rows over it.
fn deep(keys: Vec<String>) -> Vec<Row> {
    let mut over: Vec<String> = Vec::new();
    keys.into_iter()
        .map(|key| {
            while over.last().is_some_and(|o| !is_inside(&key, o)) {
                over.pop();
            }
            let depth = over.len();
            over.push(key.clone());
            Row { key, depth }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_string).collect()
    }

    const ALL: &str = "home #projects project:lantern #profiles profile:main profile:games \
                       profile:games/roblox profile:ui #library messages notes";

    #[test]
    fn what_is_new_joins_its_group_and_what_is_gone_leaves() {
        let kept = keys("home #library notes messages gone #profiles profile:ui profile:games");
        assert_eq!(
            arrange(&keys(ALL), &kept),
            keys(
                "home #library notes messages #profiles profile:ui profile:games \
                 profile:games/roblox profile:main #projects project:lantern"
            )
        );
        assert_eq!(arrange(&keys(ALL), &[]), keys(ALL));
        // A list with a key twice, as a hand edit can leave it, is tidied.
        assert_eq!(
            arrange(
                &keys("home #library notes"),
                &keys("notes home notes #library")
            ),
            keys("notes home #library")
        );
    }

    #[test]
    fn a_row_goes_where_it_is_dropped() {
        let o = keys("home #profiles profile:a #library notes saved");
        assert_eq!(
            moved(&o, "saved", "notes", false),
            keys("home #profiles profile:a #library saved notes")
        );
        // Into another group, and above every group.
        assert_eq!(
            moved(&o, "notes", "profile:a", false),
            keys("home #profiles notes profile:a #library saved")
        );
        assert_eq!(
            moved(&o, "notes", "home", true),
            keys("home notes #profiles profile:a #library saved")
        );
        // Just under a heading is first in its group; just over it, last in the one before.
        assert_eq!(
            moved(&o, "saved", "#profiles", true),
            keys("home #profiles saved profile:a #library notes")
        );
        assert_eq!(
            moved(&o, "saved", "#library", false),
            keys("home #profiles profile:a saved #library notes")
        );
        assert_eq!(moved(&o, "saved", "saved", true), o);
        assert_eq!(moved(&o, "nothing", "saved", true), o);
    }

    #[test]
    fn a_category_of_your_own_takes_things_from_anywhere() {
        let o = keys("home #own:1 board:a #profiles profile:g profile:g/r #library notes");
        assert_eq!(
            put_under(&o, "notes", "#own:1"),
            keys("home #own:1 board:a notes #profiles profile:g profile:g/r #library")
        );
        // A profile brings the ones inside it.
        let all = put_under(&o, "profile:g", "#own:1");
        assert_eq!(under(&all, "#own:1"), keys("board:a profile:g profile:g/r"));
        assert_eq!(put_under(&o, "notes", "#own:9"), o);
        assert_eq!(put_under(&o, "gone", "#own:1"), o);
        assert!(under(&o, "#own:9").is_empty());
    }

    #[test]
    fn a_group_moves_whole() {
        let o = keys("home #projects project:x #profiles profile:a #library notes");
        let want = keys("home #library notes #projects project:x #profiles profile:a");
        assert_eq!(moved(&o, "#library", "#projects", false), want);
        assert_eq!(moved(&o, "#library", "home", true), want);
        assert_eq!(
            moved(&o, "#projects", "profile:a", false),
            keys("home #profiles profile:a #projects project:x #library notes")
        );
        // Onto one of its own rows: nothing moves.
        assert_eq!(moved(&o, "#projects", "project:x", true), o);
    }

    #[test]
    fn a_profile_takes_the_ones_inside_it_and_nothing_comes_between() {
        let o = keys("#profiles profile:g profile:g/r profile:g/u profile:ui #library notes");
        assert_eq!(
            moved(&o, "profile:g", "profile:ui", true),
            keys("#profiles profile:ui profile:g profile:g/r profile:g/u #library notes")
        );
        assert_eq!(
            moved(&o, "notes", "profile:g/r", false),
            keys("#profiles profile:g profile:g/r profile:g/u notes profile:ui #library")
        );
        assert_eq!(
            moved(&o, "profile:g/u", "profile:g/r", false),
            keys("#profiles profile:g profile:g/u profile:g/r profile:ui #library notes")
        );
    }

    #[test]
    fn bookmarked_rows_lead_their_own_group() {
        let o = keys(ALL);
        let marked = |k: &str| matches!(k, "notes" | "profile:games" | "profile:games/roblox");
        let found = groups(&o, marked);
        let names = |i: usize| -> Vec<(&str, usize)> {
            found[i]
                .1
                .iter()
                .map(|r| (r.key.as_str(), r.depth))
                .collect()
        };
        assert_eq!(names(0), [("home", 0)]);
        assert_eq!(
            names(2),
            [
                ("profile:games", 0),
                ("profile:games/roblox", 1),
                ("profile:main", 0),
                ("profile:ui", 0)
            ]
        );
        assert_eq!(names(3), [("notes", 0), ("messages", 0)]);
        // One inside another, bookmarked by itself, leads on its own.
        let alone = groups(&o, |k| k == "profile:games/roblox");
        assert_eq!(alone[2].1[0].key, "profile:games/roblox");
        assert_eq!(alone[2].1[0].depth, 0);
    }
}
