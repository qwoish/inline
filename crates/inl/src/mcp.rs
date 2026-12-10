//! `inl mcp`: the MCP server AI clients launch over stdio. Six tools.

use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine;
use inline_core::{AddRule, ImageInput, Level, Vault};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{Value, json};

pub struct Server {
    root: PathBuf,
}

fn schema(v: Value) -> Arc<JsonObject> {
    match v {
        Value::Object(m) => Arc::new(m),
        _ => Arc::new(JsonObject::new()),
    }
}

fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "start",
            "Main guidance plus profiles linked to the current folder. Call it first, every task, and follow it.",
            schema(json!({
                "type": "object",
                "properties": {
                    "folder": {"type": "string", "description": "The project folder you work in, if not the current one."}
                }
            })),
        ),
        Tool::new(
            "load_profile",
            "A profile by name, such as ui or ui/roblox. Load one before work in an area listed under Profiles.",
            schema(json!({
                "type": "object",
                "properties": {
                    "name": {"type": "string"},
                    "folder": {"type": "string", "description": "The project folder you work in, if not the current one."}
                },
                "required": ["name"]
            })),
        ),
        Tool::new(
            "search",
            "Search rules, references and memory across profiles. Each hit says its profile and section.",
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
            "A reference's full text or image, or a rule's details, by id.",
            schema(json!({
                "type": "object",
                "properties": {"id": {"type": "string"}},
                "required": ["id"]
            })),
        ),
        Tool::new(
            "add_rule",
            "Add a rule to a profile. Phrase it as a reusable instruction. Put the user's own words in user_said; without them the rule waits for the user's review.",
            schema(json!({
                "type": "object",
                "properties": {
                    "profile": {"type": "string"},
                    "level": {"type": "string", "enum": ["never", "always", "avoid", "prefer"], "description": "avoid for a dislike, prefer for a like."},
                    "text": {"type": "string"},
                    "why": {"type": "string"},
                    "user_said": {"type": "string", "description": "The user's exact words."},
                    "screenshot": {"type": "string", "description": "An image file path, or base64 image data, of the specific part."}
                },
                "required": ["profile", "level", "text"]
            })),
        ),
        Tool::new(
            "save",
            "Save durable knowledge: a memory (one fact), a reference (with a one-line summary), or a new profile (needs when). Never secrets or personal data.",
            schema(json!({
                "type": "object",
                "properties": {
                    "kind": {"type": "string", "enum": ["memory", "reference", "profile"]},
                    "profile": {"type": "string", "description": "Where to save; for kind profile, the new profile's name (ui/roblox for a child)."},
                    "title": {"type": "string", "description": "The fact, the reference title, or the profile title."},
                    "body": {"type": "string"},
                    "summary": {"type": "string", "description": "Reference: the one line agents see."},
                    "when": {"type": "string", "description": "Profile: when agents should load it."},
                    "file": {"type": "string", "description": "Reference: an image file path, or base64 image data."},
                    "source": {"type": "string", "description": "Reference: the URL it came from, if from the web."}
                },
                "required": ["kind", "profile"]
            })),
        ),
    ]
}

fn arg(args: &JsonObject, key: &str) -> Option<String> {
    match args.get(key)? {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Null => None,
        Value::String(_) => None,
        other => Some(other.to_string()),
    }
}

fn need(args: &JsonObject, key: &str) -> Result<String, inline_core::Error> {
    arg(args, key).ok_or_else(|| inline_core::Error::Invalid(format!("Missing \"{key}\".")))
}

impl Server {
    pub fn new(root: PathBuf) -> Server {
        Server { root }
    }

    fn vault(&self, agent: &str, folder: Option<String>) -> inline_core::Result<Vault> {
        let v = Vault::open(&self.root)?.with_agent(agent);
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
        let text = |s: String| Ok(vec![ContentBlock::text(s)]);
        match name {
            "start" => {
                let v = self.vault(agent, arg(args, "folder"))?;
                text(v.start()?.text)
            }
            "load_profile" => {
                let v = self.vault(agent, arg(args, "folder"))?;
                text(v.load_profile(&need(args, "name")?)?)
            }
            "search" => {
                let v = self.vault(agent, None)?;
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
                let v = self.vault(agent, None)?;
                let r = v.get(&need(args, "id")?)?;
                let mut out = vec![ContentBlock::text(r.text)];
                if let (Some(bytes), Some(mime)) = (r.image, r.mime) {
                    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                    out.push(ContentBlock::image(data, mime));
                }
                Ok(out)
            }
            "add_rule" => {
                let v = self.vault(agent, None)?;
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
                let v = self.vault(agent, None)?;
                let profile = need(args, "profile")?;
                let saved = match need(args, "kind")?.as_str() {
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
                        v.save_reference(
                            &profile,
                            &need(args, "title")?,
                            arg(args, "summary").as_deref(),
                            arg(args, "body").as_deref(),
                            image,
                            arg(args, "source").as_deref(),
                        )?
                    }
                    "profile" => v.new_profile(
                        &profile,
                        &arg(args, "when").unwrap_or_default(),
                        arg(args, "title").as_deref(),
                        &[],
                    )?,
                    other => {
                        return Err(inline_core::Error::Invalid(format!(
                            "Unknown kind \"{other}\": use memory, reference or profile."
                        )));
                    }
                };
                text(format!("{} Id {}.", saved.message, saved.id))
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
        let result = match self.run(&agent, &request.name, &args) {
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
