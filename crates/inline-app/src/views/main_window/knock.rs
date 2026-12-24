//! Knock: every agent in one place. Everyone who's here now stands in
//! one room, those waiting for you first, with what they need under it, then who worked
//! earlier. An agent's own page holds
//! everything between you and it: its words and yours, its pictures, the boards it points
//! you to, its reviews, what it asked in Knock's bar, and its report.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    AnyElement, AppContext, Context, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, Window, div, linear_color_stop,
    linear_gradient, prelude::FluentBuilder, svg,
};
use gpui_component::input::{Enter, Input, InputState};
use inline_core::{AgentRow, AgentState, Message, Wait, YOU};

use super::messages::{clock, now_ms, others, said_at};
use super::{ActivePage, MainWindow};
use crate::components::agents::{AskRow, Click, PAGE_DOT, PastAgentRow, Room, Standing};
use crate::components::figures::{Pose, figure};
use crate::components::motion;
use crate::components::{Button, ButtonKind, How};
use crate::tabs::Address;
use crate::theme::{self, TextStyled};

/// Earlier agents shown before "Show older".
const EARLIER_SHOWN: usize = 8;
/// The most of an agent's question a card shows; its page has all of it.
const ASK_CHARS: usize = 220;

/// The figures move this often, and every so many of those Inline looks who left.
const BEAT: Duration = Duration::from_millis(650);
const LOOK_EVERY: usize = 9;

/// "started 13:31", or nothing when Inline doesn't know: an agent that only waits in
/// Knock's bar comes without a time.
fn started(ms: u64) -> String {
    if ms == 0 {
        String::new()
    } else {
        format!("started {}", said_at(ms))
    }
}

/// What an agent's figure does.
fn pose_of(a: &AgentRow) -> Pose {
    match a.state {
        _ if !a.waits.is_empty() => Pose::Asking,
        AgentState::Working if a.listening => Pose::Waiting,
        AgentState::Working => Pose::Working,
        AgentState::Finished(_) => Pose::Finished,
        AgentState::Quiet(_) => Pose::Gone,
    }
}

/// "Wants to use your mouse and keyboard for 5 minutes".
pub(super) fn input_words(seconds: u32) -> String {
    match seconds {
        0 => "Wants to use your mouse and keyboard".into(),
        s if s < 60 => format!("Wants to use your mouse and keyboard for {s} seconds"),
        s if s.div_ceil(60) == 1 => "Wants to use your mouse and keyboard for a minute".into(),
        s => format!(
            "Wants to use your mouse and keyboard for {} minutes",
            s.div_ceil(60)
        ),
    }
}

/// A click for the pieces in `components/agents.rs`, which know nothing of the window.
fn click(
    cx: &mut Context<MainWindow>,
    f: impl Fn(&mut MainWindow, &mut Window, &mut Context<MainWindow>) + 'static,
) -> Click {
    std::rc::Rc::new(cx.listener(move |this, _, window, cx| f(this, window, cx)))
}

