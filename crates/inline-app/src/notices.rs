//! Windows notifications for what agents save, and for your reminders. An agent never asks in its chat whether to save
//! something: it saves it, Windows says so here, and you accept or decline it there and then,
//! or later in the Inbox. What's in a notification and what its buttons mean is worked out in
//! this file; `Windows` at the end shows them, on a thread of its own.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use inline_core::{Item, Kind, Profile, Vault, truncate};

use crate::hotkey_tray::AppEvent;
use crate::needs::{NeedItem, NeedTarget};

/// How long nothing more may arrive before it's said, so a few saves in a row are one.
pub const QUIET: std::time::Duration = std::time::Duration::from_secs(3);
/// What a reminder's key starts with.
const REMIND: &str = "remind:";
/// And the key of one that opens a page.
const GO: &str = "go:";
/// How long Later puts a reminder off.
const LATER_MINUTES: u64 = 60;
/// More than this many at once are said together.
const ONE_BY_ONE: usize = 2;
/// How many "Accept all" may take at once: what a button carries has to stay short.
const TOGETHER: usize = 40;

/// Something an agent did that waits for you.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct News {
    /// `item:<id>`, `profile:<name>`, `request:<id>`, `letter:<id>` or `remind:<note>`.
    pub key: String,
    /// "New rule for UI"
    pub title: String,
    pub text: String,
    pub by: String,
    pub picture: Option<PathBuf>,
}

impl News {
    fn is_reminder(&self) -> bool {
        self.key.starts_with(REMIND)
    }

    /// Whether it can be accepted or declined from the notification. The others are read first.
    fn answerable(&self) -> bool {
        self.key.starts_with("item:") || self.key.starts_with("profile:")
    }
}

fn item_news(vault: &Vault, p: &Profile, item: &Item, place: &str) -> News {
    let what = match (item.kind, item.level()) {
        (Kind::Rule, Some(inline_core::Level::Avoid)) => "New dislike",
        (Kind::Rule, Some(inline_core::Level::Prefer)) => "New like",
        (Kind::Rule, Some(inline_core::Level::Never)) => "New \u{201c}never\u{201d}",
        (Kind::Rule, Some(inline_core::Level::Always)) => "New \u{201c}always\u{201d}",
        (Kind::Rule, None) => "New rule",
        (Kind::Reference, _) => "New reference",
        (Kind::Memory, _) => "New memory",
    };
    // A rule's picture is the screenshot kept with it.
    let pictured = match item.doc.get_str("screenshot") {
        Some(shot) => p.references.iter().find(|r| r.id == shot),
        None => Some(item),
    };
    let picture = pictured.and_then(|i| {
        let file = i.doc.get_str("image")?;
        let plain = !file.contains(['/', '\\']) && !file.contains("..");
        let dir = vault.root().join(&i.rel);
        plain.then(|| dir.parent().map(|d| d.join(file)))?
    });
    News {
        key: format!("item:{}", item.id),
        title: format!("{what} for {place}"),
        text: match item.kind {
            Kind::Rule => item.text(),
            _ => item.title(),
        },
        by: crate::model::display_author(item.doc.get_str("by")),
        picture,
    }
}

/// Everything agents did that waits for you now.
pub fn waiting(vault: &Vault, profiles: &[Profile], needs: &[NeedItem]) -> Vec<News> {
    let mut out = Vec::new();
    for p in profiles {
        let place = p.title();
        if let Some(by) = p.doc.get_str("by") {
            let by = crate::model::display_author(Some(by));
            if by != "you" {
                out.push(News {
                    key: format!("profile:{}", p.name),
                    title: format!("New profile: {place}"),
                    text: p.doc.get_str("when").unwrap_or_default(),
                    by,
                    picture: None,
                });
            }
        }
        out.extend(
            crate::model::review_items(p)
                .into_iter()
                .map(|i| item_news(vault, p, i, &place)),
        );
    }
    out.extend(needs.iter().filter_map(|n| {
        let key = match &n.target {
            NeedTarget::Request(id) => format!("request:{id}"),
            NeedTarget::Note(id) if n.key.starts_with("letter:") => format!("letter:{id}"),
            NeedTarget::Note(id) if n.key.starts_with(REMIND) => format!("{REMIND}{id}"),
            _ => return None,
        };
        Some(News {
            key,
            title: n.heading.clone(),
            text: n.strip_sentence.clone(),
            by: String::new(),
            picture: None,
        })
    }));
    out
}

