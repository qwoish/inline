//! Messages and previews in the window: what waits for
//! you in the inbox, the Messages page at the top of Library, and a preview opened over the
//! page. Read from `activity/`, which never reloads the vault: the watcher says when it
//! changes, and only this is read again.

use std::collections::HashMap;

use std::path::PathBuf;

use gpui::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, StyledImage,
    Subscription, Window, div, img, linear_color_stop, linear_gradient, prelude::FluentBuilder,
    svg,
};
use gpui_component::input::{Enter, Input, InputState};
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
    /// The picture you drew on, by the message you sent it with.
    drawn: HashMap<String, PathBuf>,
    /// The conversation's scroll, and what it last showed: it goes to the newest message
    /// when you open one or a message comes.
    talk_scroll: ScrollHandle,
    talk_shown: (String, usize),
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
        let words = m.words.clone();
        self.boards_preview_words(words, cx);
        if let Some((p, _)) = &self.messages.preview {
            p.update(cx, |p, cx| p.reload(cx));
        }
        cx.notify();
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
                let said = format!("Sent to {}.", s.to);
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
                    .auto_grow(1, 10)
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
            .map(|t| format!("About {t}."))
            .unwrap_or_default();
        let line = place.trim_end().to_string();
        let night = pal.mode == theme::ThemeMode::Night;
        // What's raised off the page, like Inline's keys: your messages and the box.
        let raised = if night { pal.surface_hi } else { pal.control };

        // The newest version anyone sent is shown large; the rest small.
        let newest = c
            .messages
            .iter()
            .rev()
            .find(|m| m.from != YOU && m.preview.is_some())
            .map(|m| m.id.clone());
        let picture = |m: &Message| -> Option<(String, u32, PathBuf)> {
            let id = m.preview.as_ref()?;
            let p = self.messages.previews.get(id)?;
            let v = match m.version {
                Some(n) => p.version(n)?,
                None => p.latest()?,
            };
            // Yours carries a picture only when you drew on it.
            let file = if m.from == YOU {
                self.messages.drawn.get(&m.id)?.clone()
            } else {
                v.path.clone()
            };
            Some((id.clone(), v.n, file))
        };

        let mut talk = div()
            .w_full()
            .max_w(theme::r(theme::CHAT_COLUMN_PX))
            .flex()
            .flex_col()
            .gap(theme::s20())
            .pt(theme::s24())
            .pb(theme::s16());
        let mut day_was = String::new();
        for m in &c.messages {
            let (day, time) = when(m);
            if day != day_was && !day.is_empty() {
                talk = talk.child(
                    div()
                        .w_full()
                        .flex()
                        .justify_center()
                        .text_token(theme::SMALL_MEDIUM)
                        .text_color(pal.muted)
                        .child(day.clone()),
                );
                day_was = day;
            }
            let mine = m.from == YOU;
            let shown = picture(m).map(|(preview, n, file)| {
                let big = newest.as_deref() == Some(m.id.as_str());
                let (w, h) = theme::chat_picture(big);
                div()
                    .id(SharedString::from(format!("said-pic-{}", m.id)))
                    .relative()
                    .w(w)
                    .h(h)
                    .rounded(theme::r_chat_picture())
                    .overflow_hidden()
                    .bg(pal.surface)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_preview(&preview, window, cx)
                    }))
                    .child(
                        img(file)
                            .size_full()
                            .rounded(theme::r_chat_picture())
                            .object_fit(ObjectFit::Cover),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(theme::r(6.0))
                            .bottom(theme::r(6.0))
                            .pl(theme::r(6.0))
                            .pr(theme::r(6.0))
                            .rounded(theme::r(5.0))
                            .bg(pal.over_picture().0)
                            .text_token(theme::SMALL_STRONG)
                            .text_color(pal.over_picture().1)
                            .child(n.to_string()),
                    )
                    .into_any_element()
            });
            // An agent's message about a preview whose picture can't be found still opens it.
            let shown = shown.or_else(|| {
                let id = m
                    .preview
                    .clone()
                    .filter(|id| !mine && self.messages.previews.contains_key(id))?;
                Some(
                    Button::new(
                        SharedString::from(format!("said-open-{}", m.id)),
                        "Open the preview",
                        pal,
                    )
                    .kind(ButtonKind::Quiet)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.open_preview(&id, window, cx)),
                    )
                    .into_any_element(),
                )
            });
            let said = if mine {
                // Yours: on the right, raised.
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(theme::s8())
                    .children(shown)
                    .child(
                        div()
                            .max_w(theme::r(theme::CHAT_BUBBLE_MAX_PX))
                            .rounded(theme::r(16.0))
                            .rounded_br(theme::r(6.0))
                            .bg(raised)
                            .shadow(pal.shadow_key(window))
                            .pl(theme::r(14.0))
                            .pr(theme::r(14.0))
                            .py(theme::r(9.0))
                            .text_token(theme::BODY)
                            .text_color(pal.text)
                            .child(SharedString::from(m.text.clone())),
                    )
            } else {
                // An agent's: on the page, under its name.
                let to = match m.to.as_str() {
                    YOU => String::new(),
                    inline_core::ANYONE => " to any agent".to_string(),
                    t => format!(" to {t}"),
                };
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(theme::r(3.0))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(theme::s8())
                            .child(
                                div()
                                    .text_token(theme::SMALL_STRONG)
                                    .text_color(pal.text)
                                    .child(format!("{}{to}", m.from)),
                            )
                            .child(
                                div()
                                    .text_token(theme::SMALL)
                                    .text_color(pal.muted)
                                    .child(time),
                            ),
                    )
                    .child(
                        div()
                            .text_token(theme::BODY)
                            .text_color(pal.ink)
                            .child(SharedString::from(m.text.clone())),
                    )
                    .when_some(shown, |el, pic| el.child(div().pt(theme::s4()).child(pic)))
            };
            talk = talk.child(said);
        }

        // Opening a conversation, or a new message in it, shows the newest.
        let shown_now = (c.thread.clone(), c.messages.len());
        if self.messages.talk_shown != shown_now {
            self.messages.talk_shown = shown_now;
            self.messages.talk_scroll.scroll_to_bottom();
            if let (Some(input), Some((_, to))) =
                (self.messages.page_input.clone(), Self::answer_target(&c))
            {
                input.update(cx, |i, cx| {
                    i.set_placeholder(format!("Write to {to}"), window, cx)
                });
            }
        }

        let foot = self.messages.page_input.clone().map(|input| {
            let empty = input.read(cx).value().trim().is_empty();
            let on_enter = c.thread.clone();
            let on_send = c.thread.clone();
            let breaks = input.clone();
            div()
                .w_full()
                .max_w(theme::r(theme::CHAT_COLUMN_PX))
                .pt(theme::s8())
                .pb(theme::s24())
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(theme::s12())
                        .rounded(theme::r(20.0))
                        .bg(raised)
                        .shadow(pal.shadow_lifted(window))
                        .pl(theme::r(18.0))
                        .pr(theme::r(11.0))
                        .py(theme::r(11.0))
                        .min_h(theme::r(58.0))
                        // Enter sends; Shift+Enter breaks the line.
                        .capture_action(cx.listener(move |this, a: &Enter, window, cx| {
                            if !a.secondary {
                                cx.stop_propagation();
                                this.send_on_page(&on_enter, window, cx);
                            }
                        }))
                        .capture_key_down(move |ev, window, cx| {
                            let k = &ev.keystroke;
                            if k.key == "enter" && k.modifiers.shift && !k.modifiers.control {
                                breaks.update(cx, |s, cx| s.insert("\n", window, cx));
                                cx.stop_propagation();
                            }
                        })
                        .child(
                            div().flex_1().min_w_0().child(
                                Input::new(&input)
                                    .appearance(false)
                                    .bordered(false)
                                    .focus_bordered(false)
                                    .p_0()
                                    .text_token(theme::BODY),
                            ),
                        )
                        // A filled circle with the arrow cut out: the arrow is the box's own colour.
                        .child(
                            div()
                                .id("messages-send")
                                .flex_none()
                                .size(theme::r(34.0))
                                .rounded_full()
                                .bg(pal.accent)
                                .opacity(if empty { 0.35 } else { 1.0 })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(!empty, |el| el.cursor_pointer())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.send_on_page(&on_send, window, cx)
                                }))
                                .child(
                                    svg()
                                        .path(crate::assets::ARROW_UP)
                                        .size(theme::r(18.0))
                                        .text_color(raised),
                                ),
                        ),
                )
        });

        let column = |el: gpui::Div| {
            div()
                .w_full()
                .flex()
                .justify_center()
                .pl(theme::s24())
                .pr(theme::s24())
                .child(el)
        };
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(column(
                div()
                    .w_full()
                    .max_w(theme::r(theme::CHAT_COLUMN_PX))
                    .pt(theme::s24())
                    .child(
                        div()
                            .text_token(theme::TITLE)
                            .text_color(pal.text)
                            .child(title),
                    )
                    .child(
                        div()
                            .pt(theme::s4())
                            .text_token(theme::BODY)
                            .text_color(pal.muted)
                            .child(line),
                    ),
            ))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .id("messages-talk")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.messages.talk_scroll)
                            .child(
                                div()
                                    .min_h_full()
                                    .flex()
                                    .flex_col()
                                    .justify_end()
                                    .child(column(talk)),
                            ),
                    )
                    // What scrolls up fades under the title instead of being cut.
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(theme::s24())
                            .bg(linear_gradient(
                                180.0,
                                linear_color_stop(pal.shell, 0.0),
                                linear_color_stop(pal.shell.opacity(0.0), 1.0),
                            )),
                    ),
            )
            .children(foot.map(column))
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
