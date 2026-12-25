//! `inl mcp`: the MCP server AI clients launch over stdio. Six tools for guidance
//! (save also takes notes and letters), ack for letters, two for requests for review,
//! two for plugins, one for boards, one for messages and one for previews (new tools go last, so
//! the order stays).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use inline_core::{AddRule, ImageInput, Level, NewNote, ReviewKind, SubmitReview, Vault};

/// The longest `get_review` waits in one call. Hosts time out long tool calls, so a
/// wait stays well under a minute; ask again for longer.
pub const MAX_WAIT_SECS: u64 = 40;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{Value, json};

pub struct Server {
    root: PathBuf,
    /// The name this session took with the agent tool. Later calls are made as it.
    named: Arc<std::sync::Mutex<Option<String>>>,
    /// The chat that opened this server, for who's here.
    caller: inline_core::Caller,
}

fn schema(mut v: Value) -> Arc<JsonObject> {
    v["properties"]["folder"] = json!({
        "type": "string",
        "description": "The project folder for this request. Defaults to the server's working directory."
    });
    match v {
        Value::Object(m) => Arc::new(m),
        _ => Arc::new(JsonObject::new()),
    }
}

fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "start",
            "Main guidance, then this folder's project and its account check. Call it once, at the start of a chat, and follow it. Skip it when its text is already in the chat.",
            schema(json!({
                "type": "object",
                "properties": {}
            })),
        ),
        Tool::new(
            "load_profile",
            "A profile by name, such as ui or ui/roblox. Load one before work in an area listed under Profiles.",
            schema(json!({
                "type": "object",
                "properties": {
                    "name": {"type": "string"},
                    "again": {"type": "boolean", "description": "Also when this chat read it before and nothing changed."}
                },
                "required": ["name"]
            })),
        ),
        Tool::new(
            "search",
            "Search rules, references, memory, shared notes, letters and saved items across profiles. Each hit says its profile and section.",
            schema(json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string"},
                    "profile": {"type": "string", "description": "Only this profile and its children."}
                },
                "required": ["query"]
            })),
        ),
        Tool::new(
            "get",
            "One or more references, pictures, rules, memories or notes by id, returning every item and image. When the user names one as #7k2m, that's its id: get it before anything else. references:<project> lists the pictures the user picked for that project.",
            schema(json!({
                "type": "object",
                "properties": {
                    "id": {"type": "string", "description": "One id (or several separated by spaces)."},
                    "ids": {"type": "array", "items": {"type": "string"}, "description": "Several ids to fetch in one call."}
                }
            })),
        ),
        Tool::new(
            "add_rule",
            "Add a rule to a profile. A profile is a way of working for every project of its kind, so a rule must still be right in a completely different project in another style. What's about one project (its look, its pieces, what to build first, what waits for the user) goes in that project's knowledge/DECISIONS.md or LOOK.md, not here. Phrase it as a reusable instruction, without this project's names. Put the user's own words in user_said; leave it out for a rule you came up with. The user accepts or declines it in Inline: don't ask in the chat.",
            schema(json!({
                "type": "object",
                "properties": {
                    "profile": {"type": "string"},
                    "level": {"type": "string", "enum": ["never", "always", "avoid", "prefer"], "description": "avoid for a dislike, prefer for a like."},
                    "text": {"type": "string"},
                    "why": {"type": "string"},
                    "user_said": {"type": "string", "description": "The user's exact words."},
                    "every_project": {"type": "boolean", "description": "True only when it would still be right in a completely different project of this kind, in another style. False when it's about the project you're in."},
                    "screenshot": {"type": "string", "description": "An image file path, or base64 image data, of the specific part."}
                },
                "required": ["profile", "level", "text", "every_project"]
            })),
        ),
        Tool::new(
            "save",
            "Save durable knowledge: a memory (one fact), a reference (with a one-line summary), a new profile (needs when), a note, a website, a picture, a letter to the next agents in a project or profile (needs about), or a word for the user's Spellbook (title: the word, body: what it does, file: a picture of it). A memory or reference in a profile is for every project; what's about one project goes in its knowledge folder. Never secrets or personal data.",
            schema(json!({
                "type": "object",
                "properties": {
                    "kind": {"type": "string", "enum": ["memory", "reference", "profile", "note", "letter", "website", "picture", "word"]},
                    "profile": {"type": "string", "description": "Memory, reference: where to save. Profile: the new profile's name (ui/roblox for a child)."},
                    "title": {"type": "string", "description": "The fact, the reference title, or the profile, note or letter title."},
                    "body": {"type": "string"},
                    "summary": {"type": "string", "description": "Reference: the one line agents see."},
                    "user_said": {"type": "string", "description": "Reference: the user's exact words about it, if they gave any."},
                    "when": {"type": "string", "description": "Profile: when agents should load it."},
                    "about": {"type": "string", "description": "Note, letter, website, picture: project:<name>, profile:<name> or id:<id>. A letter needs a project or profile. Reference: project:<name> instead of a profile, for a picture only that project uses."},
                    "share": {"type": "boolean", "description": "Let agents find it. Notes default to private; websites and pictures saved by agents default to shared unless share is false."},
                    "remind": {"type": "string", "description": "Note: when it comes back to the user, YYYY-MM-DD or YYYY-MM-DD HH:MM in their local time."},
                    "url": {"type": "string", "description": "Website: HTTP or HTTPS address."},
                    "file": {"type": "string", "description": "Reference, note, letter, picture (required), website (optional screenshot): an image file path, or base64 image data. A reference also takes a video file of ten minutes at most (over 100 MB, a smaller copy is kept)."},
                    "image": {"type": "string", "description": "Alias for file on picture or website."},
                    "tags": {"type": "array", "items": {"type": "string"}, "description": "Word: what kind it is, such as light."},
                    "source": {"type": "string", "description": "Reference: the URL it came from, if from the web."}
                },
                "required": ["kind"]
            })),
        ),
        Tool::new(
            "ack",
            "Acknowledge a letter shown to you at start or load_profile, once you've read it and acted on it. It stops showing.",
            schema(json!({
                "type": "object",
                "properties": {"id": {"type": "string"}},
                "required": ["id"]
            })),
        ),
        Tool::new(
            "submit_for_review",
            "Send the user something to review: a plan before you build it, evidence that work is done, or a plugin idea. Returns an id at once; plans are checked against Main on arrival. Ask for the answer with get_review.",
            schema(json!({
                "type": "object",
                "properties": {
                    "kind": {"type": "string", "enum": ["plan", "evidence", "plugin"]},
                    "title": {"type": "string"},
                    "body": {"type": "string", "description": "The plan or report, in Markdown."},
                    "attach": {"type": "array", "items": {"type": "string"}, "description": "File paths to attach, such as screenshots."}
                },
                "required": ["kind", "title"]
            })),
        ),
        Tool::new(
            "get_review",
            "The user's answer to a request for review: pending, approved, sent back or dismissed, with their notes. wait (seconds, at most 40) waits for an answer; if it runs out, ask again.",
            schema(json!({
                "type": "object",
                "properties": {
                    "id": {"type": "string"},
                    "wait": {"type": "integer", "minimum": 0, "maximum": MAX_WAIT_SECS}
                },
                "required": ["id"]
            })),
        ),
        Tool::new(
            "remind",
            "Save a shared note that appears in the user's Inbox at the given date, or date and time.",
            schema(json!({"type":"object","properties":{
                "date":{"type":"string","description":"YYYY-MM-DD, or YYYY-MM-DD HH:MM in the user's local time"},
                "text":{"type":"string"},
                "about":{"type":"string"}
            },"required":["date","text"]})),
        ),
        Tool::new(
            "load_plugin",
            "How to use a plugin listed under Plugins in Main: its actions and their fields.",
            schema(json!({
                "type": "object",
                "properties": {"name": {"type": "string"}},
                "required": ["name"]
            })),
        ),
        Tool::new(
            "run_plugin",
            "Run a plugin's action with its fields. Returns its text, or the file it made.",
            schema(json!({
                "type": "object",
                "properties": {
                    "plugin": {"type": "string"},
                    "action": {"type": "string"},
                    "fields": {"type": "object", "description": "Field values by field id.", "additionalProperties": true}
                },
                "required": ["plugin", "action"]
            })),
        ),
        Tool::new(
            "board",
            "Boards the user lays pictures, notes and words out on. list, show (a board in words), new, add, change, connect or remove. What you add waits in To place until the user puts it on the board, unless it goes in a frame you made. Never move, change or remove what the user placed.",
            schema(json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["list", "show", "new", "add", "change", "connect", "remove"]},
                    "board": {"type": "string", "description": "The board's name from list, or its id."},
                    "title": {"type": "string", "description": "new: the board's name. add: a title for a picture or website saved on the way."},
                    "about": {"type": "string", "description": "new: profile:<name> or project:<name>."},
                    "id": {"type": "string", "description": "add: a saved picture, website or note, or a reference, by id. change, remove: the thing or arrow on the board."},
                    "image": {"type": "string", "description": "add: an image file path, or base64 image data, saved first about the board's place."},
                    "url": {"type": "string", "description": "add: a website."},
                    "text": {"type": "string", "description": "add, change: words, or a shape's words."},
                    "frame": {"type": "string", "description": "add: a frame with this name."},
                    "shape": {"type": "string", "enum": ["box", "circle", "diamond"]},
                    "in": {"type": "string", "description": "add: put it in this frame you made (its id)."},
                    "at": {"type": "string", "description": "add, change: x,y on the board."},
                    "size": {"type": "string", "description": "add, change: width,height."},
                    "text_size": {"type": "string", "description": "add, change: s, m, l, xl or a number (m is 20)."},
                    "order": {"type": "string", "enum": ["front", "back"], "description": "change: over or under everything else."},
                    "lock": {"type": "boolean", "description": "change: it stays where it is."},
                    "from": {"type": "string", "description": "connect: the id of one thing."},
                    "to": {"type": "string", "description": "connect: the id of the other."},
                    "label": {"type": "string", "description": "connect: words on the arrow."}
                },
                "required": ["action"]
            })),
        ),
        Tool::new(
            "agent",
            "Your name for this session, so the user can tell you apart from other agents. start: give one word for what you're doing (fix gives FIX-3); later calls here are made as that name, and use it as --chat in Knock. doing: what you're working on now, in one line. done: what you did, and a report file if you wrote one.",
            schema(json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["start", "doing", "done"]},
                    "word": {"type": "string", "description": "start: one word for what you're doing."},
                    "text": {"type": "string", "description": "start, doing: what you're working on. done: what you did."},
                    "report": {"type": "string", "description": "done: a report file's path."}
                },
                "required": ["action"]
            })),
        ),
        Tool::new(
            "message",
            "Messages between you, the user and other agents, kept in Inline. send (to an agent's name, anyone or you), list (your conversations), show (a whole conversation), reply, ack (answered without words) or wait (seconds, at most 40: returns as soon as something for you arrives; with no wait it returns what's waiting now). A message stops showing for you once you reply or ack it.",
            schema(json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["send", "list", "show", "reply", "ack", "wait"]},
                    "to": {"type": "string", "description": "send: an agent's name, anyone, or you for the user."},
                    "project": {"type": "string", "description": "send: the project it's about. Default: this folder's project."},
                    "text": {"type": "string", "description": "send, reply: the words."},
                    "board": {"type": "string", "description": "send, reply: a board it points to, by name or id. The user opens it from the message."},
                    "id": {"type": "string", "description": "show, reply, ack: a message's id."},
                    "wait": {"type": "integer", "minimum": 0, "maximum": MAX_WAIT_SECS},
                    "after": {"type": "string", "description": "wait: skip messages up to and including this id."}
                },
                "required": ["action"]
            })),
        ),
        Tool::new(
            "preview",
            "Show the user a picture of your work on its project's board. Publish each new version with of (the preview's id): it takes the old one's place. Inline keeps a copy and gives you its path. The user's feedback (words, and marks drawn on a copy) comes back to the message tool's wait.",
            schema(json!({
                "type": "object",
                "properties": {
                    "file": {"type": "string", "description": "A PNG, JPEG, WebP or GIF file's path."},
                    "project": {"type": "string", "description": "The project it's for. Default: this folder's project."},
                    "title": {"type": "string", "description": "Its name. Default: the file's name."},
                    "caption": {"type": "string", "description": "What this version is or what changed: what the user reads."},
                    "tags": {"type": "array", "items": {"type": "string"}},
                    "state": {"type": "string", "enum": ["wip", "review", "done"], "description": "wip: still working on it, waits for nobody. review (default): ready for the user. done: finished."},
                    "of": {"type": "string", "description": "A new version of this preview, by its id."}
                },
                "required": ["file"]
            })),
        ),
        Tool::new(
            "show",
            "Open something in a tab of Inline for the user, behind the one they're on: a board you filled, a note to read, a project. Once per thing, when it's ready to look at.",
            schema(json!({
                "type": "object",
                "properties": {
                    "what": {"type": "string", "description": "board:<name>, project:<name>, profile:<name>, plugin:<id>, or the id of a note, reference or picture."}
                },
                "required": ["what"]
            })),
        ),
    ]
}