/// What's been said and what's still to say.
#[derive(Default)]
pub struct Watch {
    /// Everything that was waiting when last looked. `None` before the first look: what was
    /// there when Inline started is in the Inbox and isn't news.
    known: Option<HashSet<String>>,
    to_say: Vec<News>,
}

impl Watch {
    /// Takes in what waits now. Gives what no longer does, and whether there's something new.
    pub fn look(&mut self, now: Vec<News>) -> (Vec<String>, bool) {
        let keys: HashSet<String> = now.iter().map(|n| n.key.clone()).collect();
        let Some(known) = self.known.replace(keys) else {
            // A reminder that came while Inline was closed is said now.
            self.to_say = now.into_iter().filter(News::is_reminder).collect();
            return (Vec::new(), !self.to_say.is_empty());
        };
        let here = |k: &String| now.iter().any(|n| n.key == *k);
        let gone = known.iter().filter(|k| !here(k)).cloned().collect();
        self.to_say.retain(|n| here(&n.key));
        let had = self.to_say.len();
        let new = now.iter().filter(|n| !known.contains(&n.key)).cloned();
        self.to_say.extend(new.collect::<Vec<_>>());
        (gone, self.to_say.len() > had)
    }

    /// How much there is to say, to tell whether more arrived meanwhile.
    pub fn pending(&self) -> usize {
        self.to_say.len()
    }

    /// The notifications for it.
    pub fn say(&mut self) -> Vec<Notice> {
        notices(std::mem::take(&mut self.to_say))
    }
}

/// One Windows notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// The keys it's about. It goes away once none of them waits any more.
    pub about: Vec<String>,
    pub title: String,
    pub text: String,
    pub from: String,
    pub picture: Option<PathBuf>,
    /// What a button says, and what comes back when it's pressed.
    pub buttons: Vec<(&'static str, String)>,
}

fn notices(news: Vec<News>) -> Vec<Notice> {
    let (reminders, news): (Vec<_>, Vec<_>) = news.into_iter().partition(News::is_reminder);
    let mut out = reminder_notices(reminders);
    out.extend(agent_notices(news));
    out
}

fn reminder_notices(news: Vec<News>) -> Vec<Notice> {
    if news.len() > ONE_BY_ONE {
        return vec![Notice {
            title: format!("{} reminders", news.len()),
            text: news
                .iter()
                .take(3)
                .map(|n| truncate(&n.text, 80))
                .collect::<Vec<_>>()
                .join("\n"),
            from: String::new(),
            picture: None,
            buttons: vec![("Look at them", "look".into())],
            about: news.into_iter().map(|n| n.key).collect(),
        }];
    }
    news.into_iter()
        .map(|n| Notice {
            buttons: vec![
                ("Done", format!("done {}", n.key)),
                ("In an hour", format!("later {}", n.key)),
            ],
            about: vec![n.key],
            title: n.title,
            text: n.text,
            from: String::new(),
            picture: None,
        })
        .collect()
}

