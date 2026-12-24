//! Home, the Tools shelf, and every project or profile.

use std::rc::Rc;

use gpui::{AnyElement, AppContext, Context, IntoElement, Window, div, prelude::*};
use inline_core::{FieldKind, NewNote, NewSaved, Note, Target};

use super::{ActivePage, MainWindow};
use crate::components::profile_index::ProfileFace;
use crate::components::sidebar::SideDrag;
use crate::components::things::{Thing, ThingCard, ToolFace, at_the_edges, grid};
use crate::components::{
    Button, ButtonKind, GoHandler, HomePage, How, PageHeader, PageTop, empty_state, guide_width,
};
use crate::first_party::clipboard_view::VaultGeneration;
use crate::first_party::recorder::ClipsMade;
use crate::notes_model::words_under;
use crate::plugin_faces::Faces;
use crate::tabs::{Address, Kind, ProfileView};
use crate::theme;

/// What the plugins' cards show, and when it was read.
#[derive(Default)]
pub(super) struct FacesUi {
    shown: Faces,
    /// The vault's and the recordings' counts it was read at.
    at: Option<(u64, u64)>,
    busy: bool,
}

/// One plugin on the shelf.
struct ShelfCard {
    address: Address,
    name: String,
    /// One line under its name.
    about: String,
    face: ToolFace,
}

/// What Home shows of the things touched last: the newest four, but no more than two of a
/// kind while there's something else to show.
fn left_off(recent: &[Note]) -> Vec<&Note> {
    let mut taken: Vec<&Note> = Vec::new();
    for n in recent {
        let alike = taken
            .iter()
            .filter(|t| t.saved_kind() == n.saved_kind())
            .count();
        if taken.len() < 4 && alike < 2 {
            taken.push(n);
        }
    }
    taken
}

/// A web address on its own, as you'd paste it.
fn as_url(text: &str) -> Option<String> {
    let t = text.trim();
    let one = !t.is_empty() && !t.contains(char::is_whitespace);
    (one && (t.starts_with("https://") || t.starts_with("http://"))).then(|| t.to_string())
}

/// `https://www.example.com/a` as `example.com`.
pub(super) fn site_name(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.trim_start_matches("www.").to_string()
}

impl MainWindow {
    /// Keeps what's typed on Home: a web address in Saved, anything else as a note.
    pub(super) fn catch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.catch_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let made = match as_url(&text) {
            Some(url) => self.vault.save_item(NewSaved {
                url: Some(url),
                ..Default::default()
            }),
            None => self.vault.add_note(NewNote {
                body: text,
                ..Default::default()
            }),
        };
        if made.is_ok() {
            self.catch_input
                .update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.saved(made, cx);
        self.recent = self.vault.recent_notes(super::RECENT);
        cx.notify();
    }

    fn recent_card(&self, note: &Note, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.theme_mode.palette();
        if note.saved_kind().is_none() {
            return ThingCard::new(
                pal,
                note.id.clone(),
                Address::Note(note.id.clone()),
                Thing::Note {
                    title: note.title(),
                    text: words_under(&note.title(), note.body()),
                },
            )
            .tall()
            .on_go(self.go_handler(cx))
            .on_menu(self.go_menu_handler(cx))
            .into_any_element();
        }
        let id = note.id.clone();
        let view = cx.entity().downgrade();
        let open: GoHandler = Rc::new(move |address, how, window, cx| {
            let _ = view.update(cx, |this, cx| {
                this.go_to(address, how, window, cx);
                if how != How::Behind && this.active_page == ActivePage::Saved {
                    this.open_saved_tab(Some(&id), cx);
                }
            });
        });
        ThingCard::new(
            pal,
            note.id.clone(),
            Address::Saved,
            Thing::Saved {
                title: note.title(),
                text: words_under(&note.title(), note.body()),
                picture: self.saved_picture(&note.id),
                site: note.saved_url().map(|u| site_name(&u)),
            },
        )
        .tall()
        .on_go(open)
        .on_menu({
            let items = self.item_menu_handler(cx);
            let id = note.id.clone();
            Rc::new(move |_, ev, window, cx| items(&id, ev, window, cx))
        })
        .into_any_element()
    }

    /// A note as a sheet of paper.
    pub(super) fn paper_card(
        &self,
        key: &str,
        id: &str,
        title: &str,
        text: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        ThingCard::new(
            self.theme_mode.palette(),
            format!("{key}-{id}"),
            Address::Note(id.to_string()),
            Thing::Note {
                title: title.to_string(),
                text: text.to_string(),
            },
        )
        .on_go(self.go_handler(cx))
        .on_menu(self.go_menu_handler(cx))
        .into_any_element()
    }