/// `x,y` as two numbers.
fn pair_arg(args: &JsonObject, key: &str) -> Result<Option<(f64, f64)>, inline_core::Error> {
    let Some(s) = arg(args, key) else {
        return Ok(None);
    };
    let bad = || inline_core::Error::Invalid(format!("Give {key} as two numbers, such as 120,80."));
    let (a, b) = s.split_once(',').ok_or_else(bad)?;
    Ok(Some((
        a.trim().parse().map_err(|_| bad())?,
        b.trim().parse().map_err(|_| bad())?,
    )))
}

/// What an edit to a board did, in words, as `inl board` says it.
fn board_said(r: &inline_core::BoardEdited, done: String) -> String {
    let mut out: Vec<String> = r.skipped.clone();
    if r.to_place > 0 {
        out.push(format!(
            "Waiting in To place on {} until the user puts it on the board.",
            r.board.title
        ));
    } else if r.op.is_some() {
        out.push(done);
    }
    out.join("\n")
}

fn arg(args: &JsonObject, key: &str) -> Option<String> {
    match args.get(key)? {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Null => None,
        Value::String(_) => None,
        other => Some(other.to_string()),
    }
}

fn bool_arg(args: &JsonObject, key: &str) -> Result<Option<bool>, inline_core::Error> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "" => Ok(None),
            "true" => Ok(Some(true)),
            "false" => Ok(Some(false)),
            _ => Err(inline_core::Error::Invalid(format!(
                "\"{key}\" must be true or false."
            ))),
        },
        _ => Err(inline_core::Error::Invalid(format!(
            "\"{key}\" must be true or false."
        ))),
    }
}