fn agent_notices(news: Vec<News>) -> Vec<Notice> {
    if news.is_empty() {
        return Vec::new();
    }
    if news.len() <= ONE_BY_ONE {
        return news
            .into_iter()
            .map(|n| Notice {
                buttons: if n.answerable() {
                    vec![
                        ("Accept", format!("accept {}", n.key)),
                        ("Decline", format!("decline {}", n.key)),
                    ]
                } else {
                    vec![("Look at it", "look".into())]
                },
                about: vec![n.key],
                title: n.title,
                text: n.text,
                from: n.by,
                picture: n.picture,
            })
            .collect();
    }
    let mut by: Vec<String> = news
        .iter()
        .map(|n| n.by.clone())
        .filter(|b| !b.is_empty())
        .collect();
    by.sort();
    by.dedup();
    let some: Vec<String> = news.iter().take(3).map(|n| truncate(&n.text, 60)).collect();
    let mut buttons = vec![("Look at them", "look".to_string())];
    if news.len() <= TOGETHER && news.iter().all(News::answerable) {
        let keys: Vec<&str> = news.iter().map(|n| n.key.as_str()).collect();
        buttons.insert(0, ("Accept all", format!("accept {}", keys.join(" "))));
    }
    vec![Notice {
        title: format!("{} new things from your agents", news.len()),
        text: some.join("\n"),
        from: by.join(", "),
        picture: None,
        buttons,
        about: news.into_iter().map(|n| n.key).collect(),
    }]
}

/// What you did with a notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Accept(Vec<String>),
    Decline(Vec<String>),
    /// A reminder is done with, or comes again in an hour.
    Done(Vec<String>),
    Later(Vec<String>),
    /// A reminder was pressed: show its note.
    Open(String),
    /// One about a page was pressed: show that page, by its address.
    Go(String),
    /// It was pressed, not one of its answers: show Inline and its Inbox.
    Look,
}

impl Answer {
    pub fn read(said: &str) -> Answer {
        let mut words = said.split_whitespace();
        let what = words.next();
        let keys: Vec<String> = words.map(str::to_string).collect();
        match what {
            Some("accept") => Answer::Accept(keys),
            Some("decline") => Answer::Decline(keys),
            Some("done") => Answer::Done(keys),
            Some("later") => Answer::Later(keys),
            Some("go") if !keys.is_empty() => Answer::Go(keys[0].clone()),
            Some("open") if !keys.is_empty() => {
                let key = &keys[0];
                Answer::Open(key.strip_prefix(REMIND).unwrap_or(key).to_string())
            }
            _ => Answer::Look,
        }
    }
}

/// Does what was picked. The sentences are what couldn't be done.
pub fn answer(vault: &Vault, answer: &Answer) -> Vec<String> {
    let (keys, accept) = match answer {
        Answer::Accept(k) => (k, true),
        Answer::Decline(k) => (k, false),
        Answer::Done(k) => return remind_again(vault, k, None),
        Answer::Later(k) => {
            let when = crate::notes_model::moment_in(LATER_MINUTES);
            return remind_again(vault, k, Some(&when));
        }
        Answer::Look | Answer::Open(_) | Answer::Go(_) => return Vec::new(),
    };
    let mut wrong = Vec::new();
    for key in keys {
        let done = match key.split_once(':') {
            Some(("item", id)) => match vault.find_item(id) {
                // Answered already, in the Inbox or another notification.
                Err(_) => continue,
                Ok(i) if !i.needs_review() => continue,
                Ok(_) if accept => vault.keep(id).map(|_| ()),
                Ok(_) => vault.decline(id).map(|_| ()),
            },
            // A new profile is there already; declined, its making is undone.
            Some(("profile", name)) if !accept => vault.undo(Some(name)).map(|_| ()),
            _ => continue,
        };
        if let Err(e) = done {
            wrong.push(e.to_string());
        }
    }
    wrong
}

fn remind_again(vault: &Vault, keys: &[String], when: Option<&str>) -> Vec<String> {
    let ids = keys.iter().filter_map(|k| k.strip_prefix(REMIND));
    ids.filter_map(|id| {
        let spec = format!("id:{id}");
        // Deleted, or answered in Inline meanwhile.
        vault.find_note(&spec).ok()?.remind()?;
        vault.set_note_remind(&spec, when).err()
    })
    .map(|e| e.to_string())
    .collect()
}

