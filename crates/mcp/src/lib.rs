//! The Model Context Protocol. The app talks to tool servers: programs on this computer over their pipes, others over HTTP.
//! It knows the version of 2026-07-28 and the older ones that begin with a handshake, and finds out by itself which one
//! a server speaks. What a server says about itself and its tools is information and never a rule. And it is a server
//! itself for the user's other programs (`serve`).

mod pipe;
pub mod serve;
#[cfg(test)]
mod tests;
mod web;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use pipe::Pipe;
pub use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::pin::pin;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tools::process::Launch;
use web::Web;

/// The version without a handshake.
pub const MODERN: &str = "2026-07-28";
/// Versions that begin with a handshake, newest first.
pub const CLASSIC: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// How long a program may be silent about the greeting of the new version before it is greeted in the old way as well.
/// Some programs download themselves first, and some old ones never say that they do not know a question.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 15 });
const MOST_TOOLS: usize = 400;
const MOST_PAGES: usize = 40;
/// The longest message that is read.
const LONGEST: usize = 32 * 1024 * 1024;

const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const CLIENT: &str = "io.modelcontextprotocol/clientInfo";
const SERVER: &str = "io.modelcontextprotocol/serverInfo";

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Fault {
    /// It does not run, or it stopped in the middle.
    #[error("{0}")]
    Down(String),
    #[error("The server answered: {message}")]
    Refused { code: i64, message: String, data: Value },
    #[error("The server wants a sign-in. Give it the token it expects as a header, usually \"Authorization\".")]
    SignIn,
    #[error("The server did not answer in time.")]
    Timeout,
    #[error("Stopped.")]
    Cancelled,
    /// It does not keep to the protocol, or wants something this app cannot do.
    #[error("{0}")]
    Odd(String),
}

pub type Result<T> = std::result::Result<T, Fault>;

pub enum Target {
    Program(Launch),
    Web { url: Url, headers: Vec<(String, String)> },
}

/// How the app introduces itself.
#[derive(Debug, Clone)]
pub struct Me {
    pub name: String,
    pub title: String,
    pub version: String,
}

