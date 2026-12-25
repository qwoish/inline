//! Messages wake an agent by themselves. A tool that can run a command beside a chat, and wake
//! the chat when that command says so (Claude Code's `asyncRewake` hooks), keeps one listener
//! per chat. The agent has nothing to start, nothing to keep running, and spends nothing until
//! a message comes.
//!
//! Waking a chat makes its agent read all of it again, which costs far more than the message.
//! So a listener gathers what comes within a moment, gives messages whole, wakes one chat at a
//! time for a message to anyone, and holds agents back who keep waking each other.
//!
//! What a chat already read is kept here too, so opening it again, or loading a profile a
//! second time, doesn't put the same text in it twice.

use std::fs::{self, File};
use std::time::{Duration, Instant};

use crate::agents::now_ms;
use crate::messages::{
    ANYONE, BEAT_SECS, LISTENING_DIR, Listener, Listening, MESSAGES_DIR, Message, YOU,
    message_block, modified, same,
};
use crate::store::sha256_hex;
use crate::util::{atomic_write, count_word, now_rfc3339, slug};
use crate::{Here, Result, Vault};

/// How often a listener looks whether something came.
const LOOK: Duration = Duration::from_millis(500);
/// How often it reads everything anyway, and sees whether its chat is still open.
const LOOK_WELL: Duration = Duration::from_secs(5);
/// After the first message it waits this long for others, to wake the agent once.
const GATHER: Duration = Duration::from_millis(1_500);
/// About how much an agent is handed at once. Claude Code takes 10,000 characters from a hook.
const HANDED_CHARS: usize = 9_000;
/// A message to anyone wakes one chat, and the next one when nobody answered for this long.
const NEXT_CHAT_MS: u64 = 60 * 1000;
/// Other agents wake a sleeping chat this often in an hour. What comes after waits for the hour
/// to pass, or for the user's next message or the agent's next step.
const WAKES_AN_HOUR: usize = 30;
const HOUR_MS: u64 = 60 * 60 * 1000;

impl Vault {
    /// Changes what's kept of the caller's chat, one process at a time.
    pub(crate) fn change_here(&self, change: impl FnOnce(&mut Here)) -> Option<Here> {
        let _one = self.here_lock();
        let before = self.this_chat()?;
        let mut h = before.clone();
        change(&mut h);
        // What isn't written down is at worst said twice, which is better than an error where
        // an agent works.
        if h != before {
            let _ = self.write_here(&h);
        }
        Some(h)
    }

    /// Whether messages wake the caller's chat without it doing anything for that.
    pub fn woken_by_itself(&self) -> bool {
        self.this_chat().is_some_and(|h| h.wakes)
    }

    /// The caller's chat is one its tool wakes when a message comes.
    pub fn wakes_by_itself(&self) {
        self.change_here(|h| h.wakes = true);
    }

    /// Waits beside the caller's chat until messages for it come, and gives them. Empty when
    /// there's nothing to do: another listener is there, or the chat was closed. `resting` says
    /// the agent ended its turn, so a message wakes it.
    pub fn listen_beside(&self, resting: bool) -> String {
        // A chat that never took a step here may be in a version that would wait for this
        // command to end.
        if resting && !self.this_chat().is_some_and(|h| h.hears) {
            return String::new();
        }
        // Nearly every step finds it as it was, and then nothing is written.
        let known = self
            .this_chat()
            .filter(|h| h.hears && h.wakes && h.resting == resting);
        let Some(h) = known.or_else(|| {
            self.change_here(|h| {
                h.hears = true;
                h.wakes = true;
                h.resting = resting;
            })
        }) else {
            return String::new();
        };
        let Some(_only) = self.only_listener(&h.key) else {
            return String::new();
        };
        let folder = self.path(MESSAGES_DIR);
        let file = self.path(&format!(
            "{LISTENING_DIR}/{}-{}.json",
            slug(&h.key),
            std::process::id()
        ));
        let _listening = Listening(file.clone());
        let mut said: Option<(String, Instant)> = None;
        let mut seen = None;
        let mut looked: Option<Instant> = None;
        loop {
            let now = modified(&folder);
            if now != seen || looked.is_none_or(|l| l.elapsed() >= LOOK_WELL) {
                seen = now;
                looked = Some(Instant::now());
                let Some(h) = self.this_chat().filter(|h| h.open(now_ms())) else {
                    return String::new();
                };
                let me = self.as_named(&h);
                // The Knock page and whoever writes see it, under the name it has by now.
                if said.as_ref().is_none_or(|(name, at)| {
                    name != me.agent() || at.elapsed().as_secs() >= BEAT_SECS
                }) {
                    let listener = Listener {
                        agent: me.me(),
                        project: h.project.clone(),
                        since: now_rfc3339(),
                        pid: std::process::id(),
                        chat: Some(h.key.clone()),
                    };
                    if let Ok(beat) = serde_json::to_vec(&listener) {
                        let _ = atomic_write(&file, &beat);
                    }
                    said = Some((me.agent().to_string(), Instant::now()));
                }
                if !me.come_for(&h).is_empty() {
                    std::thread::sleep(GATHER);
                    let out = self.hand_over();
                    if !out.is_empty() {
                        return out;
                    }
                }
            }
            std::thread::sleep(LOOK);
        }
    }