fn escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push('\n'),
            // XML has no place for the other control characters.
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// A path as `file:///`, which a picture in a notification needs.
fn file_url(p: &std::path::Path) -> String {
    let mut out = String::from("file:///");
    for b in p.to_string_lossy().replace('\\', "/").bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b':' | b'.' | b'-' | b'_' => {
                out.push(b as char)
            }
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

impl Notice {
    /// One that says something about this PC and opens a page.
    pub fn going(address: &str, title: String, text: String) -> Self {
        Self {
            about: vec![format!("{GO}{address}")],
            title,
            text,
            from: String::new(),
            picture: None,
            buttons: Vec::new(),
        }
    }

    /// Whether it's one you asked for yourself.
    pub fn is_reminder(&self) -> bool {
        self.about.iter().all(|k| k.starts_with(REMIND))
    }

    /// As Windows wants it. It makes no sound: agents save things while you work.
    pub fn xml(&self) -> String {
        let open = match self.about.as_slice() {
            [key] if key.starts_with(REMIND) => format!("open {}", escaped(key)),
            [key] if key.starts_with(GO) => format!("go {}", escaped(&key[GO.len()..])),
            _ => "look".to_string(),
        };
        let mut x = format!("<toast launch=\"{open}\"><visual><binding template=\"ToastGeneric\">");
        for t in [
            truncate(&self.title, 80),
            self.text
                .lines()
                .map(|l| truncate(l, 240))
                .collect::<Vec<_>>()
                .join("\n"),
        ] {
            x += &format!("<text>{}</text>", escaped(&t));
        }
        if !self.from.is_empty() {
            x += &format!(
                "<text placement=\"attribution\">From {}</text>",
                escaped(&self.from)
            );
        }
        if let Some(p) = self.picture.as_ref().filter(|p| p.is_file()) {
            x += &format!("<image src=\"{}\"/>", escaped(&file_url(p)));
        }
        x += "</binding></visual><actions>";
        for (says, does) in &self.buttons {
            x += &format!(
                "<action content=\"{}\" arguments=\"{}\"/>",
                escaped(says),
                escaped(does)
            );
        }
        x + "</actions><audio silent=\"true\"/></toast>"
    }

    /// What Windows knows it by: at most 64 characters.
    fn tag(&self) -> String {
        let first = self.about.first().map(String::as_str).unwrap_or_default();
        let whole = if self.about.len() == 1 {
            first.to_string()
        } else {
            format!("{}+{first}", self.about.len())
        };
        whole.chars().take(60).collect()
    }
}

/// Where notifications go in this run.
pub enum Teller {
    Windows(Windows),
    /// A test run's stand-in: each is written to this file instead of shown.
    File(PathBuf),
}

impl gpui::Global for Teller {}

impl Teller {
    pub fn show(&self, notice: Notice) {
        match self {
            Teller::Windows(w) => w.tell(Say::Show(notice)),
            Teller::File(p) => {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(p)
                {
                    let _ = writeln!(f, "{}", notice.xml().replace('\n', " / "));
                }
            }
        }
    }

    /// Takes back the ones about these, now that they're answered.
    pub fn take_back(&self, keys: Vec<String>) {
        if let (Teller::Windows(w), false) = (self, keys.is_empty()) {
            w.tell(Say::TakeBack(keys));
        }
    }

    /// Takes them all back: their buttons do nothing once Inline has quit.
    pub fn close(&self) {
        if let Teller::Windows(w) = self {
            let (tx, rx) = std::sync::mpsc::channel();
            w.tell(Say::Close(tx));
            let _ = rx.recv_timeout(std::time::Duration::from_millis(500));
        }
    }
}

enum Say {
    Show(Notice),
    TakeBack(Vec<String>),
    Close(std::sync::mpsc::Sender<()>),
}

/// The thread that talks to Windows. A call into Windows can handle window messages while it
/// waits, which must never happen on GPUI's thread.
pub struct Windows {
    tx: std::sync::mpsc::Sender<Say>,
}

/// Who the notifications are from, as Windows keeps it under
/// `HKCU\Software\Classes\AppUserModelId`. Setup removes it when Inline is uninstalled.
const APP: &str = "Inline.App";

impl Windows {
    pub fn start(event_tx: async_channel::Sender<AppEvent>) -> Windows {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || talk(APP, true, rx, event_tx));
        Windows { tx }
    }

    fn tell(&self, say: Say) {
        let _ = self.tx.send(say);
    }
}

