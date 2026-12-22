//! Tabs: each is an address and where it has been, nothing more. A closed or
//! hidden tab holds no page, so it costs nothing.

use std::fmt;

use serde::{Deserialize, Serialize};

/// How many places a tab remembers behind it.
const HISTORY: usize = 50;

/// Which part of a profile is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProfileView {
    #[default]
    Guide,
    References,
    Workflows,
    /// What agents read.
    Agent,
}

/// Somewhere Inline can be. Written as text, such as `note:01J…`, so tabs come back when
/// Inline opens again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Address {
    Home,
    /// Every note and letter.
    Notes,
    Note(String),
    /// Knock: every agent (the Messages page before). A conversation by its id opens the
    /// agent it's with.
    Messages,
    Conversation(String),
    /// One agent's page, by its name.
    Agent(String),
    Saved,
    /// A recording to play and cut, by its file's name without `.mp4`.
    Recording(String),
    /// Every board, and one board by its file name.
    Boards,
    Board(String),
    /// Every profile, and one profile with the part of it showing.
    Profiles,
    Profile(String, ProfileView),
    Projects,
    /// A project, and whether what agents read is showing.
    Project(String, bool),
    Request(String),
    Tools,
    Tool(String),
    /// A plugin with its own screen.
    Plugin(String),
    Settings,
}

/// What the sidebar lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Home,
    Messages,
    Notes,
    Saved,
    Boards,
    Profiles,
    Projects,
    Tools,
    Settings,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Home => "Home",
            Kind::Messages => "Knock",
            Kind::Notes => "Notes",
            Kind::Saved => "Saved",
            Kind::Boards => "Boards",
            Kind::Profiles => "Profiles",
            Kind::Projects => "Projects",
            Kind::Tools => "Plugins",
            Kind::Settings => "Settings",
        }
    }
}

impl Address {
    pub fn kind(&self) -> Kind {
        match self {
            Address::Home | Address::Request(_) => Kind::Home,
            Address::Notes | Address::Note(_) => Kind::Notes,
            Address::Messages | Address::Conversation(_) | Address::Agent(_) => Kind::Messages,
            Address::Saved | Address::Recording(_) => Kind::Saved,
            Address::Boards | Address::Board(_) => Kind::Boards,
            Address::Profiles | Address::Profile(..) => Kind::Profiles,
            Address::Projects | Address::Project(..) => Kind::Projects,
            Address::Tools | Address::Tool(_) | Address::Plugin(_) => Kind::Tools,
            Address::Settings => Kind::Settings,
        }
    }

    /// What the sidebar and a bookmark know a place by, whichever part of it is showing.
    /// None for what the sidebar can't hold.
    pub fn place_key(&self) -> Option<String> {
        match self {
            Address::Profile(name, _) => Some(format!("profile:{name}")),
            Address::Project(name, _) => Some(format!("project:{name}")),
            Address::Home
            | Address::Messages
            | Address::Notes
            | Address::Saved
            | Address::Boards
            | Address::Board(_)
            | Address::Tools
            | Address::Tool(_)
            | Address::Plugin(_) => Some(self.to_string()),
            _ => None,
        }
    }

    /// The same thing, whichever part of it is showing.
    pub fn same_place(&self, other: &Address) -> bool {
        match (self, other) {
            (Address::Profile(a, _), Address::Profile(b, _)) => a == b,
            (Address::Project(a, _), Address::Project(b, _)) => a == b,
            (a, b) => a == b,
        }
    }