impl MainWindow {
    /// Reads who's working again, from what's in the vault and what Knock's bar said last.
    pub(super) fn recompute_agents(&mut self) {
        self.messages.chats = self.vault.chats();
        let k = &self.messages.knock;
        self.messages.overview = inline_core::agents_overview(
            &self.vault.agent_sessions(),
            &self.messages.chats,
            &self.messages.listening,
            &self.messages.convs,
            &self.vault.reviews(),
            k.status.as_ref(),
            &k.done,
            now_ms(),
            u64::from(self.settings.earlier_after_hours) * 3_600_000,
        );
        // Boards messages point to, read again with the rest, so a renamed or removed board
        // shows as it is.
        self.messages.boards.clear();
        let wanted: Vec<String> = self
            .messages
            .convs
            .iter()
            .flat_map(|c| c.messages.iter())
            .filter_map(|m| m.board.clone())
            .filter(|b| !self.messages.boards.contains_key(b))
            .collect();
        for slug in wanted {
            let Ok(b) = self.vault.find_board(&slug) else {
                continue;
            };
            let pictures: Vec<PathBuf> = self
                .vault
                .board_things(&b)
                .into_values()
                .filter(|t| !t.note)
                .filter_map(|t| t.path)
                .filter(|p| {
                    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        matches!(
                            e.to_ascii_lowercase().as_str(),
                            "png" | "jpg" | "jpeg" | "webp" | "gif"
                        )
                    })
                })
                .take(3)
                .collect();
            self.messages.boards.insert(slug, (b.title, pictures));
        }
    }

    /// Knock's bar said something new.
    pub(super) fn sync_knock_live(&mut self, cx: &mut Context<Self>) {
        let live = cx
            .try_global::<crate::first_party::knock_tab::KnockLive>()
            .cloned()
            .unwrap_or_default();
        if live != self.messages.knock {
            self.messages.knock = live;
            self.recompute_agents();
            cx.notify();
        }
    }

    /// The agent a conversation is with: whoever in it isn't you.
    pub(super) fn agent_of_thread(&self, thread: &str) -> Option<String> {
        self.messages
            .convs
            .iter()
            .find(|c| c.thread == thread)
            .and_then(|c| others(c).into_iter().find(|p| p != inline_core::ANYONE))
    }

    /// What a conversation is called on its tab: the agent it's with.
    pub(super) fn conversation_title(&self, thread: &str) -> String {
        self.agent_of_thread(thread)
            .unwrap_or_else(|| "A conversation".into())
    }

    fn agent_row(&self, name: &str) -> Option<&AgentRow> {
        let o = &self.messages.overview;
        o.working
            .iter()
            .chain(o.earlier.iter())
            .find(|a| a.name.eq_ignore_ascii_case(name))
    }

    /// "claude-code · Lantern": the tool it runs in and its project, as far as they're known.
    fn agent_sub(&self, a: &AgentRow) -> String {
        let mut parts = Vec::new();
        if !a.tool.is_empty() && !a.tool.eq_ignore_ascii_case(&a.name) {
            parts.push(inline_core::tool_name(&a.tool));
        }
        if let Some(p) = self.project_title(a.project.as_deref()) {
            parts.push(p);
        }
        parts.join(" · ")
    }

    /// Moves the figures while the Knock page is in front of you, and looks now and then
    /// whether anyone left: a chat that's closed says nothing by itself.
    fn keep_knock_moving(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.messages.moving.is_some() {
            return;
        }
        self.messages.moving = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(BEAT).await;
                let go = this.update_in(cx, |this, window, cx| {
                    if !matches!(this.active_page, ActivePage::Messages(_))
                        || !window.is_window_active()
                    {
                        this.messages.moving = None;
                        return false;
                    }
                    this.messages.beat = this.messages.beat.wrapping_add(1);
                    let look = this.messages.beat.is_multiple_of(LOOK_EVERY);
                    if look && this.vault.chats() != this.messages.chats {
                        this.recompute_agents();
                        cx.notify();
                    } else if !motion::reduce_motion(cx) {
                        cx.notify();
                    }
                    true
                });
                if !matches!(go, Ok(true)) {
                    break;
                }
            }
        }));
    }

    /// Which of its two pictures a figure shows.
    fn beat(&self, cx: &gpui::App) -> usize {
        if motion::reduce_motion(cx) {
            0
        } else {
            self.messages.beat
        }
    }

    /// Everyone here now: agents with a name, then those that just came.
    fn standing(&self, cx: &mut Context<Self>) -> Vec<Standing> {
        let o = &self.messages.overview;
        let mut out: Vec<Standing> = o
            .working
            .iter()
            .map(|a| {
                let name = a.name.clone();
                let doing = if a.has_input_until.is_some() {
                    "Has your mouse and keyboard".to_string()
                } else {
                    a.doing.clone()
                };
                Standing {
                    name: a.name.clone().into(),
                    doing: doing.into(),
                    sub: self.agent_sub(a).into(),
                    figure: a.figure.clone(),
                    pose: pose_of(a),
                    tip: None,
                    on_open: Some(click(cx, move |this, window, cx| {
                        this.go(Address::Agent(name.clone()), window, cx)
                    })),
                }
            })
            .collect();
        out.extend(o.arrived.iter().map(|h| {
            let place = self.project_title(h.project.as_deref()).unwrap_or_else(|| {
                std::path::Path::new(&h.folder)
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });
            let project = h.project.clone();
            Standing {
                name: inline_core::tool_name(&h.tool).into(),
                doing: format!("Started {}", said_at(h.since_ms)).into(),
                sub: place.into(),
                figure: h.figure.clone(),
                pose: Pose::Working,
                tip: Some(format!("No name yet. It works in {}", h.folder).into()),
                on_open: project.map(|p| {
                    click(cx, move |this, window, cx| {
                        this.go(Address::Project(p.clone(), false), window, cx)
                    })
                }),
            }
        }));
        out
    }

    /// Every message to or from an agent, oldest first.
    fn agent_messages(&self, name: &str) -> Vec<Message> {
        let mut out: Vec<Message> = self
            .messages
            .convs
            .iter()
            .flat_map(|c| c.messages.iter())
            .filter(|m| m.from.eq_ignore_ascii_case(name) || m.to.eq_ignore_ascii_case(name))
            .cloned()
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    pub(super) fn open_messages(
        &mut self,
        agent: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_page_state();
        if self.messages.convs.is_empty() {
            self.refresh_activity(cx);
        }
        if self.messages.page_input.is_none() {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .multi_line(true)
                    .auto_grow(1, 10)
            });
            self.messages.page_input = Some(input);
        }
        self.active_page = ActivePage::Messages(agent);
        cx.notify();
    }

    fn send_to_agent(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.messages.page_input.clone() else {
            return;
        };
        let text = input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let msgs = self.agent_messages(name);
        let sent = match inline_core::agent_reply_target(&msgs, name) {
            Some(id) => self.vault.reply_message(&id, &text),
            None => {
                let project = self.agent_row(name).and_then(|a| a.project.clone());
                self.vault.send_message(name, project.as_deref(), &text)
            }
        };
        match sent {
            Ok(_) => input.update(cx, |i, cx| i.set_value("", window, cx)),
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
        self.refresh_activity(cx);
    }

    /// A message's picture: the version it's about, or for yours, the copy you drew on.
    fn message_picture(&self, m: &Message) -> Option<(String, u32, PathBuf)> {
        let id = m.preview.as_ref()?;
        let p = self.messages.previews.get(id)?;
        let v = match m.version {
            Some(n) => p.version(n)?,
            None => p.latest()?,
        };
        let file = if m.from == YOU {
            self.messages.drawn.get(&m.id)?.clone()
        } else {
            v.path.clone()
        };
        Some((id.clone(), v.n, file))
    }

    fn go(&mut self, to: Address, window: &mut Window, cx: &mut Context<Self>) {
        self.go_to(&to, How::Here, window, cx);
    }

    /// A board a message points to: its first pictures and its name, raised, and it opens it.
    fn board_link(
        &self,
        m: &Message,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pal = self.theme_mode.palette();
        let slug = m.board.clone()?;
        let (title, pictures) = self.messages.boards.get(&slug)?.clone();
        let night = pal.mode == theme::ThemeMode::Night;
        let raised = if night { pal.surface_hi } else { pal.control };
        let mut thumbs = div().flex().gap(theme::r(3.0));
        for p in pictures {
            thumbs = thumbs.child(
                crate::pictures::show(p)
                    .w(theme::r(38.0))
                    .h(theme::r(30.0))
                    .rounded(theme::r(5.0))
                    .object_fit(ObjectFit::Cover),
            );
        }
        Some(
            div()
                .id(SharedString::from(format!("said-board-{}", m.id)))
                .flex()
                .items_center()
                .gap(theme::s12())
                .pl(theme::r(7.0))
                .pr(theme::s12())
                .py(theme::r(7.0))
                .rounded(theme::r(11.0))
                .bg(raised)
                .shadow(pal.shadow_key(window))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.go(Address::Board(slug.clone()), window, cx)
                }))
                .child(thumbs)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_token(theme::SMALL_STRONG)
                                .text_color(pal.text)
                                .child(SharedString::from(title)),
                        )
                        .child(
                            div()
                                .text_token(theme::SMALL)
                                .text_color(pal.muted)
                                .child("Board"),
                        ),
                )
                .child(
                    svg()
                        .path(crate::assets::CHEVRON_RIGHT)
                        .size(theme::r(14.0))
                        .text_color(pal.muted),
                )
                .into_any_element(),
        )
    }

    /// A card in an agent's page: when, what it is, and its buttons.
    fn agent_card(
        &self,
        top: String,
        body: AnyElement,
        buttons: Vec<AnyElement>,
        window: &Window,
    ) -> gpui::Div {
        let pal = self.theme_mode.palette();
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::r(3.0))
            .pl(theme::s16())
            .pr(theme::s16())
            .py(theme::s12())
            .rounded(theme::r(12.0))
            .border(theme::hairline(window))
            .border_color(pal.line_strong)
            .child(
                div()
                    .text_token(theme::SMALL_MEDIUM)
                    .text_color(pal.muted)
                    .child(top),
            )
            .child(body)
            .when(!buttons.is_empty(), |el| {
                el.child(
                    div()
                        .pt(theme::s8())
                        .flex()
                        .flex_wrap()
                        .gap(theme::s8())
                        .children(buttons),
                )
            })
    }

    pub(super) fn render_messages_page(
        &mut self,
        agent: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match agent {
            Some(name) => self.render_agent_page(&name, window, cx),
            None => self.render_knock_page(window, cx),
        }
    }

    // ---- the Knock page --------------------------------------------------------------------

    fn render_knock_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.theme_mode.palette();
        let o = self.messages.overview.clone();
        let heading = |t: &'static str| {
            div()
                .pt(theme::s24())
                .pb(theme::s8())
                .text_token(theme::SMALL_MEDIUM)
                .text_color(pal.muted)
                .child(t)
        };
        let mut col = div()
            .w(theme::r(theme::KNOCK_COLUMN_PX))
            .flex_shrink()
            .min_w_0()
            .flex()
            .flex_col()
            .pt(theme::s24())
            .pb(theme::s32())
            .child(
                div()
                    .text_token(theme::TITLE)
                    .text_color(pal.text)
                    .child("Knock"),
            );

        // Questions asked in Knock's bar, which Inline can't put with an agent.
        if o.other_requests > 0 {
            let words = if o.other_requests == 1 {
                "A question is waiting in Knock's bar".to_string()
            } else {
                format!("{} questions are waiting in Knock's bar", o.other_requests)
            };
            col = col.child(
                div()
                    .mt(theme::s16())
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(theme::s12())
                    .pl(theme::s16())
                    .pr(theme::s8())
                    .py(theme::s8())
                    .rounded(theme::r(10.0))
                    .bg(pal.well)
                    .border(theme::hairline(window))
                    .border_color(pal.line)
                    .child(
                        div()
                            .flex_1()
                            .text_token(theme::BODY)
                            .text_color(pal.text)
                            .child(words),
                    )
                    .child(
                        Button::new("knock-other-answer", "Answer in Knock's bar", pal)
                            .kind(ButtonKind::Main)
                            .on_click(cx.listener(|this, _, _, cx| this.open_knock(cx))),
                    ),
            );
        }

        let here = self.standing(cx);
        let anyone = !here.is_empty();
        col = col.child(
            div()
                .pt(theme::s16())
                .child(Room::new(pal, here, self.beat(cx))),
        );

        // What they need from you, the oldest first.
        let mut asks: Vec<(u64, AskRow)> = Vec::new();
        for (i, a) in o.working.iter().enumerate() {
            for (j, (ms, w)) in a.waits.iter().enumerate() {
                let (text, button, on) = match w {
                    Wait::Message { text, .. } => {
                        let name = a.name.clone();
                        let short = inline_core::one_line(text);
                        let short = if short.chars().count() > ASK_CHARS {
                            let cut: String = short.chars().take(ASK_CHARS).collect();
                            format!("{}…", cut.trim_end())
                        } else {
                            short
                        };
                        let on = click(cx, move |this, window, cx| {
                            this.go(Address::Agent(name.clone()), window, cx)
                        });
                        (short, "Reply", on)
                    }
                    Wait::Review { id, title } => {
                        let id = id.clone();
                        let on = click(cx, move |this, window, cx| {
                            this.go(Address::Request(id.clone()), window, cx)
                        });
                        (format!("Wants your review: {title}"), "Review", on)
                    }
                    Wait::Input { seconds } => (
                        input_words(*seconds),
                        "Answer in Knock's bar",
                        click(cx, |this, _, cx| this.open_knock(cx)),
                    ),
                };
                asks.push((
                    *ms,
                    AskRow {
                        id: SharedString::from(format!("knock-ask-{i}-{j}")),
                        pal,
                        name: a.name.clone().into(),
                        text: text.into(),
                        when: match w {
                            Wait::Input { .. } => SharedString::default(),
                            _ => said_at(*ms).into(),
                        },
                        button: button.into(),
                        on,
                    },
                ));
            }
        }
        if !asks.is_empty() {
            asks.sort_by_key(|(ms, _)| *ms);
            col = col
                .child(heading("Needs you"))
                .children(asks.into_iter().map(|(_, a)| a));
        }

        if !o.earlier.is_empty() {
            let shown = if self.messages.show_older {
                o.earlier.len()
            } else {
                EARLIER_SHOWN.min(o.earlier.len())
            };
            let mut rows = div().w_full().flex().flex_col();
            for (i, a) in o.earlier.iter().take(shown).enumerate() {
                let (what, when) = match a.state {
                    AgentState::Finished(ms) => (
                        inline_core::first_sentence(&a.summary).unwrap_or_else(|| a.doing.clone()),
                        format!("Finished {}", said_at(ms)),
                    ),
                    AgentState::Quiet(ms) => {
                        (a.doing.clone(), format!("Last heard {}", said_at(ms)))
                    }
                    AgentState::Working => (a.doing.clone(), String::new()),
                };
                let name = a.name.clone();
                rows = rows.child(
                    PastAgentRow::new(
                        SharedString::from(format!("agent-past-{i}")),
                        pal,
                        &a.name,
                        (a.figure.clone(), matches!(a.state, AgentState::Finished(_))),
                        what,
                        when,
                        i == 0,
                    )
                    .on_open(cx.listener(move |this, _, window, cx| {
                        this.go(Address::Agent(name.clone()), window, cx)
                    })),
                );
            }
            col = col.child(heading("Earlier")).child(rows);
            if shown < o.earlier.len() {
                col = col.child(
                    div().pt(theme::s8()).flex().child(
                        Button::new("knock-older", "Show older", pal)
                            .kind(ButtonKind::Quiet)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.messages.show_older = true;
                                cx.notify();
                            })),
                    ),
                );
            }
        }

        if anyone {
            self.keep_knock_moving(window, cx);
        }

        div()
            .id("knock-page")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.messages.knock_scroll)
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .pl(theme::s24())
                    .pr(theme::s24())
                    .child(col),
            )
            .into_any_element()
    }

    // ---- one agent ----------------------------------------------------------------------

    fn render_agent_page(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pal = self.theme_mode.palette();
        let row = self.agent_row(name).cloned();
        let msgs = self.agent_messages(name);
        let night = pal.mode == theme::ThemeMode::Night;
        // What's raised off the page, like Inline's keys: your messages and the box.
        let raised = if night { pal.surface_hi } else { pal.control };
        let name = row.as_ref().map_or(name.to_string(), |a| a.name.clone());
        let sub = row.as_ref().map(|a| self.agent_sub(a)).unwrap_or_default();

        // The newest version anyone sent is shown large; the rest small.
        let newest = msgs
            .iter()
            .rev()
            .find(|m| m.from != YOU && m.preview.is_some())
            .map(|m| m.id.clone());

        // Its words and yours, and its reviews, by time.
        enum Item {
            Said(Box<Message>),
            Review(String, String),
        }
        let mut items: Vec<(u64, Item)> = msgs
            .iter()
            .map(|m| (m.millis(), Item::Said(Box::new(m.clone()))))
            .collect();
        if let Some(a) = &row {
            for (ms, w) in &a.waits {
                if let Wait::Review { id, title } = w {
                    items.push((*ms, Item::Review(id.clone(), title.clone())));
                }
            }
        }
        items.sort_by_key(|(ms, _)| *ms);

        // A set width that may shrink, not only a largest one: text inside a scrolled column is
        // measured against it, so wrapped lines count and the end can be scrolled to.
        let mut talk = div()
            .w(theme::r(theme::CHAT_COLUMN_PX))
            .flex_shrink()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(theme::s20())
            .pt(theme::s24())
            .pb(theme::s16());
        let mut day_was = String::new();
        for (ms, item) in items {
            let (day, time) = clock(ms);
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
            let m = match item {
                Item::Review(id, title) => {
                    let open = id.clone();
                    talk = talk.child(
                        self.agent_card(
                            time,
                            div()
                                .text_token(theme::BODY)
                                .text_color(pal.text)
                                .child(SharedString::from(format!("Wants your review: {title}")))
                                .into_any_element(),
                            vec![
                                Button::new(
                                    SharedString::from(format!("agent-review-{id}")),
                                    "Review",
                                    pal,
                                )
                                .kind(ButtonKind::Main)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.go(Address::Request(open.clone()), window, cx)
                                }))
                                .into_any_element(),
                            ],
                            window,
                        ),
                    );
                    continue;
                }
                Item::Said(m) => *m,
            };
            talk = talk.child(self.said(&m, &name, time, newest.as_deref(), raised, window, cx));
        }

        if let Some(a) = &row {
            // Waiting in Knock's bar for the mouse and keyboard.
            for (i, (_, w)) in a.waits.iter().enumerate() {
                let Wait::Input { seconds } = w else { continue };
                talk = talk.child(
                    self.agent_card(
                        "In Knock's bar".into(),
                        div()
                            .text_token(theme::BODY)
                            .text_color(pal.text)
                            .child(input_words(*seconds))
                            .into_any_element(),
                        vec![
                            Button::new(
                                SharedString::from(format!("agent-knock-{i}")),
                                "Answer in Knock's bar",
                                pal,
                            )
                            .kind(ButtonKind::Main)
                            .on_click(cx.listener(|this, _, _, cx| this.open_knock(cx)))
                            .into_any_element(),
                        ],
                        window,
                    ),
                );
            }
            // Its report: what it said it did, last time it finished.
            if !a.summary.is_empty() {
                let copy = a.summary.clone();
                let mut buttons = vec![
                    Button::new("agent-copy-report", "Copy report", pal)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy.clone()));
                            this.push_toast("Copied the report.".into(), None, None, cx);
                        }))
                        .into_any_element(),
                ];
                if let Some(path) = a.report.clone() {
                    buttons.push(
                        Button::new("agent-open-report", "Open the report file", pal)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let file = std::path::Path::new(&path);
                                // An agent names the file: anything that could run is only
                                // shown in its folder.
                                if crate::platform::is_document(file) {
                                    this.open_external(file, cx)
                                } else if let Err(e) = crate::platform::select_in_explorer(file) {
                                    this.push_toast(e, None, None, cx);
                                }
                            }))
                            .into_any_element(),
                    );
                }
                let top = match a.state {
                    AgentState::Finished(ms) => format!("Report · {}", said_at(ms)),
                    _ => "Report".to_string(),
                };
                talk = talk.child(
                    self.agent_card(
                        top,
                        div()
                            .text_token(theme::BODY)
                            .text_color(pal.ink)
                            .child(SharedString::from(a.summary.clone()))
                            .into_any_element(),
                        buttons,
                        window,
                    ),
                );
            }
        }

        // Opening an agent, or something new from it, shows the newest.
        let shown_now = (name.clone(), msgs.len());
        if self.messages.talk_shown != shown_now {
            self.messages.talk_shown = shown_now;
            self.messages.talk_scroll.scroll_to_bottom();
            if let Some(input) = self.messages.page_input.clone() {
                let to = name.clone();
                input.update(cx, |i, cx| {
                    i.set_placeholder(format!("Write to {to}"), window, cx)
                });
            }
        }

        self.keep_knock_moving(window, cx);
        let foot = self.agent_box(&name, raised, window, cx);
        let head = self.agent_head(&name, &sub, row.as_ref(), window, cx);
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
            .child(column(head))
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
                            // A short talk sits at the foot; a long one grows the column, so
                            // all of it scrolls (pushing it to the end would put its top out of
                            // reach).
                            .child(
                                div()
                                    .w_full()
                                    .min_h_full()
                                    .flex()
                                    .flex_col()
                                    .child(div().flex_1())
                                    .child(column(talk)),
                            ),
                    )
                    // What scrolls up fades under the head instead of being cut.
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

    /// One message on an agent's page: the agent's on the page under its name, yours raised
    /// on the right.
    #[allow(clippy::too_many_arguments)]
    fn said(
        &self,
        m: &Message,
        agent: &str,
        time: String,
        newest: Option<&str>,
        raised: gpui::Hsla,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let pal = self.theme_mode.palette();
        let mine = m.from == YOU;
        let shown = self.message_picture(m).map(|(preview, n, file)| {
            let (w, h) = theme::chat_picture(newest == Some(m.id.as_str()));
            div()
                .id(SharedString::from(format!("said-pic-{}", m.id)))
                .relative()
                .w(w)
                .h(h)
                .rounded(theme::r_chat_picture())
                .overflow_hidden()
                .bg(pal.surface)
                .cursor_pointer()
                .on_click(
                    cx.listener(move |this, _, window, cx| this.open_preview(&preview, window, cx)),
                )
                .child(
                    crate::pictures::show(file)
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
        if mine {
            let to_other = !m.to.eq_ignore_ascii_case(agent);
            return div()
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
                .when(to_other, |el| {
                    el.child(
                        div()
                            .text_token(theme::SMALL)
                            .text_color(pal.muted)
                            .child(format!("To {}", m.to)),
                    )
                });
        }
        let to = match m.to.as_str() {
            YOU => String::new(),
            inline_core::ANYONE => " to any agent".to_string(),
            t => format!(" to {t}"),
        };
        let board = self.board_link(m, window, cx);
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
            .when_some(board, |el, b| {
                el.child(div().pt(theme::s8()).flex().child(b))
            })
    }

    /// Back to Knock, the agent's face and name, and what it's doing.
    fn agent_head(
        &self,
        name: &str,
        sub: &str,
        row: Option<&AgentRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let pal = self.theme_mode.palette();
        let status = row.map(|a| {
            let (lead, what, when) = match a.state {
                AgentState::Working => (
                    if a.doing.is_empty() {
                        "Working"
                    } else {
                        "Working on"
                    },
                    a.doing.clone(),
                    started(a.started_ms),
                ),
                AgentState::Finished(ms) => ("Finished", said_at(ms), String::new()),
                AgentState::Quiet(ms) => ("Last heard from", said_at(ms), String::new()),
            };
            let input = a.has_input_until.map(|until| {
                format!(
                    "Has your mouse and keyboard until {}",
                    clock(until.max(0) as u64).1
                )
            });
            div()
                .w_full()
                .mt(theme::s12())
                .flex()
                .flex_col()
                .gap(theme::s4())
                .pl(theme::s16())
                .pr(theme::s16())
                .py(theme::r(10.0))
                .rounded(theme::r(10.0))
                .border(theme::hairline(window))
                .border_color(pal.line)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s8())
                        .when(a.working(), |el| {
                            el.child(div().size(theme::r(7.0)).rounded_full().bg(pal.text))
                        })
                        .child(
                            div()
                                .flex_none()
                                .text_token(theme::SMALL_STRONG)
                                .text_color(if a.working() { pal.text } else { pal.muted })
                                .child(lead),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_token(theme::BODY)
                                .text_color(pal.ink)
                                .child(SharedString::from(what)),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_token(theme::SMALL)
                                .text_color(pal.muted)
                                .child(when),
                        ),
                )
                .when_some(input, |el, t| {
                    el.child(
                        div()
                            .text_token(theme::SMALL)
                            .text_color(pal.muted)
                            .child(t),
                    )
                })
        });
        div()
            .w_full()
            .max_w(theme::r(theme::CHAT_COLUMN_PX))
            .pt(theme::s16())
            .child(
                div()
                    .id("agent-back")
                    .flex()
                    .items_center()
                    .gap(theme::r(6.0))
                    .text_token(theme::SMALL_MEDIUM)
                    .text_color(pal.muted)
                    .cursor_pointer()
                    .hover(|s| s.text_color(pal.text))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.go(Address::Messages, window, cx)),
                    )
                    .child(
                        svg()
                            .path(crate::assets::CHEVRON_LEFT)
                            .size(theme::r(14.0))
                            .text_color(pal.muted),
                    )
                    .child("Knock"),
            )
            .child(
                div()
                    .pt(theme::s12())
                    .flex()
                    .items_center()
                    .gap(theme::s12())
                    .child(self.agent_figure(name, row, window, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_token(theme::TITLE)
                                    .text_color(pal.text)
                                    .child(SharedString::from(name.to_string())),
                            )
                            .when(!sub.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_token(theme::BODY)
                                        .text_color(pal.muted)
                                        .child(SharedString::from(sub.to_string())),
                                )
                            }),
                    ),
            )
            .children(status)
    }

    /// The animal at the top of an agent's page. A click gives it another one.
    fn agent_figure(
        &self,
        name: &str,
        row: Option<&AgentRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pal = self.theme_mode.palette();
        let kind = row.map_or_else(|| inline_core::figure_for(name, &[]), |a| a.figure.clone());
        // Its bubble would hang over the name, and the page says what it needs.
        let pose = match row.map_or(Pose::Gone, pose_of) {
            Pose::Asking => Pose::Working,
            p => p,
        };
        let drawn = figure(&kind, pose, self.beat(cx) % 2 == 1, PAGE_DOT, pal);
        // Only one with a name has a file to keep it in.
        if self.vault.agent_session(name).is_err() {
            return div().child(drawn).into_any_element();
        }
        let (name, next) = (name.to_string(), inline_core::next_figure(&kind));
        crate::components::keyboard_target(div().id("agent-figure"), pal, window)
            .cursor_pointer()
            .rounded(theme::r(10.0))
            .hover(|s| s.bg(pal.surface_hi))
            .tooltip(move |_, cx| crate::components::tooltip_view("Another animal", None, pal, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                match this.vault.set_agent_figure(&name, &next) {
                    Ok(_) => this.recompute_agents(),
                    Err(e) => this.push_toast(e.to_string(), None, None, cx),
                }
                cx.notify();
            }))
            .child(drawn)
            .into_any_element()
    }

    /// The raised box at the foot of an agent's page, with its round send.
    fn agent_box(
        &self,
        name: &str,
        raised: gpui::Hsla,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let pal = self.theme_mode.palette();
        let input = self.messages.page_input.clone()?;
        let empty = input.read(cx).value().trim().is_empty();
        let on_enter = name.to_string();
        let on_send = name.to_string();
        let breaks = input.clone();
        Some(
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
                                this.send_to_agent(&on_enter, window, cx);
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
                        // A filled circle with the arrow cut out: the arrow is the box's colour.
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
                                    this.send_to_agent(&on_send, window, cx)
                                }))
                                .child(
                                    svg()
                                        .path(crate::assets::ARROW_UP)
                                        .size(theme::r(18.0))
                                        .text_color(raised),
                                ),
                        ),
                ),
        )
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

    #[test]
    fn writing_to_an_agent_answers_what_it_asked_else_the_last_thing_between_you() {
        let msgs = vec![
            msg("1", "FIX-1", "you", &["you"]),
            msg("2", "FIX-1", "you", &[]),
            msg("3", "FIX-1", "you", &["you"]),
            msg("4", "FIX-1", "codex", &[]),
        ];
        // What it asked and is still open, before anything newer.
        assert_eq!(
            inline_core::agent_reply_target(&msgs, "fix-1"),
            Some("2".into())
        );
        let answered = vec![msg("1", "FIX-1", "you", &["you"])];
        assert_eq!(
            inline_core::agent_reply_target(&answered, "FIX-1"),
            Some("1".into())
        );
        let only_mine = vec![msg("1", "you", "FIX-1", &[])];
        assert_eq!(
            inline_core::agent_reply_target(&only_mine, "FIX-1"),
            Some("1".into())
        );
        assert_eq!(inline_core::agent_reply_target(&[], "FIX-1"), None);
    }

    #[test]
    fn a_report_opens_only_if_it_cannot_run() {
        use std::path::Path;
        assert!(crate::platform::is_document(Path::new("C:/r/report.md")));
        assert!(crate::platform::is_document(Path::new("C:/r/Report.PDF")));
        for f in [
            "C:/r/setup.bat",
            "C:/r/run.exe",
            "C:/r/x.ps1",
            "C:/r/x.lnk",
            "C:/r/noext",
        ] {
            assert!(!crate::platform::is_document(Path::new(f)), "{f}");
        }
    }

    #[test]
    fn what_an_agent_wants_in_knocks_bar_reads_in_minutes() {
        assert_eq!(
            input_words(300),
            "Wants to use your mouse and keyboard for 5 minutes"
        );
        assert_eq!(
            input_words(60),
            "Wants to use your mouse and keyboard for a minute"
        );
        assert_eq!(
            input_words(30),
            "Wants to use your mouse and keyboard for 30 seconds"
        );
    }
}