    pub(super) fn place_card(
        &self,
        key: &str,
        address: Address,
        title: String,
        when: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pictures = match &address {
            Address::Profile(n, _) => self.place_pictures(&Target::Profile(n.clone())),
            Address::Project(n, _) => self.place_pictures(&Target::Project(n.clone())),
            _ => Vec::new(),
        };
        ThingCard::new(
            self.theme_mode.palette(),
            format!("{key}-{address}"),
            address,
            Thing::Place {
                title,
                when,
                pictures,
            },
        )
        .on_go(self.go_handler(cx))
        .on_menu(self.go_menu_handler(cx))
        .into_any_element()
    }

    /// The profiles inside the one you're on, each with its picture.
    pub(super) fn profiles_inside(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let own = format!("{}/", self.page.profile_name);
        let pal = self.theme_mode.palette();
        let cells: Vec<AnyElement> = self
            .profiles_cache
            .iter()
            .filter(|p| p.name.strip_prefix(&own).is_some_and(|n| !n.contains('/')))
            .map(|p| {
                let place = Target::Profile(p.name.clone());
                ThingCard::new(
                    pal,
                    format!("inside-{}", p.name),
                    Address::Profile(p.name.clone(), Default::default()),
                    Thing::Inside {
                        title: p.title(),
                        when: p.when(),
                        picture: self.place_pictures(&place).into_iter().next(),
                    },
                )
                .on_go(self.go_handler(cx))
                .on_menu(self.go_menu_handler(cx))
                .into_any_element()
            })
            .collect();
        if cells.is_empty() {
            return Vec::new();
        }
        let row = crate::components::things::grid(
            cells,
            theme::INSIDE_MIN_W_PX,
            crate::components::guide_width(window),
            theme::INSIDE_GAP_PX,
            false,
        );
        vec![crate::components::guide_part(
            format!("Inside {}", self.page.title),
            None,
            pal,
            row,
        )]
    }

    pub(super) fn render_home(&self, window: &Window, cx: &mut Context<Self>) -> HomePage {
        let recent = left_off(&self.recent)
            .into_iter()
            .map(|n| self.recent_card(n, cx))
            .collect();

        // The board changed last, then the project and the profile you were in last.
        let mut places = Vec::new();
        for b in self.home_boards() {
            places.push(
                ThingCard::new(
                    self.theme_mode.palette(),
                    format!("home-board-{}", b.slug),
                    Address::Board(b.slug.clone()),
                    Thing::Board {
                        title: b.title.clone(),
                        minis: b.minis.clone(),
                        aspect: b.aspect,
                    },
                )
                .on_go(self.go_handler(cx))
                .on_menu(self.go_menu_handler(cx))
                .into_any_element(),
            );
        }
        let last_project = match self.shell.last(Kind::Projects) {
            Some(Address::Project(n, _)) => Some(n.clone()),
            _ => None,
        };
        let project = last_project
            .and_then(|n| self.projects_cache.iter().find(|p| p.name == n))
            .or_else(|| self.projects_cache.first());
        if let Some(p) = project {
            places.push(self.place_card(
                "home",
                Address::Project(p.name.clone(), false),
                p.title(),
                p.purpose().unwrap_or_default(),
                cx,
            ));
        }
        let profile = self
            .profiles_cache
            .iter()
            .find(|p| p.name == self.page.profile_name && p.name != "main")
            .or_else(|| self.profiles_cache.iter().find(|p| p.name != "main"))
            .or_else(|| self.profiles_cache.first());
        if let Some(p) = profile {
            places.push(self.place_card(
                "home",
                Address::Profile(p.name.clone(), ProfileView::Guide),
                p.title(),
                p.when(),
                cx,
            ));
        }

        let tools = self
            .shelf()
            .into_iter()
            .take(4)
            .map(|card| self.tool_card("home", card, false, window, cx))
            .collect();
        HomePage::new(
            self.theme_mode.palette(),
            crate::notes_model::long_date(),
            self.catch_input.clone(),
        )
        .left_off(recent, places)
        .tools(tools)
    }

    // ---- Tools ---------------------------------------------------------------------------