/// Notifications carry the icon that's chosen now. Each has a file of its own, since Windows
/// remembers a picture by its path.
pub fn wear_icon() {
    let dark = crate::app_icon::dark();
    let name = if dark {
        "notice-dark.png"
    } else {
        "notice-light.png"
    };
    let icon = inline_core::cache_dir().join(name);
    if let Some(dir) = icon.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&icon, crate::app_icon::png(dark));
    crate::platform::say_who_notices_are_from(APP, &icon);
}

type Shown = (Vec<String>, windows::UI::Notifications::ToastNotification);

fn talk(
    app: &str,
    ours: bool,
    rx: std::sync::mpsc::Receiver<Say>,
    event_tx: async_channel::Sender<AppEvent>,
) {
    use windows::UI::Notifications::ToastNotificationManager;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    // SAFETY: first call on this thread, which only this function uses. The thread lives as
    // long as Inline, so nothing takes it down again.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if ours {
        wear_icon();
    }
    let name = windows::core::HSTRING::from(app);
    // What an Inline that ended without a word left behind.
    let clear = || {
        if ours && let Ok(h) = ToastNotificationManager::History() {
            let _ = h.ClearWithId(&name);
        }
    };
    clear();
    // Each stays in here while it's up: Windows only calls back one that's still held.
    let mut shown: BTreeMap<String, Shown> = BTreeMap::new();
    while let Ok(say) = rx.recv() {
        match say {
            Say::Show(notice) => match show(&name, &notice, false, &event_tx) {
                Ok(toast) => {
                    shown.insert(notice.tag(), (notice.about, toast));
                }
                Err(e) => eprintln!("Inline: Windows didn't take a notification: {e}"),
            },
            Say::TakeBack(keys) => {
                let gone: HashSet<String> = keys.into_iter().collect();
                let done: Vec<String> = shown
                    .iter_mut()
                    .filter_map(|(tag, (about, _))| {
                        about.retain(|k| !gone.contains(k));
                        about.is_empty().then(|| tag.clone())
                    })
                    .collect();
                for tag in done {
                    shown.remove(&tag);
                    if let Ok(h) = ToastNotificationManager::History() {
                        let _ = h.RemoveGroupedTagWithId(
                            &windows::core::HSTRING::from(tag),
                            &GROUP.into(),
                            &name,
                        );
                    }
                }
            }
            Say::Close(done) => {
                shown.clear();
                clear();
                let _ = done.send(());
            }
        }
    }
}

const GROUP: &str = "agents";

fn show(
    app: &windows::core::HSTRING,
    notice: &Notice,
    quietly: bool,
    event_tx: &async_channel::Sender<AppEvent>,
) -> windows::core::Result<windows::UI::Notifications::ToastNotification> {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{
        ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
    };
    use windows::core::Interface;
    let xml = XmlDocument::new()?;
    xml.LoadXml(&notice.xml().into())?;
    let toast = ToastNotification::CreateToastNotification(&xml)?;
    toast.SetTag(&notice.tag().into())?;
    toast.SetGroup(&GROUP.into())?;
    toast.SetSuppressPopup(quietly)?;
    let tx = event_tx.clone();
    toast.Activated(&TypedEventHandler::new(
        move |_, args: windows::core::Ref<windows::core::IInspectable>| {
            let said = args
                .as_ref()
                .and_then(|a| a.cast::<ToastActivatedEventArgs>().ok())
                .and_then(|a| a.Arguments().ok())
                .map(|s| s.to_string())
                .unwrap_or_default();
            let _ = tx.try_send(AppEvent::NoticeAnswered(said));
            Ok(())
        },
    ))?;
    ToastNotificationManager::CreateToastNotifierWithId(app)?.Show(&toast)?;
    Ok(toast)
}