/// What a server says about itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hello {
    pub name: String,
    pub version: String,
    /// The version of the protocol.
    pub protocol: String,
    pub instructions: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tool {
    pub name: String,
    pub title: String,
    pub description: String,
    pub input: Value,
    pub output: Option<Value>,
    /// What the server claims. Nobody has checked it.
    pub read_only: bool,
    pub destructive: Option<bool>,
    pub idempotent: bool,
    /// Arguments that also travel as a header: the name of the argument and of the header.
    pub headers: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Text(String),
    Data { mime: String, bytes: Vec<u8> },
    Link { uri: String, name: String, about: String },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reply {
    pub blocks: Vec<Block>,
    pub structured: Option<Value>,
    pub is_error: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listing {
    pub tools: Vec<Tool>,
    /// Tools that cannot be used, and why.
    pub left_out: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Style {
    Modern,
    Classic(String),
}

enum Wire {
    Pipe(Pipe),
    Web(Box<Web>),
}

pub struct Peer {
    wire: Wire,
    style: Style,
    me: Me,
    hello: Hello,
    has_tools: bool,
}

/// Every request of the new version says who asks and what the client can do.
fn modern(mut params: Value, me: &Me) -> Value {
    params["_meta"] = json!({ VERSION: MODERN, CAPABILITIES: {}, CLIENT: { "name": me.name, "title": me.title, "version": me.version } });
    params
}

fn initialize(me: &Me) -> Value {
    json!({ "protocolVersion": CLASSIC[0], "capabilities": {},
        "clientInfo": { "name": me.name, "title": me.title, "version": me.version } })
}

fn words(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

fn introduced(info: &Value, protocol: &str, result: &Value) -> Hello {
    let name = [&info["title"], &info["name"]].map(words).into_iter().find(|n| !n.is_empty()).unwrap_or_default();
    Hello {
        name,
        version: words(&info["version"]),
        protocol: protocol.into(),
        instructions: words(&result["instructions"]),
    }
}

/// Reads the answer to `server/discover`. None: this server does not know the new version.
fn discovered(answer: Result<Value>) -> Option<Result<(Hello, bool)>> {
    let other = |versions: &Value| {
        let list: Vec<&str> = versions.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        Fault::Odd(format!(
            "This server only speaks version {} of the protocol, which this app does not know yet.",
            list.join(", ")
        ))
    };
    match answer {
        Ok(v) => {
            let versions = v["supportedVersions"].as_array()?;
            if !versions.iter().any(|s| s == MODERN) {
                return Some(Err(other(&v["supportedVersions"])));
            }
            let has_tools = v["capabilities"].get("tools").is_some();
            Some(Ok((introduced(&v["_meta"][SERVER], MODERN, &v), has_tools)))
        }
        // It understood the question, so it is new, but it wants another version still.
        Err(Fault::Refused { code: -32022, data, .. }) => Some(Err(other(&data["supported"]))),
        Err(e @ Fault::Refused { code: -32021 | -32020, .. }) => Some(Err(e)),
        Err(e @ (Fault::SignIn | Fault::Cancelled)) => Some(Err(e)),
        Err(_) => None,
    }
}

fn shaken(v: &Value) -> Result<(Hello, bool, Style)> {
    let version = words(&v["protocolVersion"]);
    if !CLASSIC.contains(&version.as_str()) {
        return Err(Fault::Odd(format!(
            "This server speaks version \"{version}\" of the protocol, which this app does not know."
        )));
    }
    let has_tools = v["capabilities"].get("tools").is_some();
    Ok((introduced(&v["serverInfo"], &version, v), has_tools, Style::Classic(version)))
}

impl Peer {
    /// Starts or reaches a server and agrees on a version. `before` is the version it spoke the last time, or "".
    pub async fn connect(target: Target, me: Me, limit: Duration, before: &str) -> Result<Self> {
        let work = async {
            match target {
                Target::Program(launch) => Self::program(&launch, me, before).await,
                Target::Web { url, headers } => Self::web(url, &headers, me).await,
            }
        };
        tokio::time::timeout(limit, work).await.unwrap_or(Err(Fault::Timeout))
    }

    async fn program(launch: &Launch, me: Me, before: &str) -> Result<Self> {
        let mut pipe = Pipe::start(launch)?;
        let old = CLASSIC.contains(&before);
        let (hello, has_tools, style) = match Self::greet(&pipe, &me, old).await {
            // Some older servers end when the first thing they hear is not the handshake they expect.
            Err(Fault::Down(_)) if !old => {
                pipe = Pipe::start(launch)?;
                shaken(&pipe.ask("initialize", initialize(&me)).await?)?
            }
            other => other?,
        };
        if matches!(style, Style::Classic(_)) {
            pipe.tell("notifications/initialized", json!({}));
        }
        Ok(Self { wire: Wire::Pipe(pipe), style, me, hello, has_tools })
    }

    /// Agrees on one version. A server may know both ways, and then it keeps to the greeting it heard last. So the old
    /// one is only said when the new one was not understood or not answered for a long time, and then its answer counts.
    async fn greet(pipe: &Pipe, me: &Me, old: bool) -> Result<(Hello, bool, Style)> {
        if old {
            match pipe.ask("initialize", initialize(me)).await {
                Ok(answer) => return shaken(&answer),
                Err(e @ Fault::Down(_)) => return Err(e),
                // It has learned the new way since, and forgotten the old one.
                Err(_) => {}
            }
        }
        let new = |found: Result<(Hello, bool)>| found.map(|(hello, has_tools)| (hello, has_tools, Style::Modern));
        let mut discover = pin!(pipe.ask("server/discover", modern(json!({}), me)));
        let early = tokio::time::timeout(PATIENCE, &mut discover).await;
        let open = early.is_err();
        if let Ok(answer) = early {
            if let Err(e @ Fault::Down(_)) = answer {
                return Err(e);
            }
            if let Some(found) = discovered(answer) {
                return new(found);
            }
        }
        match pipe.ask("initialize", initialize(me)).await {
            Ok(answer) => shaken(&answer),
            // It only knows the new way, and was slow to start.
            Err(e) if open && !matches!(e, Fault::Down(_)) => {
                let answer = tokio::time::timeout(PATIENCE, discover).await.ok();
                answer.and_then(discovered).map_or(Err(e), new)
            }
            Err(e) => Err(e),
        }
    }

    async fn web(url: Url, headers: &[(String, String)], me: Me) -> Result<Self> {
        let web = Web::new(url, headers, &format!("{}/{}", me.name, me.version))?;
        let answer = web.ask("server/discover", modern(json!({}), &me), &Style::Modern, &[]).await;
        if let Some(found) = discovered(answer) {
            let (hello, has_tools) = found?;
            return Ok(Self { wire: Wire::Web(Box::new(web)), style: Style::Modern, me, hello, has_tools });
        }
        let first = Style::Classic(CLASSIC[0].into());
        let answer = web.ask("initialize", initialize(&me), &first, &[]).await.map_err(|e| match e {
            Fault::Refused { code: 404 | 405, .. } => Fault::Odd(
                "There is no such server at this address. Servers of the first generation (HTTP with SSE) are not supported.".into(),
            ),
            e => e,
        })?;
        let (hello, has_tools, style) = shaken(&answer)?;
        web.tell("notifications/initialized", json!({}), &style).await?;
        Ok(Self { wire: Wire::Web(Box::new(web)), style, me, hello, has_tools })
    }

    pub fn hello(&self) -> &Hello {
        &self.hello
    }

    pub fn alive(&self) -> bool {
        match &self.wire {
            Wire::Pipe(p) => p.alive(),
            Wire::Web(w) => w.alive(),
        }
    }

    /// The server has said that its list of tools is a new one.
    pub fn list_changed(&self) -> bool {
        match &self.wire {
            Wire::Pipe(p) => p.changed(),
            Wire::Web(w) => w.changed(),
        }
    }

    /// The last things a program wrote besides its answers.
    pub fn log(&self) -> String {
        match &self.wire {
            Wire::Pipe(p) => p.log(),
            Wire::Web(_) => String::new(),
        }
    }

    async fn ask(
        &self,
        method: &str,
        params: Value,
        headers: &[(String, String)],
        cancel: &CancellationToken,
        limit: Duration,
    ) -> Result<Value> {
        let params = if self.style == Style::Modern { modern(params, &self.me) } else { params };
        let work = async {
            match &self.wire {
                Wire::Pipe(p) => p.ask(method, params).await,
                Wire::Web(w) => w.ask(method, params, &self.style, headers).await,
            }
        };
        tokio::select! {
            answer = work => answer,
            _ = cancel.cancelled() => Err(Fault::Cancelled),
            _ = tokio::time::sleep(limit) => Err(Fault::Timeout),
        }
    }

    pub async fn tools(&self, limit: Duration) -> Result<Listing> {
        let mut out = Listing::default();
        if !self.has_tools {
            return Ok(out);
        }
        let mut next: Option<String> = None;
        for _ in 0..MOST_PAGES {
            let params = next.as_ref().map_or(json!({}), |c| json!({ "cursor": c }));
            let page = match self.ask("tools/list", params, &[], &CancellationToken::new(), limit).await {
                Err(Fault::Refused { code: -32601, .. }) => break,
                other => other?,
            };
            for one in page["tools"].as_array().into_iter().flatten() {
                if out.tools.len() == MOST_TOOLS {
                    out.left_out.push(format!("Only the first {MOST_TOOLS} tools are used."));
                    return Ok(out);
                }
                match read_tool(one) {
                    Ok(tool) if out.tools.iter().any(|t| t.name == tool.name) => {
                        out.left_out.push(format!("{}: there is another tool with this name.", tool.name));
                    }
                    Ok(tool) => out.tools.push(tool),
                    Err(why) => out.left_out.push(why),
                }
            }
            next = page["nextCursor"].as_str().map(str::to_string);
            if next.is_none() {
                break;
            }
        }
        Ok(out)
    }

    pub async fn call(&self, tool: &Tool, args: &Value, cancel: &CancellationToken, limit: Duration) -> Result<Reply> {
        let params = json!({ "name": tool.name, "arguments": args });
        let mut headers = Vec::new();
        if self.style == Style::Modern {
            for (argument, header) in &tool.headers {
                let text = match &args[argument] {
                    Value::String(s) => s.clone(),
                    Value::Bool(b) => b.to_string(),
                    Value::Number(n) => n.to_string(),
                    _ => continue,
                };
                headers.push((format!("Mcp-Param-{header}"), safe_header(&text)));
            }
        }
        let answer = self.ask("tools/call", params, &headers, cancel, limit).await?;
        match answer["resultType"].as_str() {
            None | Some("complete") => Ok(read_reply(&answer)),
            Some("input_required") => Err(Fault::Odd(
                "The server wants to ask something in the middle of the work. This app cannot do that yet.".into(),
            )),
            Some(other) => Err(Fault::Odd(format!("The server gave a kind of answer this app does not know: {other}"))),
        }
    }

    /// Ends the connection. A program gets a moment to finish.
    pub async fn close(&self) {
        match &self.wire {
            Wire::Pipe(p) => p.close().await,
            Wire::Web(w) => w.close(&self.style).await,
        }
    }
}

/// A header can only hold plain characters. Everything else travels in Base64 with a mark around it.
fn safe_header(text: &str) -> String {
    let plain = text.chars().all(|c| matches!(c, ' '..='~')) && text.trim() == text;
    if plain && !(text.starts_with("=?base64?") && text.ends_with("?=")) {
        return text.to_string();
    }
    format!("=?base64?{}?=", BASE64_STANDARD.encode(text))
}

fn read_tool(v: &Value) -> std::result::Result<Tool, String> {
    let name = words(&v["name"]);
    if name.is_empty() || name.len() > 128 || name.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(format!("A tool has a name that cannot be used: {name:?}"));
    }
    let mut input = v["inputSchema"].clone();
    if input.is_null() {
        input = json!({ "type": "object", "properties": {} });
    }
    let Some(object) = input.as_object_mut() else { return Err(format!("{name}: its arguments are not described.")) };
    object.entry("type").or_insert_with(|| "object".into());
    if object["type"] != "object" {
        return Err(format!("{name}: its arguments are not an object."));
    }
    tools::schema::usable(&input)
        .map_err(|e| format!("{name}: the description of its arguments cannot be used. {e}"))?;
    let headers = headers_of(&input).map_err(|e| format!("{name}: {e}"))?;
    let notes = &v["annotations"];
    let title = [&v["title"], &notes["title"]].map(words).into_iter().find(|t| !t.trim().is_empty());
    Ok(Tool {
        title: title.unwrap_or_else(|| name.clone()),
        description: words(&v["description"]),
        output: v["outputSchema"].is_object().then(|| v["outputSchema"].clone()),
        read_only: notes["readOnlyHint"] == true,
        destructive: notes["destructiveHint"].as_bool(),
        idempotent: notes["idempotentHint"] == true,
        name,
        input,
        headers,
    })
}

/// Arguments that the server wants to see in a header as well. A wrong wish makes the whole tool unusable.
fn headers_of(input: &Value) -> std::result::Result<Vec<(String, String)>, String> {
    let empty = Map::new();
    let mut out: Vec<(String, String)> = Vec::new();
    for (argument, about) in input["properties"].as_object().unwrap_or(&empty) {
        let Some(wish) = about.get("x-mcp-header") else { continue };
        let header = wish.as_str().unwrap_or("");
        let token = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c);
        if header.is_empty() || !header.chars().all(token) {
            return Err("it asks for a header with a name that is not possible.".into());
        }
        if !matches!(about["type"].as_str(), Some("string" | "integer" | "number" | "boolean")) {
            return Err(format!("it wants \"{argument}\" in a header, which only works for simple values."));
        }
        if out.iter().any(|(_, h)| h.eq_ignore_ascii_case(header)) {
            return Err(format!("it wants two arguments in the header \"{header}\"."));
        }
        out.push((argument.clone(), header.to_string()));
    }
    Ok(out)
}

fn read_reply(v: &Value) -> Reply {
    let mut blocks = Vec::new();
    for b in v["content"].as_array().into_iter().flatten() {
        let mime = |v: &Value| v["mimeType"].as_str().unwrap_or("application/octet-stream").to_string();
        let data = |text: &Value| BASE64_STANDARD.decode(text.as_str().unwrap_or("").trim()).ok();
        let broken = || Block::Text("[The server sent data that cannot be read.]".into());
        blocks.push(match b["type"].as_str().unwrap_or("") {
            "text" => Block::Text(words(&b["text"])),
            "image" | "audio" => data(&b["data"]).map_or_else(broken, |bytes| Block::Data { mime: mime(b), bytes }),
            "resource_link" => {
                Block::Link { uri: words(&b["uri"]), name: words(&b["name"]), about: words(&b["description"]) }
            }
            "resource" => {
                let r = &b["resource"];
                match r["text"].as_str() {
                    Some(text) => Block::Text(format!("{}:\n{text}", words(&r["uri"]))),
                    None => data(&r["blob"]).map_or_else(broken, |bytes| Block::Data { mime: mime(r), bytes }),
                }
            }
            other => Block::Text(format!("[The server sent something this app does not know: {other}]")),
        });
    }
    Reply { blocks, structured: v.get("structuredContent").cloned(), is_error: v["isError"] == true }
}

/// What another program sends has to be one of the messages of JSON-RPC.
enum Message {
    Answer { id: i64, result: Result<Value> },
    Question { id: Value, method: String },
    News { method: String, params: Value },
    Unknown,
}

fn read_message(mut v: Value) -> Message {
    if let Some(method) = v["method"].as_str().map(str::to_string) {
        return match v.get("id").filter(|id| !id.is_null()) {
            Some(id) => Message::Question { id: id.clone(), method },
            None => Message::News { method, params: v["params"].take() },
        };
    }
    let id = v["id"].as_i64().or_else(|| v["id"].as_str().and_then(|s| s.parse().ok()));
    let Some(id) = id else { return Message::Unknown };
    if v.get("error").is_some_and(|e| !e.is_null()) {
        return Message::Answer { id, result: Err(refusal(&v["error"])) };
    }
    match v.get_mut("result") {
        Some(result) => Message::Answer { id, result: Ok(result.take()) },
        None => Message::Unknown,
    }
}

fn refusal(e: &Value) -> Fault {
    let message = e["message"].as_str().filter(|m| !m.trim().is_empty()).unwrap_or("no reason given");
    Fault::Refused { code: e["code"].as_i64().unwrap_or(0), message: message.into(), data: e["data"].clone() }
}

/// The answer to what a server asks. The app has announced nothing it could do for a server, so there is nothing but "ping".
fn answer_to(id: &Value, method: &str) -> Value {
    if method == "ping" {
        return json!({ "jsonrpc": "2.0", "id": id, "result": {} });
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "This client does not offer that." } })
}
