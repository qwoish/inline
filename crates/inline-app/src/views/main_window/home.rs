//! Home, the Tools shelf, and every project or profile.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement, Window, div, prelude::*};
use inline_core::{FieldKind, NewNote, NewSaved, Note, Target};

use super::{ActivePage, MainWindow};
use crate::components::things::{Thing, ThingCard, ToolFace, at_the_edges, grid};
use crate::components::{
    Button, ButtonKind, GoHandler, HomePage, How, PageHeader, PageTop, empty_state, guide_width,
};
use crate::notes_model::words_under;
use crate::tabs::{Address, Kind, ProfileView};
use crate::theme;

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

    pub(super) fn render_home(&self, cx: &mut Context<Self>) -> HomePage {
        let recent = left_off(&self.recent)
            .into_iter()
            .map(|n| self.recent_card(n, cx))
            .collect();

        // The board changed last, then the project and the profile you were in last.
        let mut places = Vec::new();
        for b in self.boards.home.iter().take(super::boards::ON_HOME) {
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
            .map(|(a, name, face)| self.tool_card("home", a, name, face, false, cx))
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

    /// Every tool with what its tile shows, the pinned ones first.
    fn shelf(&self) -> Vec<(Address, String, ToolFace)> {
        let picture = || self.newest_saved_picture();
        let mut out: Vec<(Address, String, ToolFace)> = self
            .tool_places()
            .into_iter()
            .map(|(a, name)| {
                let face = match &a {
                    Address::Tool(id) => self.tool_face(id, picture()),
                    Address::Plugin(id) => self.plugin_face(id, picture()),
                    _ => ToolFace::Words(String::new()),
                };
                (a, name, face)
            })
            .collect();
        out.sort_by_key(|(a, _, _)| !self.settings.bookmarked(&a.to_string()));
        out
    }

    /// What a kept tool's tile shows, from what it takes in.
    fn tool_face(&self, id: &str, picture: Option<PathBuf>) -> ToolFace {
        let Some(p) = self.tools.plugins.iter().find(|p| p.id == id) else {
            return ToolFace::Words(String::new());
        };
        if let Some((from, to)) = &p.example {
            return ToolFace::Example(from.clone(), to.clone());
        }
        let fields = || p.actions.iter().flat_map(|a| &a.fields);
        if let Some(f) = fields().find(|f| f.kind == FieldKind::Colour)
            && let Some(hex) = &f.default
            && let Some(colour) = crate::components::read_colour(hex)
        {
            return ToolFace::Colour(colour, hex.to_uppercase());
        }
        if fields().any(|f| f.kind == FieldKind::Range) {
            return ToolFace::Film;
        }
        if fields().any(|f| f.kind == FieldKind::File) {
            return ToolFace::Sizes(picture);
        }
        ToolFace::Words(p.about.clone())
    }

    fn plugin_face(&self, id: &str, picture: Option<PathBuf>) -> ToolFace {
        if id == crate::first_party::markup::ID
            && let Some(path) = picture
        {
            return ToolFace::Picture(path);
        }
        if id == crate::first_party::clipboard_view::ID {
            return ToolFace::Stack;
        }
        if id == crate::first_party::knock_tab::ID {
            return match &self.tools.knock_waiting {
                Some(_) => ToolFace::Example("Knock".into(), "An agent wants the mouse".into()),
                None => ToolFace::Words("No agent wants the mouse.".into()),
            };
        }
        let about = self
            .tier2
            .iter()
            .map(|r| r.info())
            .find(|i| i.id == id)
            .map_or("", |i| i.about);
        ToolFace::Words(about.into())
    }

    fn tool_card(
        &self,
        key: &str,
        address: Address,
        name: String,
        face: ToolFace,
        tall: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pinned = self.settings.bookmarked(&address.to_string());
        let view = cx.entity().downgrade();
        ThingCard::new(
            self.theme_mode.palette(),
            format!("{key}-{address}"),
            address,
            Thing::Tool { name, face, pinned },
        )
        .when(tall, |c| c.tall())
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
        let tools: Vec<AnyElement> = self
            .shelf()
            .into_iter()
            .map(|(a, name, face)| self.tool_card("shelf", a, name, face, true, cx))
            .collect();
        let empty = tools.is_empty();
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
                grid(tools, 250.0, width, 20.0, false)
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

    /// Every project or every profile, as the same cards Home shows, under a header that makes
    /// a new one. Where the sidebar's Projects and Profiles go.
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
            // In the sidebar's order, so one inside another follows it.
            self.page
                .switcher
                .iter()
                .map(|e| {
                    let when = self
                        .profiles_cache
                        .iter()
                        .find(|p| p.name == e.name)
                        .map(|p| p.when())
                        .unwrap_or_default();
                    self.place_card(
                        "all",
                        Address::Profile(e.name.clone(), ProfileView::Guide),
                        e.title.clone(),
                        when,
                        cx,
                    )
                })
                .collect()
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
                    .kind(ButtonKind::Main)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.make_new(crate::components::Make::Profile, None, window, cx)
                    })),
                "No profiles yet. Make one with New profile.",
            )
        };
        let mut parts = vec![PageHeader::new(pal, title).trailing(add).into_any_element()];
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