#[cfg(test)]
mod tests {
    use super::*;
    use inline_core::{AddRule, Level};

    fn vault(tmp: &tempfile::TempDir) -> (Vault, Vault) {
        let you = Vault::open(tmp.path())
            .unwrap()
            .with_agent("app")
            .with_git_env(Default::default());
        let agent = you.clone().with_agent("CLAUDE-2");
        (you, agent)
    }

    fn rule(agent: &Vault, text: &str, said: Option<&str>) -> String {
        agent
            .add_rule(AddRule {
                profile: "ui".into(),
                level: Level::Avoid,
                text: text.into(),
                why: None,
                user_said: said.map(str::to_string),
                screenshot: None,
            })
            .unwrap()
            .id
    }

    fn now(v: &Vault) -> Vec<News> {
        let profiles: Vec<Profile> = v
            .profile_names()
            .unwrap()
            .iter()
            .map(|n| v.load(n).unwrap())
            .collect();
        waiting(v, &profiles, &[])
    }

    #[test]
    fn what_an_agent_saves_is_said_once_with_accept_and_decline() {
        let tmp = tempfile::tempdir().unwrap();
        let (you, agent) = vault(&tmp);
        rule(&agent, "Something from before Inline was open.", None);
        let mut watch = Watch::default();
        assert_eq!(watch.look(now(&you)), (vec![], false));
        assert!(watch.say().is_empty());

        let id = rule(
            &agent,
            "Pills in a row <like> these & more.",
            Some("no pills"),
        );
        assert!(watch.look(now(&you)).1);
        assert!(!watch.look(now(&you)).1, "looking again isn't news");
        let said = watch.say();
        assert_eq!(said.len(), 1);
        assert_eq!(said[0].title, "New dislike for UI");
        assert_eq!(said[0].buttons[1].1, format!("decline item:{id}"));
        let xml = said[0].xml();
        assert!(xml.contains("Pills in a row &lt;like&gt; these &amp; more."));
        assert!(xml.contains("From CLAUDE-2"));
        assert!(watch.say().is_empty());

        // Declined, it's as if it never happened.
        let answer_was = Answer::read(&said[0].buttons[1].1);
        assert!(answer(&you, &answer_was).is_empty());
        assert!(you.find_item(&id).is_err());
        assert_eq!(watch.look(now(&you)), (vec![format!("item:{id}")], false));
        // Pressed twice, the second press is about nothing.
        assert!(answer(&you, &answer_was).is_empty());
    }

    #[test]
    fn accepted_it_no_longer_waits() {
        let tmp = tempfile::tempdir().unwrap();
        let (you, agent) = vault(&tmp);
        let id = rule(&agent, "Labels that say what the icon already does.", None);
        assert!(answer(&you, &Answer::Accept(vec![format!("item:{id}")])).is_empty());
        let item = you.find_item(&id).unwrap();
        assert!(!item.needs_review() && !item.is_proposed());
        assert!(now(&you).is_empty());
    }

    #[test]
    fn many_at_once_are_one_notification() {
        let tmp = tempfile::tempdir().unwrap();
        let (you, agent) = vault(&tmp);
        let mut watch = Watch::default();
        watch.look(now(&you));
        for t in [
            "Slow fades on menus.",
            "Two fonts in one bar.",
            "Icons in boxes.",
        ] {
            rule(&agent, t, None);
            watch.look(now(&you));
        }
        let said = watch.say();
        assert_eq!(said.len(), 1);
        assert_eq!(said[0].title, "3 new things from your agents");
        assert_eq!(said[0].buttons.len(), 2);
        let Answer::Accept(keys) = Answer::read(&said[0].buttons[0].1) else {
            panic!("the first button accepts them all");
        };
        assert_eq!(keys.len(), 3);
        assert!(answer(&you, &Answer::Accept(keys)).is_empty());
        assert!(now(&you).is_empty());
        assert_eq!(Answer::read(&said[0].buttons[1].1), Answer::Look);
        assert_eq!(Answer::read(""), Answer::Look);
    }