    /// Only one listener per chat: whoever holds this file is it, until its process ends.
    fn only_listener(&self, key: &str) -> Option<File> {
        let path = self.path(&format!("{}/{key}.lock", crate::here::HERE_DIR));
        let f = File::create(path).ok()?;
        f.try_lock().ok()?;
        Some(f)
    }

    /// The same vault, called by the name this chat took.
    fn as_named(&self, h: &Here) -> Vault {
        match h.name.as_deref().and_then(|n| self.agent_session(n).ok()) {
            Some(a) => self.clone().with_agent(a.name),
            None => self.clone(),
        }
    }

    /// The messages that may reach the chat now, oldest first.
    fn come_for(&self, h: &Here) -> Vec<Message> {
        let me = self.me();
        let open: Vec<Message> = self
            .messages_for_me()
            .into_iter()
            .filter(|m| !h.given.contains(&m.id))
            .collect();
        if open.is_empty() {
            return open;
        }
        let now = now_ms();
        // Every listener sees the same order, so they needn't talk about whose turn it is.
        // One working comes first: it's awake already.
        let turn = |m: &Message| {
            let mut chats: Vec<(bool, String)> = self
                .here()
                .into_iter()
                .filter(|o| o.wakes && o.name.as_deref().is_none_or(|n| !same(n, &m.from)))
                .filter(|o| m.project.is_none() || o.project == m.project)
                .map(|o| (o.resting, o.key))
                .collect();
            chats.sort();
            chats.iter().position(|(_, k)| *k == h.key).unwrap_or(0) as u64
        };
        let open: Vec<Message> = open
            .into_iter()
            .filter(|m| {
                // To this chat by its name. A tool's name and `anyone` can mean several.
                (h.name.is_some() && same(&m.to, &me) && !same(&m.to, ANYONE))
                    || now.saturating_sub(m.millis()) >= turn(m) * NEXT_CHAT_MS
            })
            .collect();
        let held = h.resting
            && open.iter().all(|m| m.from != YOU)
            && h.woken
                .iter()
                .filter(|at| now.saturating_sub(**at) < HOUR_MS)
                .count()
                >= WAKES_AN_HOUR;
        if held { Vec::new() } else { open }
    }

