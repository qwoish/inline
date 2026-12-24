//! Messages and previews in the window: what waits for
//! you in the inbox, the Messages page at the top of Library, and a preview opened over the
//! page. Read from `activity/`, which never reloads the vault: the watcher says when it
//! changes, and only this is read again.

use std::collections::HashMap;

use std::path::PathBuf;

use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, ParentElement, ScrollHandle,
    SharedString, Styled, Subscription, Window, div,
};
use gpui_component::input::{Input, InputState};
use inline_core::{AgentsOverview, Conversation, Message, Preview, YOU};

use crate::first_party::knock_tab::KnockLive;

use super::MainWindow;
use crate::components::inbox::InboxRow;
use crate::components::preview_view::{PreviewEvent, PreviewView};
use crate::components::{Button, ButtonKind, ClickHandler};
use crate::tabs::Address;
use crate::theme::{self, TextStyled};

#[derive(Default)]
pub(super) struct MessagesUi {
    /// Every conversation, newest first.
    pub convs: Vec<Conversation>,
    /// Every preview, by id.
    pub previews: HashMap<String, Preview>,
    /// Agents running `inl msg wait` now.
    pub listening: Vec<String>,
    /// What each preview on a board says under it: its name and where it stands.
    pub words: HashMap<String, (String, String)>,
    /// The inbox row whose reply box is open: the message, and the box.
    reply: Option<(String, Entity<InputState>)>,
    /// The box at the foot of a conversation.
    pub(super) page_input: Option<Entity<InputState>>,
    /// The preview open over the page.
    pub preview: Option<(Entity<PreviewView>, Subscription)>,
    /// Project titles by name, for labels.
    pub(super) titles: HashMap<String, String>,
    /// The picture you drew on, by the message you sent it with.
    pub(super) drawn: HashMap<String, PathBuf>,
    /// The conversation's scroll, and what it last showed: it goes to the newest message
    /// when you open one or a message comes.
    pub(super) talk_scroll: ScrollHandle,
    pub(super) talk_shown: (String, usize),
    /// Which chats were open when `overview` was made.
    pub chats: inline_core::Chats,
    /// Moves the figures while the Knock page shows, and how often it did.
    pub moving: Option<gpui::Task<()>>,
    pub beat: usize,
    /// Every agent on the Knock page.
    pub overview: AgentsOverview,
    /// What Knock's bar said last.
    pub(super) knock: KnockLive,
    /// Earlier agents past the first few are shown.
    pub show_older: bool,
    /// Boards messages point to: their title and first pictures, by file name.
    pub(super) boards: HashMap<String, (String, Vec<PathBuf>)>,
    /// The Knock page's scroll.
    pub knock_scroll: ScrollHandle,
}

impl MessagesUi {
    /// A message or an answer typed and not sent.
    pub(super) fn has_unsent(&self, cx: &gpui::App) -> bool {
        let reply = self.reply.as_ref().map(|(_, i)| i);
        reply
            .into_iter()
            .chain(&self.page_input)
            .any(|i| !i.read(cx).value().trim().is_empty())
    }
}

/// The newest message in a conversation that waits for you.
pub(super) fn waiting_for_you(c: &Conversation) -> Option<&Message> {
    c.messages.iter().rev().find(|m| m.to == YOU && m.is_open())
}