fn need(args: &JsonObject, key: &str) -> Result<String, inline_core::Error> {
    arg(args, key).ok_or_else(|| inline_core::Error::Invalid(format!("Missing \"{key}\".")))
}

impl Server {
    pub fn new(root: PathBuf) -> Server {
        Server {
            root,
            named: Arc::default(),
            caller: inline_core::Caller::of_this_process(),
        }
    }

    fn vault(&self, agent: &str, folder: Option<String>) -> inline_core::Result<Vault> {
        let v = Vault::open(&self.root)?
            .with_agent(agent)
            .with_caller(self.caller.clone());
        Ok(match folder {
            Some(f) => v.with_cwd(f),
            None => v,
        })
    }

    fn run(
        &self,
        agent: &str,
        name: &str,
        args: &JsonObject,
    ) -> inline_core::Result<Vec<ContentBlock>> {
        let vault = || self.vault(agent, arg(args, "folder"));
        let text = |s: String| Ok(vec![ContentBlock::text(s)]);
        match name {
            "start" => {
                let v = vault()?;
                let _ = v.check_in(None, false);
                text(v.start()?.text)
            }
            "load_plugin" => {
                let v = vault()?;
                let p = v.plugin(&need(args, "name")?)?;
                if p.state != inline_core::PluginState::Live {
                    return Err(inline_core::Error::NotFound(format!(
                        "{} isn't live: it's {}.",
                        p.id,
                        p.state.words()
                    )));
                }
                text(p.usage())
            }
            "run_plugin" => {
                let v = vault()?;
                let mut fields = std::collections::BTreeMap::new();
                match args.get("fields") {
                    None | Some(Value::Null) => {}
                    Some(Value::Object(m)) => {
                        for (k, val) in m {
                            let s = match val {
                                Value::String(s) => s.clone(),
                                Value::Null => continue,
                                other => other.to_string(),
                            };
                            fields.insert(k.clone(), s);
                        }
                    }
                    Some(_) => {
                        return Err(inline_core::Error::Invalid(
                            "\"fields\" is an object of field values.".into(),
                        ));
                    }
                }
                let out = v.run_plugin(inline_core::RunPlugin {
                    plugin: need(args, "plugin")?,
                    action: need(args, "action")?,
                    fields,
                    by_agent: true,
                    preview: false,
                })?;
                let mut blocks = Vec::new();
                let mut said = out.text.clone();
                if let Some(f) = &out.file {
                    if !said.is_empty() {
                        said.push('\n');
                    }
                    said.push_str(&f.display().to_string());
                }
                if said.is_empty() {
                    said = "Done. It printed nothing.".into();
                }
                blocks.push(ContentBlock::text(said));
                if let (Some(f), Some(mime)) = (&out.file, out.mime)
                    && let Ok(bytes) = std::fs::read(f)
                    && bytes.len() <= 4 << 20
                {
                    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                    blocks.push(ContentBlock::image(data, mime));
                }
                Ok(blocks)
            }
            "load_profile" => {
                let v = vault()?;
                text(v.load_for_chat(
                    &need(args, "name")?,
                    &[],
                    bool_arg(args, "again")?.unwrap_or(false),
                )?)
            }
            "search" => {
                let v = vault()?;
                let hits = v.search(&need(args, "query")?, arg(args, "profile").as_deref())?;
                if hits.is_empty() {
                    return text("No matches.".into());
                }
                let lines: Vec<String> = hits
                    .iter()
                    .map(|h| match &h.id {
                        Some(id) => {
                            format!("- {} ({} / {}, get {id})", h.text, h.profile, h.section)
                        }
                        None => format!("- {} ({} / {})", h.text, h.profile, h.section),
                    })
                    .collect();
                text(lines.join("\n"))
            }
            "get" => {
                let v = vault()?;
                let mut ids: Vec<String> = Vec::new();
                if let Some(Value::Array(arr)) = args.get("ids") {
                    for x in arr {
                        if let Some(s) = x.as_str() {
                            ids.extend(
                                s.split(|c: char| c.is_whitespace() || c == ',')
                                    .filter(|p| !p.is_empty())
                                    .map(str::to_string),
                            );
                        }
                    }
                }
                if let Some(s) = arg(args, "id") {
                    ids.extend(
                        s.split(|c: char| c.is_whitespace() || c == ',')
                            .filter(|p| !p.is_empty())
                            .map(str::to_string),
                    );
                }
                if ids.is_empty() {
                    return Err(inline_core::Error::Invalid(
                        "Missing \"id\" or \"ids\".".into(),
                    ));
                }
                let results = v.get_many(&ids)?;
                let mut out = Vec::with_capacity(results.len() * 2);
                for r in results {
                    out.push(ContentBlock::text(r.text));
                    if let (Some(bytes), Some(mime)) = (r.image, r.mime) {
                        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                        out.push(ContentBlock::image(data, mime));
                    }
                }
                Ok(out)
            }
            "add_rule" => {
                let v = vault()?;
                v.only_for_every_project(bool_arg(args, "every_project")?)?;
                let screenshot = arg(args, "screenshot")
                    .map(|s| ImageInput::from_arg(&s))
                    .transpose()?;
                let saved = v.add_rule(AddRule {
                    profile: need(args, "profile")?,
                    level: Level::parse(&need(args, "level")?)?,
                    text: need(args, "text")?,
                    why: arg(args, "why"),
                    user_said: arg(args, "user_said"),
                    screenshot,
                })?;
                text(format!("{} Id {}.", saved.message, saved.id))
            }
            "save" => {
                let v = vault()?;
                let kind = need(args, "kind")?;
                if kind == "word" {
                    let mut s = inline_core::Spell::new(
                        need(args, "title")?,
                        arg(args, "body").unwrap_or_default(),
                    );
                    if let Some(Value::Array(tags)) = args.get("tags") {
                        s.tags = tags
                            .iter()
                            .filter_map(|t| t.as_str().map(str::to_string))
                            .collect();
                    }
                    let picture = arg(args, "file")
                        .or_else(|| arg(args, "image"))
                        .map(|f| ImageInput::from_arg(&f))
                        .transpose()?;
                    let saved = v.learn_word(s, picture.as_slice())?;
                    return text(format!("{} Id {}.", saved.message, saved.id));
                }
                if kind == "website" || kind == "picture" {
                    let image = arg(args, "file")
                        .or_else(|| arg(args, "image"))
                        .map(|f| ImageInput::from_arg(&f))
                        .transpose()?;
                    let url = if kind == "website" {
                        Some(need(args, "url")?)
                    } else {
                        None
                    };
                    let saved = v.save_item(inline_core::NewSaved {
                        title: arg(args, "title"),
                        body: arg(args, "body").unwrap_or_default(),
                        url,
                        image,
                        about: arg(args, "about")
                            .or_else(|| arg(args, "profile").map(|name| format!("profile:{name}"))),
                        share: bool_arg(args, "share")?,
                    })?;
                    return text(format!("{} Id {}.", saved.message, saved.id));
                }
                if kind == "note" || kind == "letter" {
                    let image = arg(args, "file")
                        .or_else(|| arg(args, "image"))
                        .map(|f| ImageInput::from_arg(&f))
                        .transpose()?;
                    let saved = v.add_note(NewNote {
                        title: arg(args, "title"),
                        body: arg(args, "body").unwrap_or_default(),
                        about: arg(args, "about"),
                        letter: kind == "letter",
                        share: bool_arg(args, "share")?.unwrap_or(false),
                        remind: arg(args, "remind"),
                        image,
                    })?;
                    return text(format!("{} Id {}.", saved.message, saved.id));
                }
                if let ("reference", None, Some(about)) =
                    (&*kind, arg(args, "profile"), arg(args, "about"))
                {
                    let image = arg(args, "file")
                        .map(|f| ImageInput::from_arg(&f))
                        .transpose()?;
                    let saved = v.keep_reference(
                        &inline_core::Target::parse(&about)?,
                        &need(args, "title")?,
                        arg(args, "summary")
                            .or_else(|| arg(args, "body"))
                            .as_deref(),
                        image,
                    )?;
                    return text(format!("{} Id {}.", saved.message, saved.id));
                }
                let profile = need(args, "profile")?;
                let saved = match kind.as_str() {
                    "memory" => v.save_memory(
                        &profile,
                        &arg(args, "title")
                            .or_else(|| arg(args, "body"))
                            .unwrap_or_default(),
                        arg(args, "title").and(arg(args, "body")).as_deref(),
                    )?,
                    "reference" => {
                        let image = arg(args, "file")
                            .map(|f| ImageInput::from_arg(&f))
                            .transpose()?;
                        v.add_reference(inline_core::NewReference {
                            profile: profile.clone(),
                            title: need(args, "title")?,
                            summary: arg(args, "summary"),
                            body: arg(args, "body"),
                            file: image,
                            source: arg(args, "source"),
                            user_said: arg(args, "user_said"),
                            look_at: Vec::new(),
                        })?
                    }
                    "profile" => v.new_profile(
                        &profile,
                        &arg(args, "when").unwrap_or_default(),
                        arg(args, "title").as_deref(),
                        &[],
                    )?,
                    other => {
                        return Err(inline_core::Error::Invalid(format!(
                            "Unknown kind \"{other}\": use memory, reference, profile, note, letter, website, picture or word."
                        )));
                    }
                };
                text(format!("{} Id {}.", saved.message, saved.id))
            }
            "remind" => {
                let saved = vault()?.add_note(NewNote {
                    body: need(args, "text")?,
                    share: true,
                    remind: Some(need(args, "date")?),
                    about: arg(args, "about"),
                    ..Default::default()
                })?;
                text(format!("{} Id {}.", saved.message, saved.id))
            }
            "show" => text(vault()?.show_user(&need(args, "what")?)?),
            "ack" => {
                let v = vault()?;
                text(v.ack(&need(args, "id")?)?.message)
            }
            "submit_for_review" => {
                let v = vault()?;
                let attach: Vec<PathBuf> = match args.get("attach") {
                    Some(Value::Array(a)) => a
                        .iter()
                        .filter_map(|x| x.as_str())
                        .filter(|x| !x.trim().is_empty())
                        .map(inline_core::file_here)
                        .collect::<Result<_, _>>()?,
                    Some(Value::String(s)) if !s.trim().is_empty() => {
                        vec![inline_core::file_here(s)?]
                    }
                    _ => Vec::new(),
                };
                let s = v.submit_review(SubmitReview {
                    kind: ReviewKind::parse(&need(args, "kind")?)?,
                    title: need(args, "title")?,
                    body: arg(args, "body").unwrap_or_default(),
                    attach,
                })?;
                let mut out = s.message.clone();
                for f in &s.flags {
                    out.push_str(&format!(
                        "\n- {} (line {}): \"{}\". {}",
                        f.label, f.line, f.quote, f.rule
                    ));
                }
                out.push_str(&format!("\nId: {}", s.id));
                text(out)
            }
            "get_review" => {
                let v = vault()?;
                let wait = args
                    .get("wait")
                    .and_then(|w| w.as_u64().or_else(|| w.as_str()?.trim().parse().ok()))
                    .map(|w| Duration::from_secs(w.min(MAX_WAIT_SECS)));
                let a = v.get_review(&need(args, "id")?, wait)?;
                let mut out = format!("{}: {}", a.status.words(), a.message);
                if let Some(n) = &a.notes {
                    out.push_str(&format!("\nThe user's notes: {n}"));
                }
                text(out)
            }
            "agent" => {
                let v = vault()?;
                match need(args, "action")?.as_str() {
                    "start" => {
                        let a = v.start_agent(
                            &need(args, "word")?,
                            arg(args, "text").as_deref().unwrap_or_default(),
                        )?;
                        if let Ok(mut n) = self.named.lock() {
                            *n = Some(a.name.clone());
                        }
                        text(format!(
                            "You are {0}. Inline's tools call you {0} from now on. Use --chat {0} in Knock.\n{1}",
                            a.name,
                            v.agent_hello(&a, true)
                        ))
                    }
                    "doing" => {
                        let a = v.agent_doing(&need(args, "text")?)?;
                        text(format!("{} is working on: {}", a.name, a.doing))
                    }
                    "done" => {
                        let a =
                            v.finish_agent(&need(args, "text")?, arg(args, "report").as_deref())?;
                        text(format!("{} is done. The user sees your summary.", a.name))
                    }
                    other => Err(inline_core::Error::Invalid(format!(
                        "No agent action called {other}. Use start, doing or done."
                    ))),
                }
            }
            "message" => {
                let v = vault()?;
                let line = |m: &inline_core::Message| {
                    format!(
                        "{} {} → {}: {}",
                        m.id,
                        m.from,
                        m.to,
                        inline_core::truncate(&m.text, 160)
                    )
                };
                match need(args, "action")?.as_str() {
                    "send" => {
                        let s = v.send_message_with_board(
                            &need(args, "to")?,
                            arg(args, "project").as_deref(),
                            &need(args, "text")?,
                            arg(args, "board").as_deref(),
                        )?;
                        text(
                            s.message
                                .replace("`inl msg wait`", "the message tool's wait"),
                        )
                    }
                    "reply" => {
                        let s = v.reply_message_with_board(
                            &need(args, "id")?,
                            &need(args, "text")?,
                            arg(args, "board").as_deref(),
                        )?;
                        text(
                            s.message
                                .replace("`inl msg wait`", "the message tool's wait"),
                        )
                    }
                    "ack" => text(v.ack_message(&need(args, "id")?)?),
                    "list" => {
                        let all = v.conversations();
                        if all.is_empty() {
                            return text("No conversations.".into());
                        }
                        let lines: Vec<String> = all
                            .iter()
                            .map(|c| {
                                let open = if c.waiting { "  (waiting)" } else { "" };
                                format!(
                                    "{}  {} · {} messages{open}\n    {}",
                                    c.thread,
                                    c.people().join(", "),
                                    c.messages.len(),
                                    line(c.last())
                                )
                            })
                            .collect();
                        text(lines.join("\n"))
                    }
                    "show" => {
                        let c = v.conversation(&need(args, "id")?)?;
                        let lines: Vec<String> = c
                            .messages
                            .iter()
                            .map(|m| format!("{}\n{}", line(m), m.text))
                            .collect();
                        text(lines.join("\n\n"))
                    }
                    "wait" => {
                        let wait = args
                            .get("wait")
                            .and_then(|w| w.as_u64().or_else(|| w.as_str()?.trim().parse().ok()))
                            .unwrap_or(0)
                            .min(MAX_WAIT_SECS);
                        let found = v.wait_messages(
                            Some(Duration::from_secs(wait)),
                            arg(args, "after").as_deref(),
                        )?;
                        if found.is_empty() {
                            text("Nothing yet. Call wait again to keep listening.".into())
                        } else {
                            text(inline_core::messages_text(&v, &found, v.agent(), true))
                        }
                    }
                    other => Err(inline_core::Error::Invalid(format!(
                        "Unknown action \"{other}\": use send, list, show, reply, ack or wait."
                    ))),
                }
            }
            "preview" => {
                let v = vault()?;
                let tags = args
                    .get("tags")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|t| t.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                let p = v.publish_preview(inline_core::NewPreview {
                    file: inline_core::file_here(&need(args, "file")?)?,
                    project: arg(args, "project"),
                    title: arg(args, "title"),
                    caption: arg(args, "caption"),
                    tags,
                    state: arg(args, "state")
                        .as_deref()
                        .map(inline_core::PreviewState::parse)
                        .transpose()?,
                    of: arg(args, "of"),
                })?;
                text(
                    p.message
                        .replace("`inl msg wait`", "the message tool's wait")
                        .replace(&format!("--of {}", p.id), &format!("of {}", p.id)),
                )
            }
            "board" => {
                use inline_core::{BoardEdit, End, NewNode, What};
                let v = vault()?;
                match need(args, "action")?.as_str() {
                    "list" => {
                        let list = v.boards();
                        if list.is_empty() {
                            return text("No boards yet. Make one with action new.".into());
                        }
                        let lines: Vec<String> = list
                            .into_iter()
                            .map(|b| {
                                let about =
                                    b.about.map(|a| format!("  about {a}")).unwrap_or_default();
                                let wait = if b.waiting > 0 {
                                    format!(", {} to place", b.waiting)
                                } else {
                                    String::new()
                                };
                                format!("{}  {} ({} on it{wait}){about}", b.slug, b.title, b.items)
                            })
                            .collect();
                        text(lines.join("\n"))
                    }
                    "show" => text(v.board_text(&need(args, "board")?)?),
                    "new" => {
                        let b = v.new_board(
                            &need(args, "title")?,
                            arg(args, "about").as_deref(),
                            None,
                        )?;
                        let who = if b.shared {
                            "shared with the user"
                        } else {
                            "private"
                        };
                        text(format!("Made the board {} ({}), {who}.", b.title, b.slug))
                    }
                    "add" => {
                        let board = need(args, "board")?;
                        let words = arg(args, "text");
                        let what = match (
                            arg(args, "id"),
                            arg(args, "image"),
                            arg(args, "url"),
                            arg(args, "frame"),
                            arg(args, "shape"),
                        ) {
                            (Some(id), None, None, None, None) => What::Item(id),
                            (None, Some(i), None, None, None) => {
                                What::Image(ImageInput::from_arg(&i)?)
                            }
                            (None, None, Some(u), None, None) => What::Url(u),
                            (None, None, None, Some(f), None) => What::Frame(f),
                            (None, None, None, None, Some(s)) if s == "circle" => {
                                What::Circle(words.unwrap_or_default())
                            }
                            (None, None, None, None, Some(s)) if s == "box" => {
                                What::Box(words.unwrap_or_default())
                            }
                            (None, None, None, None, Some(s)) if s == "diamond" => {
                                What::Diamond(words.unwrap_or_default())
                            }
                            (None, None, None, None, None) if words.is_some() => {
                                What::Text(words.unwrap_or_default())
                            }
                            _ => {
                                return Err(inline_core::Error::Invalid(
                                    "Add one thing: id, image, url, text, frame or shape.".into(),
                                ));
                            }
                        };
                        let mut n = NewNode::new(what);
                        if let Some((x, y)) = pair_arg(args, "at")? {
                            n = n.at(x, y);
                        }
                        if let Some((w, h)) = pair_arg(args, "size")? {
                            n = n.size(w, h);
                        }
                        n.frame = arg(args, "in");
                        n.title = arg(args, "title");
                        if let Some(s) = arg(args, "text_size") {
                            n.ink = Some(inline_core::Ink {
                                size: inline_core::text_size_arg(&s)?,
                                ..Default::default()
                            });
                        }
                        let r = v.edit_board(&board, vec![BoardEdit::Add(n)])?;
                        let id = r.ids.first().cloned().flatten().unwrap_or_default();
                        text(board_said(&r, format!("Added {id} to {}.", r.board.title)))
                    }
                    "change" => {
                        let id = need(args, "id")?;
                        let change = inline_core::BoardChange {
                            at: pair_arg(args, "at")?,
                            size: pair_arg(args, "size")?,
                            text: arg(args, "text"),
                            text_size: arg(args, "text_size"),
                            front: arg(args, "order").map(|o| o == "front"),
                            lock: bool_arg(args, "lock")?,
                        };
                        let r = v.change_on_board(&need(args, "board")?, &id, change)?;
                        text(board_said(
                            &r,
                            format!("Changed {id} on {}.", r.board.title),
                        ))
                    }
                    "connect" => {
                        let r = v.edit_board(
                            &need(args, "board")?,
                            vec![BoardEdit::Connect {
                                from: End::Node(need(args, "from")?),
                                to: End::Node(need(args, "to")?),
                                label: arg(args, "label"),
                                ink: None,
                            }],
                        )?;
                        let id = r.ids.first().cloned().flatten().unwrap_or_default();
                        text(board_said(&r, format!("Added the arrow {id}.")))
                    }
                    "remove" => {
                        let id = need(args, "id")?;
                        let r = v.edit_board(
                            &need(args, "board")?,
                            vec![BoardEdit::Remove { id: id.clone() }],
                        )?;
                        text(board_said(
                            &r,
                            format!(
                                "Took {id} off {}. Anything it showed is still in Inline.",
                                r.board.title
                            ),
                        ))
                    }
                    other => Err(inline_core::Error::Invalid(format!(
                        "A board's action is list, show, new, add, change, connect or remove, not {other}."
                    ))),
                }
            }
            other => Err(inline_core::Error::Invalid(format!(
                "Unknown tool {other}."
            ))),
        }
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("inline", env!("CARGO_PKG_VERSION")))
            .with_instructions(inline_core::INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(tools()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        tools().into_iter().find(|t| t.name == name)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        // The client's name: from initialize, or per request on newer protocol versions.
        let agent = context
            .peer
            .peer_info()
            .map(|i| i.client_info.name.clone())
            .or_else(|| context.meta.client_info().map(|i| i.name))
            .unwrap_or_else(|| "mcp".into());
        let args = request.arguments.unwrap_or_default();
        // Off the runtime's thread, so a get_review wait doesn't stall the connection.
        let root = self.root.clone();
        let (named, caller) = (self.named.clone(), self.caller.clone());
        let agent = named.lock().ok().and_then(|n| n.clone()).unwrap_or(agent);
        let name = request.name.to_string();
        let outcome = tokio::task::spawn_blocking(move || {
            Server {
                root,
                named,
                caller,
            }
            .run(&agent, &name, &args)
        })
        .await
        .map_err(|e| inline_core::Error::Io(format!("tool call stopped: {e}")))
        .and_then(|r| r);
        let result = match outcome {
            Ok(content) => CallToolResult::success(content),
            Err(e) => CallToolResult::error(vec![ContentBlock::text(e.to_string())]),
        };
        Ok(result.into())
    }
}

pub fn serve(root: PathBuf) -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async move {
        let service = Server::new(root)
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| e.to_string())?;
        service.waiting().await.map_err(|e| e.to_string())?;
        Ok(())
    })
}
