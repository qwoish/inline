//! Messages and previews in the window: what waits for
//! you in the inbox, the Messages page at the top of Library, and a preview opened over the
//! page. Read from `activity/`, which never reloads the vault: the watcher says when it
//! changes, and only this is read again.

use std::collections::HashMap;

use gpui::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Subscription, Window, div, prelude::FluentBuilder,
};
use gpui_component::input::{Input, InputState};
use inline_core::{Conversation, Message, Preview, YOU};

use super::{ActivePage, MainWindow};
use crate::components::inbox::InboxRow;
use crate::components::page_list::{ListGroup, ListRow};
use crate::components::preview_view::{PreviewEvent, PreviewView};
use crate::components::{Button, ButtonKind, ClickHandler, empty_state};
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
    page_input: Option<Entity<InputState>>,
    /// The preview open over the page.
    pub preview: Option<(Entity<PreviewView>, Subscription)>,
    /// Project titles by name, for labels.
    titles: HashMap<String, String>,
}

/// The newest message in a conversation that waits for you.
fn waiting_for_you(c: &Conversation) -> Option<&Message> {
    c.messages.iter().rev().find(|m| m.to == YOU && m.is_open())
}

/// Who's in it besides you, by name.
fn others(c: &Conversation) -> Vec<String> {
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

/// A message's day as a heading (Today, Yesterday, 18 December) and its time (14:02).
fn when(m: &Message) -> (String, String) {
    let Some(t) = crate::platform::local_time(m.millis() / 1000) else {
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
    pub(super) fn refresh_activity(&mut self, cx: &mut Context<Self>) {
        let placed = self.vault.place_previews().unwrap_or(0);
        if placed > 0 {
            self.reload_boards(cx);
        }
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
        let words = m.words.clone();
        self.boards_preview_words(words, cx);
        if let Some((p, _)) = &self.messages.preview {
            p.update(cx, |p, cx| p.reload(cx));
        }
        cx.notify();
    }

    fn listening_to(&self, agent: &str) -> bool {
        self.messages
            .listening
            .iter()
            .any(|l| l.eq_ignore_ascii_case(agent))
    }

    fn project_title(&self, name: Option<&str>) -> Option<String> {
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
                let hears = if self.listening_to(&m.from) {
                    format!("{} is listening", m.from)
                } else {
                    format!("{} reads it at its next start", m.from)
                };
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
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_token(theme::SMALL)
                                    .text_color(pal.muted)
                                    .child(hears),
                            ),
                    );
                rows.push(InboxRow {
                    label,
                    text: m.text.clone(),
                    buttons: Vec::new(),
                    extra: Some(field.into_any_element()),
                });
                continue;
            }
            let reply = id.clone();
            rows.push(InboxRow {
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
        if !self.messages.convs.is_empty() {
            let between = self
                .messages
                .convs
                .iter()
                .filter(|c| !c.people().iter().any(|p| p == YOU))
                .count();
            let text = match between {
                0 => "Every conversation with agents.".to_string(),
                n => format!(
                    "Every conversation, and {} between agents.",
                    inline_core::count_word(n)
                ),
            };
            rows.push(InboxRow {
                label: "Messages".into(),
                text,
                buttons: vec![(
                    "All messages".into(),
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
                let said = if s.heard_now {
                    format!("Sent to {}. It's listening, so it has it now.", s.to)
                } else {
                    format!("Sent to {}. It reads it at its next start.", s.to)
                };
                self.push_toast(said, None, None, cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
        let _ = window;
        self.refresh_activity(cx);
    }

    // ---- the Messages page ---------------------------------------------------------------

    /// What a conversation is called in the list and on its tab.
    pub(super) fn conversation_title(&self, thread: &str) -> String {
        self.messages
            .convs
            .iter()
            .find(|c| c.thread == thread)
            .map(|c| {
                let names = others(c);
                let mut t = names.join(", ");
                if c.people().iter().any(|p| p == YOU) {
                    t = if names.is_empty() {
                        "You".into()
                    } else {
                        format!("{t} and you")
                    };
                }
                t
            })
            .unwrap_or_else(|| "A conversation".into())
    }

    pub(super) fn message_groups(&self) -> Vec<ListGroup> {
        let row = |c: &Conversation| {
            let place = self
                .project_title(c.first().project.as_deref())
                .map(|t| format!(" · {t}"))
                .unwrap_or_default();
            ListRow {
                address: Address::Conversation(c.thread.clone()),
                title: format!("{}{place}", others(c).join(", ")),
            }
        };
        let convs = &self.messages.convs;
        let with_you = |c: &&Conversation| c.people().iter().any(|p| p == YOU);
        vec![
            ListGroup {
                heading: "Waiting for you".into(),
                rows: convs
                    .iter()
                    .filter(|c| waiting_for_you(c).is_some())
                    .map(row)
                    .collect(),
            },
            ListGroup {
                heading: "Between agents".into(),
                rows: convs.iter().filter(|c| !with_you(c)).map(row).collect(),
            },
            ListGroup {
                heading: "Answered".into(),
                rows: convs
                    .iter()
                    .filter(|c| with_you(c) && waiting_for_you(c).is_none())
                    .map(row)
                    .collect(),
            },
        ]
    }

    pub(super) fn open_messages(
        &mut self,
        thread: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_page_state();
        if self.messages.convs.is_empty() {
            self.refresh_activity(cx);
        }
        // What waits for you opens first.
        let thread = thread.or_else(|| {
            let convs = &self.messages.convs;
            convs
                .iter()
                .find(|c| waiting_for_you(c).is_some())
                .or_else(|| convs.first())
                .map(|c| c.thread.clone())
        });
        if self.messages.page_input.is_none() {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .multi_line(true)
                    .auto_grow(2, 10)
            });
            self.messages.page_input = Some(input);
        }
        self.active_page = ActivePage::Messages(thread);
        cx.notify();
    }

    /// Whom writing into a conversation goes to: whoever wrote last that isn't you, else
    /// whoever you wrote to. And the message it answers.
    fn answer_target(c: &Conversation) -> Option<(String, String)> {
        let m = c
            .messages
            .iter()
            .rev()
            .find(|m| m.from != YOU)
            .or_else(|| c.messages.last())?;
        let to = if m.from == YOU {
            m.to.clone()
        } else {
            m.from.clone()
        };
        Some((m.id.clone(), to))
    }

    fn send_on_page(&mut self, thread: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.messages.page_input.clone() else {
            return;
        };
        let text = input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some((id, _)) = self
            .messages
            .convs
            .iter()
            .find(|c| c.thread == thread)
            .and_then(Self::answer_target)
        else {
            return;
        };
        match self.vault.reply_message(&id, &text) {
            Ok(_) => input.update(cx, |i, cx| i.set_value("", window, cx)),
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
        self.refresh_activity(cx);
    }

    pub(super) fn render_messages_page(
        &mut self,
        thread: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pal = self.theme_mode.palette();
        let Some(c) = thread
            .as_ref()
            .and_then(|t| self.messages.convs.iter().find(|c| &c.thread == t))
            .cloned()
        else {
            return div()
                .pt(theme::s32())
                .child(empty_state(
                    "When an agent writes to you, or agents write to each other, it shows here.",
                    pal,
                ))
                .into_any_element();
        };
        let title = self.conversation_title(&c.thread);
        let place = self
            .project_title(c.first().project.as_deref())
            .map(|t| format!("About {t}. "))
            .unwrap_or_default();
        let (on, off): (Vec<String>, Vec<String>) =
            others(&c).into_iter().partition(|a| self.listening_to(a));
        let hears = match (on.len(), off.len()) {
            (0, 1) => format!("{} reads what's new at its next start.", off[0]),
            (0, _) => "They read what's new at their next start.".to_string(),
            (1, 0) => format!("{} is listening.", on[0]),
            (_, 0) => "They're listening.".to_string(),
            _ => format!(
                "{} listening; {} reads what's new at its next start.",
                on.join(" and ") + if on.len() == 1 { " is" } else { " are" },
                off.join(" and ")
            ),
        };
        let line = format!("{place}{hears}");

        let mut talk = div().flex().flex_col().gap(theme::s16());
        let mut day_was = String::new();
        for m in &c.messages {
            let (day, time) = when(m);
            if day != day_was && !day.is_empty() {
                talk = talk.child(
                    div()
                        .text_token(theme::SMALL_MEDIUM)
                        .text_color(pal.muted)
                        .mb(theme::r(-6.0))
                        .child(day.clone()),
                );
                day_was = day;
            }
            let mine = m.from == YOU;
            let who = if mine {
                "You".to_string()
            } else {
                m.from.clone()
            };
            let to = match m.to.as_str() {
                YOU => "you".to_string(),
                inline_core::ANYONE => "any agent".to_string(),
                t => t.to_string(),
            };
            let preview = m
                .preview
                .as_ref()
                .filter(|p| self.messages.previews.contains_key(*p))
                .cloned();
            let mut said = div()
                .id(SharedString::from(format!("said-{}", m.id)))
                .flex()
                .flex_col()
                .gap(theme::r(3.0))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(theme::s4())
                        .child(
                            div()
                                .text_token(theme::BODY_STRONG)
                                .text_color(pal.text)
                                .child(who),
                        )
                        .child(
                            div()
                                .text_token(theme::BODY)
                                .text_color(pal.muted)
                                .child(format!("to {to} · {time}")),
                        ),
                )
                .child(
                    div()
                        .text_token(theme::BODY)
                        .text_color(pal.text)
                        .child(SharedString::from(m.text.clone())),
                )
                .when_some(preview, |el, p| {
                    el.child(
                        div().pt(theme::s4()).child(
                            Button::new(
                                SharedString::from(format!("said-open-{}", m.id)),
                                match m.version {
                                    Some(v) => format!("Open version {v}"),
                                    None => "Open the preview".into(),
                                },
                                pal,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| this.open_preview(&p, window, cx),
                            )),
                        ),
                    )
                });
            if mine {
                said = said
                    .rounded(theme::r_row())
                    .bg(pal.well)
                    .border(theme::hairline(window))
                    .border_color(pal.line)
                    .pl(theme::s12())
                    .pr(theme::s12())
                    .py(theme::r(10.0))
                    .mx(theme::r(-12.0));
            }
            talk = talk.child(said);
        }

        let target = Self::answer_target(&c).map(|(_, to)| to);
        let foot = self.messages.page_input.clone().map(|input| {
            let to = target.clone().unwrap_or_else(|| "them".into());
            let goes = if self.listening_to(&to) {
                format!("Goes to {to}, who wrote last. {to} is listening.")
            } else {
                format!("Goes to {to}, who wrote last. It reads it at its next start.")
            };
            let thread = c.thread.clone();
            div()
                .pt(theme::s24())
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
                        .gap(theme::s12())
                        .child(
                            Button::new("messages-send", "Send", pal)
                                .kind(ButtonKind::Main)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.send_on_page(&thread, window, cx)
                                })),
                        )
                        .child(
                            div()
                                .text_token(theme::SMALL)
                                .text_color(pal.muted)
                                .child(goes),
                        ),
                )
        });

        div()
            .w_full()
            .max_w(theme::r(700.0))
            .pt(theme::s24())
            .flex()
            .flex_col()
            .child(
                div()
                    .text_token(theme::TITLE)
                    .text_color(pal.text)
                    .child(title),
            )
            .child(
                div()
                    .pt(theme::s4())
                    .pb(theme::s24())
                    .text_token(theme::BODY)
                    .text_color(pal.muted)
                    .child(line),
            )
            .child(talk)
            .children(foot)
            .into_any_element()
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
    fn writing_into_a_conversation_goes_to_whoever_wrote_last_that_isnt_you() {
        let c = conv(vec![
            msg("1", "codex", "claude-code", &["claude-code"]),
            msg("2", "claude-code", "codex", &[]),
            msg("3", "you", "codex", &[]),
        ]);
        assert_eq!(
            MainWindow::answer_target(&c),
            Some(("2".into(), "claude-code".into()))
        );
        // Only you wrote: it goes to whom you wrote to.
        let mine = conv(vec![msg("1", "you", "codex", &[])]);
        assert_eq!(
            MainWindow::answer_target(&mine),
            Some(("1".into(), "codex".into()))
        );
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