    /// Takes what came, notes that the chat has it, and puts it in words. What there's no room
    /// for comes with the next listener.
    fn hand_over(&self) -> String {
        let Some(h) = self.this_chat() else {
            return String::new();
        };
        let me = self.as_named(&h);
        let mut out = String::new();
        let mut now = Vec::new();
        for m in me.come_for(&h) {
            // Another agent's answer needs no word back, and saying so would cost a step.
            let settled = m.reply_to.is_some() && m.from != YOU;
            let block = message_block(
                &me,
                &m,
                me.agent(),
                false,
                crate::messages::MESSAGE_CHARS,
                settled,
            );
            if !out.is_empty() && out.chars().count() + block.chars().count() > HANDED_CHARS {
                break;
            }
            out.push_str(&block);
            out.push('\n');
            now.push(m);
        }
        if now.is_empty() {
            return String::new();
        }
        for m in now.iter().filter(|m| m.reply_to.is_some() && m.from != YOU) {
            let _ = me.ack_message(&m.id);
        }
        let open: Vec<String> = me.messages_for_me().into_iter().map(|m| m.id).collect();
        let by_agents = now.iter().all(|m| m.from != YOU);
        let ids: Vec<String> = now.into_iter().map(|m| m.id).collect();
        self.change_here(|h| {
            // What's answered needs no remembering.
            h.given.retain(|id| open.contains(id));
            h.given.extend(ids.iter().cloned());
            let at = now_ms();
            h.woken.retain(|w| at.saturating_sub(*w) < HOUR_MS);
            if h.resting && by_agents {
                h.woken.push(at);
            }
            h.resting = false;
        });
        self.log_read("message_woke", Vec::new(), ids.clone(), None);
        format!(
            "{} from Inline.\n\n{out}",
            if ids.len() == 1 {
                "A message for you".to_string()
            } else {
                let count = count_word(ids.len());
                let (first, rest) = count.split_at(count.chars().next().map_or(0, char::len_utf8));
                format!("{}{rest} messages for you", first.to_uppercase())
            }
        )
    }

    /// The agents that ended their turn and are woken by a message.
    pub fn asleep(&self) -> impl Iterator<Item = String> {
        let here = self.here();
        self.listening().into_iter().filter_map(move |l| {
            // A listener beside a chat is also there while its agent works.
            let works = l
                .chat
                .as_ref()
                .is_some_and(|c| here.iter().any(|h| h.key == *c && !h.resting));
            (!works).then_some(l.agent)
        })
    }

    /// Whether the caller's chat was given exactly this `text` as `what` before, and still has
    /// it. Notes it when not. Always false for a chat Inline doesn't know.
    pub fn has_read(&self, what: &str, text: &str) -> bool {
        // Only a chat Inline hears from when it's compacted can be trusted to still have it.
        let Some(h) = self
            .this_chat()
            .filter(|h| h.keeps_track && h.open(now_ms()))
        else {
            return false;
        };
        let mark = sha256_hex(text.as_bytes())[..16].to_string();
        if h.read.get(what) == Some(&mark) {
            return true;
        }
        self.change_here(|h| {
            h.read.insert(what.to_string(), mark);
        });
        false
    }

    /// The caller's chat starts with nothing in it: new, cleared or compacted. Its own part and
    /// the rest come from two commands that run at once, so each forgets only its own.
    pub(crate) fn starts_over(&self, own: bool) {
        self.change_here(|h| {
            h.keeps_track = true;
            h.read.retain(|k, _| k.starts_with(OWN) != own);
        });
    }

    /// One profile, or parts of it, for the caller's chat: whole the first time, and only a line
    /// while the chat still has the same text.
    pub fn load_for_chat(&self, name: &str, sections: &[String], again: bool) -> Result<String> {
        let text = if sections.is_empty() {
            self.load_profile(name)?
        } else {
            self.load_sections(name, sections)?
        };
        let what = std::iter::once(name)
            .chain(sections.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" / ")
            .to_ascii_lowercase();
        if self.has_read(&what, &text) && !again {
            return Ok(format!(
                "You read {name} earlier in this chat and nothing in it changed since, so go by that. \
                 Can't see it above, or are you a helper with a chat of your own? Then load it with again.\n"
            ));
        }
        Ok(text)
    }

    fn here_lock(&self) -> Option<File> {
        let dir = self.path(crate::here::HERE_DIR);
        fs::create_dir_all(&dir).ok()?;
        let f = File::create(dir.join("writing.lock")).ok()?;
        f.lock().ok()?;
        Some(f)
    }

    /// Writes a chat that checks in, with what other processes noted of it in the meantime.
    pub(crate) fn write_checked_in(&self, h: &Here) -> Result<Here> {
        let _one = self.here_lock();
        let mut h = h.clone();
        if let Some(now) = self.here_by_key(&h.key) {
            h.hears = now.hears;
            h.wakes = now.wakes;
            h.resting = now.resting;
            h.woken = now.woken;
            h.given = now.given;
            h.keeps_track = now.keeps_track;
            h.read = now.read;
        }
        self.write_here(&h)?;
        Ok(h)
    }
}

/// How the parts of a chat's own start text are kept apart from profiles in what it read.
pub(crate) const OWN: &str = "own:";