/// Who's in it besides you, by name.
pub(super) fn others(c: &Conversation) -> Vec<String> {
    c.people().into_iter().filter(|p| p != YOU).collect()
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Milliseconds since 1970, now.
pub(super) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// When something happened: "13:52", "yesterday 13:52" or "18 December".
pub(super) fn said_at(ms: u64) -> String {
    let (day, time) = clock(ms);
    match day.as_str() {
        "" => String::new(),
        "Today" => time,
        "Yesterday" => format!("yesterday {time}"),
        d => d.to_string(),
    }
}

/// A day as a heading (Today, Yesterday, 18 December) and a time (14:02).
pub(super) fn clock(ms: u64) -> (String, String) {
    let Some(t) = crate::platform::local_time(ms / 1000) else {
        return (String::new(), String::new());
    };
    let date = format!("{:04}-{:02}-{:02}", t.year, t.month, t.day);
    let day = if date == crate::notes_model::local_date_in(0) {
        "Today".to_string()
    } else if date == crate::notes_model::local_date_in(-1) {
        "Yesterday".to_string()
    } else {
        format!(
            "{} {}",
            t.day,
            MONTHS[(t.month as usize).saturating_sub(1).min(11)]
        )
    };
    (day, format!("{:02}:{:02}", t.hour, t.minute))
}

impl MainWindow {
    /// The watcher saw messages or previews change.
    pub fn activity_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_activity(cx);
    }

    /// Reads messages and previews again, and puts new previews on their boards.
    /// Opens what agents asked to show, each in a tab behind the one you're on.
    fn open_for_agents(&mut self, cx: &mut Context<Self>) {
        for s in self.vault.take_shown() {
            let Some(address) = crate::tabs::Address::parse(&s.at) else {
                continue;
            };
            let title = self.title_of(&address);
            self.shell.tabs.open(address, &title, false);
            self.keep_tabs();
            self.push_toast(
                format!("{} opened a tab for you: {title}.", s.by),
                None,
                None,
                cx,
            );
        }
    }

    pub(super) fn refresh_activity(&mut self, cx: &mut Context<Self>) {
        let placed = self.vault.place_previews().unwrap_or(0);
        if placed > 0 {
            self.reload_boards(cx);
        }
        self.open_for_agents(cx);
        let m = &mut self.messages;
        m.convs = self.vault.conversations();
        m.previews = self
            .vault
            .previews()
            .into_iter()
            .map(|p| (p.id.clone(), p))
            .collect();
        m.listening = self
            .vault
            .listening()
            .into_iter()
            .map(|l| l.agent)
            .collect();
        m.words = m
            .previews
            .values()
            .map(|p| (p.id.clone(), (p.title.clone(), p.sentence())))
            .collect();
        m.drawn = m
            .convs
            .iter()
            .flat_map(|c| c.messages.iter())
            .filter(|x| x.from == YOU)
            .filter_map(|x| {
                let picture = self
                    .vault
                    .feedback_of(x.preview.as_deref()?, &x.id)?
                    .picture?;
                Some((x.id.clone(), picture))
            })
            .collect();
        m.titles = self
            .projects_cache
            .iter()
            .map(|p| (p.name.clone(), p.title()))
            .collect();
        // A reply box for something that's been answered meanwhile closes.
        if let Some((id, _)) = &m.reply
            && !m
                .convs
                .iter()
                .any(|c| c.messages.iter().any(|x| &x.id == id && x.is_open()))
        {
            m.reply = None;
        }
        self.recompute_agents();
        let words = self.messages.words.clone();
        self.boards_preview_words(words, cx);
        if let Some((p, _)) = &self.messages.preview {
            p.update(cx, |p, cx| p.reload(cx));
        }
        cx.notify();
    }

    pub(super) fn project_title(&self, name: Option<&str>) -> Option<String> {
        let name = name?;
        Some(
            self.messages
                .titles
                .get(name)
                .cloned()
                .unwrap_or_else(|| name.to_string()),
        )
    }

    /// Conversations waiting for you, for the inbox's number and the sidebar's.
    pub(super) fn messages_waiting(&self) -> usize {
        self.messages
            .convs
            .iter()
            .filter(|c| waiting_for_you(c).is_some())
            .count()
    }

    // ---- a preview over the page ---------------------------------------------------------

    pub(super) fn open_preview(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.inbox_open = false;
        let pal = self.theme_mode.palette();
        let preview = match self.vault.preview(id) {
            Ok(p) => p,
            Err(_) => {
                self.push_toast("That preview isn't there any more.".into(), None, None, cx);
                return;
            }
        };
        let vault = self.vault.clone();
        let view = cx.new(|cx| PreviewView::new(vault, preview, pal, window, cx));
        let sub = cx.subscribe_in(
            &view,
            window,
            |this, _, ev: &PreviewEvent, window, cx| match ev {
                PreviewEvent::Close => this.close_preview(window, cx),
                PreviewEvent::Said(s) => this.push_toast(s.clone(), None, None, cx),
                PreviewEvent::Changed => this.refresh_activity(cx),
            },
        );
        view.read(cx).focus_handle().focus(window);
        self.messages.preview = Some((view, sub));
        cx.notify();
    }

    pub(super) fn close_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.messages.preview = None;
        self.focus_handle.focus(window);
        cx.notify();
    }

    pub(super) fn render_preview_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (view, _) = self.messages.preview.as_ref()?;
        let pal = self.theme_mode.palette();
        view.update(cx, |v, cx| v.set_palette(pal, cx));
        Some(view.clone().into_any_element())
    }

    // ---- the inbox -----------------------------------------------------------------------

    /// One row for each conversation waiting for you, then one that opens Messages.
    pub(super) fn message_inbox_rows(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<InboxRow> {
        let pal = self.theme_mode.palette();
        let mut rows = Vec::new();
        let waiting: Vec<Message> = self
            .messages
            .convs
            .iter()
            .filter_map(|c| waiting_for_you(c).cloned())
            .collect();
        for m in waiting {
            let place = self
                .project_title(m.project.as_deref())
                .map(|t| format!(" · {t}"))
                .unwrap_or_default();
            let label = format!("{}{place}", m.from);
            let id = m.id.clone();
            let done = id.clone();
            let done_btn: (String, ClickHandler) = (
                "Done".into(),
                Box::new(cx.listener(move |this, _, _, cx| {
                    let r = this.vault.ack_message(&done);
                    if let Err(e) = r {
                        this.push_toast(e.to_string(), None, None, cx);
                    }
                    this.refresh_activity(cx);
                })),
            );
            if let Some(p) = m.preview.clone() {
                rows.push(InboxRow {
                    said: None,
                    stance: None,
                    label,
                    text: m.text.clone(),
                    buttons: vec![
                        (
                            "Look at it".into(),
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.open_preview(&p, window, cx)
                            })),
                        ),
                        done_btn,
                    ],
                    extra: None,
                });
                continue;
            }
            let open = self
                .messages
                .reply
                .as_ref()
                .filter(|(r, _)| r == &id)
                .map(|(_, i)| i.clone());
            if let Some(input) = open {
                let send = id.clone();
                let field = div()
                    .flex()
                    .flex_col()
                    .gap(theme::s8())
                    .child(
                        div()
                            .rounded(theme::r_row())
                            .bg(pal.well)
                            .border(theme::hairline(window))
                            .border_color(pal.line)
                            .pl(theme::r(11.0))
                            .pr(theme::r(11.0))
                            .py(theme::r(9.0))
                            .min_h(theme::r(58.0))
                            .child(
                                Input::new(&input)
                                    .appearance(false)
                                    .bordered(false)
                                    .focus_bordered(false)
                                    .p_0()
                                    .text_token(theme::BODY),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s8())
                            .child(
                                Button::new(
                                    SharedString::from(format!("reply-send-{id}")),
                                    "Send",
                                    pal,
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.send_inbox_reply(&send, window, cx)
                                    },
                                )),
                            )
                            .child(
                                Button::new(
                                    SharedString::from(format!("reply-cancel-{id}")),
                                    "Cancel",
                                    pal,
                                )
                                .kind(ButtonKind::Quiet)
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.messages.reply = None;
                                        cx.notify();
                                    },
                                )),
                            ),
                    );
                rows.push(InboxRow {
                    said: None,
                    stance: None,
                    label,
                    text: m.text.clone(),
                    buttons: Vec::new(),
                    extra: Some(field.into_any_element()),
                });
                continue;
            }
            let reply = id.clone();
            rows.push(InboxRow {
                said: None,
                stance: None,
                label,
                text: m.text.clone(),
                buttons: vec![
                    (
                        "Reply".into(),
                        Box::new(cx.listener(move |this, _, window, cx| {
                            let input = cx.new(|cx| {
                                InputState::new(window, cx)
                                    .multi_line(true)
                                    .auto_grow(2, 8)
                                    .placeholder("Your answer")
                            });
                            input.update(cx, |i, cx| i.focus(window, cx));
                            this.messages.reply = Some((reply.clone(), input));
                            cx.notify();
                        })),
                    ),
                    done_btn,
                ],
                extra: None,
            });
        }
        let o = &self.messages.overview;
        if !o.working.is_empty() || !o.earlier.is_empty() {
            let text = "Who's working, and who worked earlier.".to_string();
            rows.push(InboxRow {
                said: None,
                stance: None,
                label: "Knock".into(),
                text,
                buttons: vec![(
                    "Open Knock".into(),
                    Box::new(cx.listener(|this, _, window, cx| {
                        this.inbox_open = false;
                        this.go_to(&Address::Messages, crate::components::How::Here, window, cx);
                    })),
                )],
                extra: None,
            });
        }
        rows
    }

    fn send_inbox_reply(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, input)) = self.messages.reply.clone() else {
            return;
        };
        let text = input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        match self.vault.reply_message(id, &text) {
            Ok(s) => {
                self.messages.reply = None;
                let said = format!("Sent to {}.", s.to);
                self.push_toast(said, None, None, cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
        let _ = window;
        self.refresh_activity(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use inline_core::Answer;

    fn msg(id: &str, from: &str, to: &str, answered_by: &[&str]) -> Message {
        Message {
            id: id.into(),
            thread: "T".into(),
            reply_to: None,
            from: from.into(),
            to: to.into(),
            project: None,
            created: String::new(),
            text: String::new(),
            preview: None,
            version: None,
            board: None,
            answered: answered_by
                .iter()
                .map(|b| Answer {
                    by: (*b).into(),
                    at: String::new(),
                    replied: false,
                    rel: String::new(),
                })
                .collect(),
            rel: String::new(),
        }
    }

    fn conv(messages: Vec<Message>) -> Conversation {
        Conversation {
            thread: "T".into(),
            waiting: messages.iter().any(Message::is_open),
            messages,
        }
    }

    #[test]
    fn only_what_is_open_and_for_you_waits() {
        let answered = conv(vec![msg("1", "codex", "you", &["you"])]);
        assert!(waiting_for_you(&answered).is_none());
        let between = conv(vec![msg("1", "codex", "claude-code", &[])]);
        assert!(waiting_for_you(&between).is_none());
        let open = conv(vec![
            msg("1", "codex", "you", &["you"]),
            msg("2", "codex", "you", &[]),
        ]);
        assert_eq!(waiting_for_you(&open).map(|m| m.id.as_str()), Some("2"));
        assert_eq!(others(&open), vec!["codex".to_string()]);
    }
}
