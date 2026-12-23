//! Looks round this PC now and then, also while no page shows it: whether something new starts
//! with it, and whether one of your tools has a new skill. Windows says so once.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{AppContext, Context};
use inline_core::StartItem;

use super::MainWindow;
use crate::first_party::{pc, skills};
use crate::notices::{Notice, Teller};

/// The first look waits until what comes with Windows has had its turn.
const FIRST: Duration = Duration::from_secs(60);
const EVERY: Duration = Duration::from_secs(2 * 60 * 60);

/// `Medal`, `Medal and Steam`, `Medal, Steam and 3 more`.
fn names(all: &[String]) -> String {
    match all {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    }
}

fn start_notices(new: &[StartItem], back: &[StartItem]) -> Vec<Notice> {
    let called = |all: &[StartItem]| all.iter().map(|i| i.name.clone()).collect::<Vec<_>>();
    let mut out = Vec::new();
    let to = format!("plugin:{}", pc::ID);
    match called(new).as_slice() {
        [] => {}
        [one] => out.push(Notice::going(
            &to,
            format!("{one} starts with your PC now"),
            "It didn\u{2019}t before. PC Inspector can switch it off.".into(),
        )),
        all => out.push(Notice::going(
            &to,
            format!("{} new things start with your PC", all.len()),
            format!("{}. PC Inspector can switch them off.", names(all)),
        )),
    }
    if !back.is_empty() {
        let (is, text) = match back.len() {
            1 => (
                "is",
                "You had switched it off, and it starts with your PC again.",
            ),
            _ => (
                "are",
                "You had switched them off, and they start with your PC again.",
            ),
        };
        out.push(Notice::going(
            &to,
            format!("{} {is} back on", names(&called(back))),
            text.into(),
        ));
    }
    out
}

fn skill_notice(new: &[String]) -> Option<Notice> {
    let title = match new {
        [] => return None,
        [one] => format!("New skill: {one}"),
        all => format!("{} new skills", all.len()),
    };
    let text = match new {
        [_] => "One of your AI tools has it now. The Skills page shows what\u{2019}s in it.".into(),
        all => format!(
            "{}. The Skills page shows what\u{2019}s in them.",
            names(all)
        ),
    };
    Some(Notice::going(
        &format!("plugin:{}", skills::ID),
        title,
        text,
    ))
}

impl MainWindow {
    /// Only where Windows can be told: a test run off the screen has nothing to look for.
    pub(super) fn start_lookout(&self, cx: &mut Context<Self>) {
        if !cx.has_global::<Teller>() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let mut wait = FIRST;
            loop {
                cx.background_executor().timer(wait).await;
                wait = EVERY;
                // One that's off isn't looked after.
                let Ok(work) = this.update(cx, |this, _| {
                    let cache = |id: &str| -> Option<PathBuf> {
                        let on = !this.settings.plugins_off.iter().any(|o| o == id);
                        on.then(|| this.vault.plugin_cache_dir(id))
                    };
                    let (pc, skills_at) = (cache(pc::ID), cache(skills::ID));
                    let vault = this.vault.clone();
                    move || {
                        let (new, back) = pc.map(|c| pc::look(&c)).unwrap_or_default();
                        let mut out = start_notices(&new, &back);
                        let new = skills_at.map(|c| skills::look(&vault, &c));
                        out.extend(skill_notice(&new.unwrap_or_default()));
                        out
                    }
                }) else {
                    break;
                };
                let said = cx.background_spawn(async move { work() }).await;
                let _ = this.update(cx, |this, cx| {
                    if this.settings.notices
                        && let Some(t) = cx.try_global::<Teller>()
                    {
                        said.into_iter().for_each(|n| t.show(n));
                    }
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use inline_core::StartKind;

    use super::*;

    #[test]
    fn a_few_are_said_together() {
        let i = |n: &str| StartItem::made_up(StartKind::App, n, "", "X", true);
        assert!(start_notices(&[], &[]).is_empty());
        let one = start_notices(&[i("Medal")], &[]);
        assert_eq!(one[0].title, "Medal starts with your PC now");
        assert!(one[0].xml().contains("launch=\"go plugin:pc\""));
        let more = start_notices(&[i("A"), i("B"), i("C"), i("D")], &[i("E")]);
        assert!(more[0].text.starts_with("A, B and 2 more."));
        assert_eq!(more[1].title, "E is back on");
        assert_eq!(skill_notice(&[]), None);
        let s = skill_notice(&["a".into(), "b".into()]).unwrap();
        assert!(s.title == "2 new skills" && s.text.starts_with("a and b."));
    }
}