    #[test]
    fn a_reminder_is_said_even_when_it_was_missed_and_put_off_or_done() {
        let tmp = tempfile::tempdir().unwrap();
        let (you, _) = vault(&tmp);
        let note = you
            .add_note(inline_core::NewNote {
                body: "Test the build on the laptop.".into(),
                remind: Some("2026-12-01 18:30".into()),
                ..Default::default()
            })
            .unwrap();
        let due = |now: &str| {
            let (needs, _) = crate::needs::build_needs(&you, &[], &[], now);
            waiting(&you, &[], &needs)
        };
        assert!(due("2026-12-01 18:29").is_empty());
        let mut watch = Watch::default();
        assert!(watch.look(due("2026-12-01 18:30")).1, "it's due at once");
        let said = watch.say();
        assert_eq!(said.len(), 1);
        assert!(said[0].is_reminder() && said[0].text.ends_with("at 18:30."));
        assert!(
            said[0]
                .xml()
                .contains(&format!("launch=\"open remind:{}\"", note.id))
        );
        assert_eq!(
            Answer::read(&format!("open remind:{}", note.id)),
            Answer::Open(note.id.clone())
        );
        assert!(answer(&you, &Answer::read(&said[0].buttons[1].1)).is_empty());
        assert!(
            due("2026-12-02 00:00").is_empty(),
            "put off to an hour from now"
        );
        assert!(answer(&you, &Answer::read(&said[0].buttons[0].1)).is_empty());
        assert!(due("2999-01-01 00:00").is_empty());
        // Pressed again, or its note gone, it's about nothing.
        assert!(answer(&you, &Answer::read(&said[0].buttons[1].1)).is_empty());
        assert_eq!(you.next_reminder("2026-01-01"), None);
    }

    #[test]
    fn a_new_profile_can_be_declined() {
        let tmp = tempfile::tempdir().unwrap();
        let (you, agent) = vault(&tmp);
        agent
            .new_profile("music", "Making beats.", None, &[])
            .unwrap();
        let news = now(&you);
        assert_eq!(news.len(), 1);
        assert_eq!(news[0].title, "New profile: Music");
        assert!(answer(&you, &Answer::Decline(vec!["profile:music".into()])).is_empty());
        assert!(!you.profile_names().unwrap().contains(&"music".to_string()));
    }

    #[test]
    fn a_picture_s_path_is_one_windows_can_read() {
        assert_eq!(
            file_url(std::path::Path::new(r"C:\My pictures\a&b #1.png")),
            "file:///C:/My%20pictures/a%26b%20%231.png"
        );
    }

    /// Really hands one to Windows, straight into the notification list without showing it,
    /// as PowerShell, and takes it away again: `cargo test -p inline-app real_windows -- --ignored`.
    #[test]
    #[ignore = "talks to this PC's notification list"]
    fn real_windows_takes_it() {
        use windows::UI::Notifications::ToastNotificationManager;
        let app: windows::core::HSTRING =
            r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe".into();
        let notice = Notice {
            about: vec!["item:01TEST".into()],
            title: "New rule for UI".into(),
            text: "A test & nothing <more>.".into(),
            from: "a test".into(),
            picture: None,
            buttons: vec![("Accept", "accept item:01TEST".into())],
        };
        let (tx, _rx) = async_channel::unbounded();
        let _held = show(&app, &notice, true, &tx).expect("Windows takes it");
        std::thread::sleep(std::time::Duration::from_millis(700));
        let history = ToastNotificationManager::History().unwrap();
        let there = || {
            history
                .GetHistoryWithId(&app)
                .unwrap()
                .into_iter()
                .any(|t| t.Tag().unwrap() == notice.tag().as_str())
        };
        assert!(there(), "it's in the list");
        history
            .RemoveGroupedTagWithId(&notice.tag().into(), &GROUP.into(), &app)
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!there(), "and taken back");
    }
}