    /// Reads what the plugins' cards show again when the vault or the recordings changed,
    /// while a page with the cards is showing.
    pub(super) fn refresh_faces(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.active_page, ActivePage::Home | ActivePage::Tools) || self.faces.busy {
            return;
        }
        let at = (
            cx.try_global::<VaultGeneration>().map_or(0, |g| g.0),
            cx.try_global::<ClipsMade>().map_or(0, |m| m.0),
        );
        if self.faces.at == Some(at) {
            return;
        }
        self.faces.busy = true;
        let (vault, thumbs) = (self.vault.clone(), self.thumbs.clone());
        let task = cx.background_spawn(async move {
            Faces::read(&vault, &thumbs, &crate::platform::recordings_folder())
        });
        cx.spawn(async move |this, cx| {
            let shown = task.await;
            let _ = this.update(cx, |this, cx| {
                this.faces.busy = false;
                this.faces.at = Some(at);
                if this.faces.shown != shown {
                    this.faces.shown = shown;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Every plugin with what its card shows, the pinned ones first.
    fn shelf(&self) -> Vec<ShelfCard> {
        let mut out: Vec<ShelfCard> = self
            .tool_places()
            .into_iter()
            .map(|(address, name)| {
                let (face, about) = match &address {
                    Address::Tool(id) => self.tool_face(id),
                    Address::Plugin(id) => self.plugin_face(id),
                    _ => (ToolFace::Words(String::new()), String::new()),
                };
                ShelfCard {
                    address,
                    name,
                    about,
                    face,
                }
            })
            .collect();
        out.sort_by_key(|c| !self.settings.bookmarked(&c.address.to_string()));
        out
    }

    /// What a kept tool's card shows, from what it takes in, and its line.
    fn tool_face(&self, id: &str) -> (ToolFace, String) {
        let Some(p) = self.tools.plugins.iter().find(|p| p.id == id) else {
            return (ToolFace::Words(String::new()), String::new());
        };
        let fields = || p.actions.iter().flat_map(|a| &a.fields);
        let colour = fields()
            .find(|f| f.kind == FieldKind::Colour)
            .and_then(|f| {
                let hex = f.default.as_ref()?;
                Some((crate::components::read_colour(hex)?, hex.to_uppercase()))
            });
        let face = if let Some((from, to)) = &p.example {
            ToolFace::Example(from.clone(), to.clone())
        } else if let Some((colour, hex)) = colour {
            ToolFace::Colour(colour, hex)
        } else if fields().any(|f| f.kind == FieldKind::Range) {
            ToolFace::Film
        } else if fields().any(|f| f.kind == FieldKind::File) {
            ToolFace::Sizes(self.newest_saved_picture())
        } else {
            return (ToolFace::Words(p.about.clone()), String::new());
        };
        (face, p.about.clone())
    }

    fn plugin_face(&self, id: &str) -> (ToolFace, String) {
        use crate::first_party::{
            accounts, clipboard_view, colours, ghost, markup, pc, recorder, skills, unmade,
        };
        let with = |face, about: &str| (face, about.to_string());
        let shown = &self.faces.shown;
        match id {
            accounts::ID if !shown.accounts.is_empty() => with(
                ToolFace::Keys(
                    shown
                        .accounts
                        .iter()
                        .map(|a| (a.name.clone(), a.site.clone(), a.email.clone()))
                        .collect(),
                ),
                "Which account you have where",
            ),
            skills::ID if !shown.skills.is_empty() => with(
                ToolFace::Names(shown.skills.clone()),
                "What your AI tools can do, sorted",
            ),
            markup::ID => with(
                ToolFace::Snip(self.newest_saved_picture().or(shown.dunes.clone())),
                "Cut a piece of the screen, draw on it",
            ),
            clipboard_view::ID => with(
                ToolFace::Fan(shown.copies.clone()),
                "Every picture you copied",
            ),
            recorder::ID => with(
                ToolFace::Recording(shown.recording.clone(), shown.length.clone()),
                "Your screen, without the apps you hide",
            ),
            pc::ID => with(
                ToolFace::Switches(vec![
                    ("Game launcher", false),
                    ("Updater", true),
                    ("Chat app", false),
                ]),
                "What starts with your PC",
            ),
            colours::ID if !shown.colours.is_empty() => with(
                ToolFace::Swatches(shown.colours.clone()),
                "Copy any colour you see",
            ),
            ghost::ID => with(
                ToolFace::Ghost(shown.dunes.clone()),
                "A see-through picture or script on top",
            ),
            unmade::ID => with(
                ToolFace::Struck(shown.arch.clone(), "made with AI"),
                "Takes the hidden AI label out of a picture",
            ),
            _ => {
                let about = self
                    .tier2
                    .iter()
                    .map(|r| r.info())
                    .find(|i| i.id == id)
                    .map_or("", |i| i.about);
                with(ToolFace::Words(about.into()), "")
            }
        }
    }

    fn tool_card(
        &self,
        key: &str,
        card: ShelfCard,
        tall: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sidebar = (self.sidebar_names(window), self.sidebar_px(window));
        let icon = super::shell::place_icon(&card.address);
        let pal = self.theme_mode.palette();
        let drag = SideDrag::card(&card.address, &card.name, icon, sidebar, pal, window);
        let pinned = self.settings.bookmarked(&card.address.to_string());
        let view = cx.entity().downgrade();
        ThingCard::new(
            self.theme_mode.palette(),
            format!("{key}-{}", card.address),
            card.address,
            Thing::Tool {
                name: card.name,
                about: card.about,
                face: card.face,
                pinned,
            },
        )
        .when(tall, |c| c.tall())
        .drag(drag, self.shell.side.clone())
        .on_go(self.go_handler(cx))
        .on_menu(self.go_menu_handler(cx))
        .on_star(Rc::new(move |address, _, cx| {
            let _ = view.update(cx, |this, cx| {
                let on = !this.settings.bookmarked(&address.to_string());
                this.set_bookmark(address, on, cx);
            });
        }))
        .into_any_element()
    }

    pub(super) fn render_shelf(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.theme_mode.palette();
        let mut tools: Vec<AnyElement> = self
            .shelf()
            .into_iter()
            .map(|card| self.tool_card("shelf", card, true, window, cx))
            .collect();
        let empty = tools.is_empty();
        let view = cx.entity().downgrade();
        tools.push(
            ThingCard::new(
                pal,
                "shelf-new",
                Address::Tools,
                Thing::Empty("Make a new one"),
            )
            .tall()
            .on_go(Rc::new(move |_, _, _, cx| {
                let _ = view.update(cx, |this, cx| this.copy_tool_brief(cx));
            }))
            .into_any_element(),
        );
        let width = theme::layout_width(window) - theme::PAGE_EDGE_PX * 2.0;
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(
                PageTop::new(pal, "Plugins")
                    .child(
                        Button::new("tools-manage", "Turn on or off", pal)
                            .kind(ButtonKind::Quiet)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.go_to(&Address::Settings, How::Here, window, cx);
                            })),
                    )
                    .child(
                        Button::new("tools-new", "Make a new one", pal)
                            .on_click(cx.listener(|this, _, _, cx| this.copy_tool_brief(cx))),
                    ),
            )
            .child(at_the_edges(if empty {
                crate::components::empty_state(
                    "No plugins are on. Make one with an agent, or turn one on in Settings.",
                    pal,
                )
                .into_any_element()
            } else {
                grid(
                    tools,
                    theme::TOOL_CARD_MIN_W_PX,
                    width,
                    theme::INSIDE_GAP_PX,
                    false,
                )
            }))
            .into_any_element()
    }

    /// The line over a tool: back to the shelf, and its name.
    pub(super) fn tool_top(
        &self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut top = match &self.active_page {
            ActivePage::Plugin(id) => self
                .tier2
                .iter()
                .find(|r| r.info().id == id.as_str())
                .map(|r| r.top(window, cx)),
            _ => None,
        }
        .unwrap_or_default();
        let pal = self.theme_mode.palette();
        PageTop::new(pal, name)
            .before(
                Button::new("tool-shelf", "\u{2190} Plugins", pal)
                    .kind(ButtonKind::Quiet)
                    .keyboard()
                    .tooltip("Back to all plugins", None)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.go_to(&Address::Tools, How::Here, window, cx);
                    })),
            )
            .when_some(top.beside.take(), |t, el| t.beside(el))
            .when_some(top.end.take(), |t, el| t.child(el))
            .into_any_element()
    }

    /// Copies what to tell an agent so it can build a tool for Inline.
    fn copy_tool_brief(&mut self, cx: &mut Context<Self>) {
        self.copy_words(
            "Build me a plugin for Inline. Run `inl plugin guide` first and follow it. \
             The plugin should: "
                .into(),
            "Copied. Paste it to an agent and say what the plugin should do.",
            cx,
        );
    }

    /// Copies words and says so.
    pub(super) fn copy_words(&mut self, words: String, said: &str, cx: &mut Context<Self>) {
        if self.clipboard_allowed {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(words));
        }
        self.push_toast(said.into(), None, None, cx);
    }

    // ---- Every project, every profile ----------------------------------------------------

    /// Every profile, in the sidebar's order, with the ones inside it in it.
    fn profile_faces(&self) -> Vec<ProfileFace> {
        let face = |p: &inline_core::Profile| {
            let about = format!("profile:{}", p.name);
            let cover = self.place_pictures(&Target::Profile(p.name.clone()));
            ProfileFace {
                name: p.name.clone(),
                title: p.title(),
                when: inline_core::first_sentence(&p.when()).unwrap_or_default(),
                pictures: cover,
                references: self.reference_count(p),
                rules: p.rules.len(),
                boards: self
                    .boards
                    .list
                    .iter()
                    .filter(|b| b.about.as_deref() == Some(about.as_str()))
                    .count(),
                inside: Vec::new(),
            }
        };
        let mut out: Vec<ProfileFace> = Vec::new();
        for e in &self.page.switcher {
            let Some(p) = self.profiles_cache.iter().find(|p| p.name == e.name) else {
                continue;
            };
            let over = e.name.split('/').next().unwrap_or_default();
            match out.iter_mut().find(|o| o.name == over) {
                Some(o) => o.inside.push(face(p)),
                None => out.push(face(p)),
            }
        }
        out
    }

    /// Every project or every profile, under a header that makes a new one. Where the
    /// sidebar's Projects and Profiles go.
    pub(super) fn render_place_index(
        &self,
        kind: Kind,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let pal = self.theme_mode.palette();
        let projects = kind == Kind::Projects;
        let cards: Vec<AnyElement> = if projects {
            let mut all: Vec<_> = self.projects_cache.iter().collect();
            all.sort_by_key(|p| p.title().to_lowercase());
            all.into_iter()
                .map(|p| {
                    self.place_card(
                        "all",
                        Address::Project(p.name.clone(), false),
                        p.title(),
                        p.purpose().unwrap_or_default(),
                        cx,
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        let profiles = if projects {
            Vec::new()
        } else {
            self.profile_faces()
        };
        let (title, add, empty) = if projects {
            (
                "Projects",
                Button::new("places-add", "Add project", pal)
                    .kind(ButtonKind::Main)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.browse_project_folders(window, cx)),
                    ),
                "No projects yet. Add a folder you work in with Add project.",
            )
        } else {
            (
                "Profiles",
                Button::new("places-add", "New profile", pal)
                    .icon(crate::assets::PLUS)
                    .kind(ButtonKind::Main)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.make_new(crate::components::Make::Profile, None, window, cx)
                    })),
                "No profiles yet. Make one with New profile.",
            )
        };
        let mut parts = vec![PageHeader::new(pal, title).trailing(add).into_any_element()];
        if !profiles.is_empty() {
            parts.push(
                crate::components::profile_index::ProfileIndex {
                    palette: pal,
                    all: profiles,
                    room_px: guide_width(window),
                    on_go: self.go_handler(cx),
                    on_menu: self.go_menu_handler(cx),
                }
                .into_any_element(),
            );
            return vec![crate::components::spells::spell_head(parts)];
        }
        if cards.is_empty() {
            parts.push(empty_state(empty, pal));
        } else {
            let width = guide_width(window);
            parts.push(grid(
                cards,
                theme::PLACE_MIN_W_PX,
                width,
                theme::PAPER_GAP_PX,
                false,
            ));
        }
        if projects {
            for p in &self.home.project_problems {
                parts.push(empty_state(p.clone(), pal));
            }
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_shows_words_not_marks() {
        let body = "# Title\n\n**Bold** start, *then* `code`.\n\n\n![](a.png)\n> said\n";
        assert_eq!(
            crate::notes_model::first_words(body),
            "Title\n\nBold start, then code.\n\nsaid"
        );
    }

    #[test]
    fn a_one_line_note_shows_its_line_once() {
        assert_eq!(words_under("Buy milk tomorrow", "Buy milk tomorrow\n"), "");
        assert_eq!(words_under("Title", "# Title\n\nMore here."), "More here.");
        assert_eq!(words_under("Other", "First\nSecond"), "First\nSecond");
    }

    #[test]
    fn only_an_address_on_its_own_is_a_website() {
        assert_eq!(as_url(" https://a.dev/x "), Some("https://a.dev/x".into()));
        assert_eq!(as_url("see https://a.dev"), None);
        assert_eq!(site_name("https://www.a.dev/x?y"), "a.dev");
    }
}