    pub fn parse(s: &str) -> Option<Address> {
        let (kind, rest) = s.split_once(':').unwrap_or((s, ""));
        let (name, view) = match kind {
            "profile" | "project" => rest.split_once(':').unwrap_or((rest, "")),
            _ => (rest, ""),
        };
        let named = || (!name.is_empty()).then(|| name.to_string());
        Some(match kind {
            "home" => Address::Home,
            "notes" => Address::Notes,
            "note" => Address::Note(named()?),
            "messages" => Address::Messages,
            "conversation" => Address::Conversation(named()?),
            "agent" => Address::Agent(named()?),
            "saved" => Address::Saved,
            "recording" => Address::Recording(named()?),
            "boards" => Address::Boards,
            "board" => Address::Board(named()?),
            "profile" => Address::Profile(
                named()?,
                match view {
                    "references" => ProfileView::References,
                    "workflows" => ProfileView::Workflows,
                    "agent" => ProfileView::Agent,
                    _ => ProfileView::Guide,
                },
            ),
            "profiles" => Address::Profiles,
            "projects" => Address::Projects,
            "project" => Address::Project(named()?, view == "agent"),
            "request" => Address::Request(named()?),
            "tools" => Address::Tools,
            "tool" => Address::Tool(named()?),
            "plugin" => Address::Plugin(named()?),
            "settings" => Address::Settings,
            _ => return None,
        })
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Address::Home => write!(f, "home"),
            Address::Notes => write!(f, "notes"),
            Address::Note(id) => write!(f, "note:{id}"),
            Address::Messages => write!(f, "messages"),
            Address::Conversation(id) => write!(f, "conversation:{id}"),
            Address::Agent(name) => write!(f, "agent:{name}"),
            Address::Saved => write!(f, "saved"),
            Address::Recording(name) => write!(f, "recording:{name}"),
            Address::Boards => write!(f, "boards"),
            Address::Board(slug) => write!(f, "board:{slug}"),
            Address::Profile(p, v) => {
                write!(f, "profile:{p}")?;
                match v {
                    ProfileView::Guide => Ok(()),
                    ProfileView::References => write!(f, ":references"),
                    ProfileView::Workflows => write!(f, ":workflows"),
                    ProfileView::Agent => write!(f, ":agent"),
                }
            }
            Address::Profiles => write!(f, "profiles"),
            Address::Projects => write!(f, "projects"),
            Address::Project(p, agent) => {
                write!(f, "project:{p}{}", if *agent { ":agent" } else { "" })
            }
            Address::Request(id) => write!(f, "request:{id}"),
            Address::Tools => write!(f, "tools"),
            Address::Tool(id) => write!(f, "tool:{id}"),
            Address::Plugin(id) => write!(f, "plugin:{id}"),
            Address::Settings => write!(f, "settings"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    history: Vec<Address>,
    at: usize,
    pub title: String,
}

impl Tab {
    fn new(address: Address, title: impl Into<String>) -> Self {
        Tab {
            history: vec![address],
            at: 0,
            title: title.into(),
        }
    }

    pub fn here(&self) -> &Address {
        &self.history[self.at]
    }
}

/// A tab as settings.toml keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptTab {
    pub at: String,
    pub title: String,
}

/// The open tabs. There's always at least one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tabs {
    tabs: Vec<Tab>,
    current: usize,
}

impl Default for Tabs {
    fn default() -> Self {
        Tabs {
            tabs: vec![Tab::new(Address::Home, "Home")],
            current: 0,
        }
    }
}

impl Tabs {
    pub fn restore(kept: &[KeptTab], current: usize) -> Self {
        let mut at = 0;
        let mut tabs: Vec<Tab> = Vec::new();
        for (i, k) in kept.iter().enumerate() {
            // Settings floats over a page now, so a tab kept on it from before is let go.
            if let Some(a) = Address::parse(&k.at)
                && a != Address::Settings
                && !tabs.iter().any(|t| t.here().same_place(&a))
            {
                if i == current {
                    at = tabs.len();
                }
                tabs.push(Tab::new(a, k.title.clone()));
            }
        }
        if tabs.is_empty() {
            return Tabs::default();
        }
        Tabs { tabs, current: at }
    }

    pub fn keep(&self) -> Vec<KeptTab> {
        self.tabs
            .iter()
            .map(|t| KeptTab {
                at: t.here().to_string(),
                title: t.title.clone(),
            })
            .collect()
    }

    pub fn all(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn current(&self) -> usize {
        self.current
    }

    pub fn here(&self) -> &Address {
        self.tabs[self.current].here()
    }

    pub fn can_go_back(&self) -> bool {
        self.tabs[self.current].at > 0
    }

    pub fn can_go_forward(&self) -> bool {
        let tab = &self.tabs[self.current];
        tab.at + 1 < tab.history.len()
    }

    /// The window is at `address` now. A place already open in another tab brings that tab
    /// forward; another part of the same place changes the tab; anywhere else goes on from
    /// here. Says whether anything changed.
    pub fn visit(&mut self, address: Address) -> bool {
        if *self.here() == address {
            return false;
        }
        if self.here().same_place(&address) {
            let tab = &mut self.tabs[self.current];
            tab.history[tab.at] = address;
        } else if let Some(i) = self.find(&address) {
            self.current = i;
            let tab = &mut self.tabs[i];
            tab.history[tab.at] = address;
        } else {
            let tab = &mut self.tabs[self.current];
            tab.history.truncate(tab.at + 1);
            tab.history.push(address);
            if tab.history.len() > HISTORY {
                tab.history.remove(0);
            }
            tab.at = tab.history.len() - 1;
        }
        true
    }

    fn find(&self, address: &Address) -> Option<usize> {
        self.tabs.iter().position(|t| t.here().same_place(address))
    }

    /// Opens a place in a tab of its own, in front or behind. One that's open already is
    /// brought forward rather than doubled.
    pub fn open(&mut self, address: Address, title: &str, in_front: bool) {
        let i = match self.find(&address) {
            Some(i) => i,
            None => {
                self.tabs.push(Tab::new(address, title));
                self.tabs.len() - 1
            }
        };
        if in_front {
            self.current = i;
        }
    }

    pub fn select(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.current = i;
        }
    }

    /// The next tab along, or the one before, round the ends.
    pub fn step(&mut self, forward: bool) {
        let n = self.tabs.len();
        self.current = (self.current + if forward { 1 } else { n - 1 }) % n;
    }

    /// Closes a tab. The last one leaves Home behind.
    pub fn close(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            *self = Tabs::default();
            return;
        }
        if self.current > i || self.current == self.tabs.len() {
            self.current -= 1;
        }
    }

    pub fn close_others(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.tabs = vec![self.tabs.swap_remove(i)];
            self.current = 0;
        }
    }

    /// Goes back in the current tab, and says where to.
    pub fn back(&mut self) -> Option<Address> {
        let tab = &mut self.tabs[self.current];
        tab.at = tab.at.checked_sub(1)?;
        Some(tab.here().clone())
    }

    /// Goes forward again, after going back, and says where to.
    pub fn forward(&mut self) -> Option<Address> {
        let tab = &mut self.tabs[self.current];
        if tab.at + 1 >= tab.history.len() {
            return None;
        }
        tab.at += 1;
        Some(tab.here().clone())
    }

    pub fn set_title(&mut self, title: String) -> bool {
        let tab = &mut self.tabs[self.current];
        let changed = tab.title != title;
        if changed {
            tab.title = title;
        }
        changed
    }

    /// Gives every tab showing this place a new name, such as a renamed board.
    pub fn retitle(&mut self, address: &Address, title: &str) {
        for tab in &mut self.tabs {
            if tab.here().same_place(address) {
                tab.title = title.to_string();
            }
        }
    }

    /// Takes a place that's gone, such as a removed note, out of every tab.
    pub fn forget(&mut self, address: &Address) {
        for i in (0..self.tabs.len()).rev() {
            let tab = &mut self.tabs[i];
            let at = tab.at;
            let before = tab.history[..at]
                .iter()
                .filter(|a| a.same_place(address))
                .count();
            let gone = tab.here().same_place(address);
            tab.history.retain(|a| !a.same_place(address));
            if tab.history.is_empty() {
                self.close(i);
            } else {
                tab.at = (at - before)
                    .saturating_sub(usize::from(gone))
                    .min(tab.history.len() - 1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: &str) -> Address {
        Address::Note(id.into())
    }

    fn places(t: &Tabs) -> Vec<String> {
        t.all().iter().map(|t| t.here().to_string()).collect()
    }

    #[test]
    fn back_then_forward_returns_and_a_new_place_drops_what_was_ahead() {
        let mut t = Tabs::default();
        t.visit(Address::Tools);
        t.visit(Address::Tool("image-size".into()));
        assert_eq!(t.back(), Some(Address::Tools));
        assert!(t.can_go_forward());
        assert_eq!(t.forward(), Some(Address::Tool("image-size".into())));
        assert!(!t.can_go_forward());
        assert_eq!(t.forward(), None);
        t.back();
        t.visit(Address::Notes);
        assert!(
            !t.can_go_forward(),
            "going somewhere new drops the way forward"
        );
    }

    #[test]
    fn addresses_read_back_as_written() {
        for a in [
            Address::Home,
            Address::Notes,
            note("01ABC"),
            Address::Saved,
            Address::Profile("ui/web".into(), ProfileView::Guide),
            Address::Profile("ui".into(), ProfileView::References),
            Address::Profile("ui".into(), ProfileView::Workflows),
            Address::Profile("ui".into(), ProfileView::Agent),
            Address::Profiles,
            Address::Projects,
            Address::Project("inline".into(), false),
            Address::Project("inline".into(), true),
            Address::Request("r1".into()),
            Address::Tools,
            Address::Tool("units".into()),
            Address::Plugin("snip".into()),
            Address::Settings,
            Address::Boards,
            Address::Board("3d-references".into()),
        ] {
            assert_eq!(Address::parse(&a.to_string()), Some(a));
        }
        assert_eq!(Address::parse("note:"), None);
        assert_eq!(Address::parse("board:"), None);
        assert_eq!(Address::parse("shelf:x"), None);
    }

    #[test]
    fn a_click_goes_on_from_here_and_back_returns() {
        let mut t = Tabs::default();
        assert!(t.visit(note("a")));
        assert!(!t.visit(note("a")));
        t.visit(note("b"));
        assert_eq!(t.back(), Some(note("a")));
        t.visit(Address::Saved);
        assert_eq!(t.back(), Some(note("a")));
        assert_eq!(t.back(), Some(Address::Home));
        assert_eq!(t.back(), None);
        assert_eq!(t.all().len(), 1);
    }

    #[test]
    fn another_part_of_a_place_is_not_a_step() {
        let mut t = Tabs::default();
        t.visit(Address::Profile("ui".into(), ProfileView::Guide));
        t.visit(Address::Profile("ui".into(), ProfileView::Agent));
        assert_eq!(t.back(), Some(Address::Home));
    }

    #[test]
    fn a_place_open_in_another_tab_is_brought_forward() {
        let mut t = Tabs::default();
        t.open(note("a"), "A", false);
        assert_eq!(t.current(), 0);
        t.visit(note("a"));
        assert_eq!((t.current(), t.all().len()), (1, 2));
        assert_eq!(places(&t), ["home", "note:a"]);
        t.open(Address::Home, "Home", true);
        assert_eq!((t.current(), t.all().len()), (0, 2));
    }

    #[test]
    fn closing_keeps_you_beside_where_you_were() {
        let mut t = Tabs::default();
        t.open(note("a"), "A", true);
        t.open(note("b"), "B", true);
        t.close(0);
        assert_eq!(t.here(), &note("b"));
        t.close(1);
        assert_eq!(t.here(), &note("a"));
        t.close(0);
        assert_eq!(places(&t), ["home"]);
        t.open(note("a"), "A", true);
        t.open(note("b"), "B", true);
        t.close_others(1);
        assert_eq!(places(&t), ["note:a"]);
    }

    #[test]
    fn a_removed_note_leaves_every_tab() {
        let mut t = Tabs::default();
        t.visit(note("a"));
        t.visit(note("b"));
        t.open(note("c"), "C", true);
        t.visit(note("a"));
        t.forget(&note("a"));
        assert_eq!(places(&t), ["note:b", "note:c"]);
        t.forget(&note("b"));
        assert_eq!(places(&t), ["home", "note:c"]);
        t.forget(&note("c"));
        assert_eq!(places(&t), ["home"]);
    }

    #[test]
    fn tabs_come_back_without_what_cant_be_read() {
        let mut t = Tabs::default();
        t.open(note("a"), "A", true);
        let kept = t.keep();
        let again = Tabs::restore(&kept, 1);
        assert_eq!(again.here(), &note("a"));
        assert_eq!(again.all()[1].title, "A");
        let bad = [
            KeptTab {
                at: "shelf:x".into(),
                title: "X".into(),
            },
            kept[1].clone(),
        ];
        assert_eq!(places(&Tabs::restore(&bad, 1)), ["note:a"]);
        assert_eq!(Tabs::restore(&bad[..1], 0), Tabs::default());
    }
}
