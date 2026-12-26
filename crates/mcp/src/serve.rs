//! The other side: the app as a tool server for the user's other programs. What the protocol says about messages is here,
//! for the version without a handshake and for the older ones that begin with one. Who may ask, and what a tool does, is
//! the business of whoever opens the door.

use crate::{CAPABILITIES, CLASSIC, MODERN, Me, SERVER, Tool, VERSION, words};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use futures_util::future::join_all;
use serde_json::{Value, json};

#[cfg(test)]
mod tests;

const NO_JSON: i64 = -32700;
const NO_REQUEST: i64 = -32600;
const NO_METHOD: i64 = -32601;
const WRONG_PARAMS: i64 = -32602;
const OTHER_HEADERS: i64 = -32020;
const OTHER_VERSION: i64 = -32022;
/// The only version with several messages in one request. Whoever names no version speaks this one.
const WITH_LISTS: &str = "2025-03-26";
/// So long may the list of tools be kept. The user can change at any time what a program is allowed to do.
const FRESH_MS: u32 = 60_000;

/// What this server shows of itself.
pub struct Shown {
    pub me: Me,
    /// For the model on the other side.
    pub instructions: String,
    pub tools: Vec<Tool>,
}

/// What a tool has to say. `failed`: it did not work, and the text says what to do instead.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub text: String,
    pub failed: bool,
}

/// An answer over HTTP. None: there is nothing to say.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub body: Option<Value>,
}

/// Why a request cannot be answered.
struct No {
    code: i64,
    message: String,
    data: Option<Value>,
}

impl No {
    fn new(code: i64, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), data: None }
    }

    fn told(self, status: u16, id: Option<&Value>) -> Answer {
        let mut body = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": self.code, "message": self.message } });
        if id.is_none() {
            // Nobody knows which request it was, and the protocol has no null for that.
            body.as_object_mut().map(|b| b.shift_remove("id"));
        }
        if let Some(data) = self.data {
            body["error"]["data"] = data;
        }
        Answer { status, body: Some(body) }
    }
}

/// An error that is told before anybody has read the message, such as a wrong key.
pub fn refusal(why: &str) -> Value {
    No::new(NO_REQUEST, why).told(0, None).body.unwrap_or_default()
}

/// Answers one POST. `header` finds a header by its name, `run` does the work of a tool.
pub async fn answer<R: Future<Output = Said>>(
    header: impl Fn(&str) -> Option<String>,
    body: &[u8],
    shown: &Shown,
    run: impl Fn(String, Value) -> R,
) -> Answer {
    let message: Value = match serde_json::from_slice(body) {
        Ok(message) => message,
        Err(e) => return No::new(NO_JSON, format!("This is not JSON: {e}")).told(400, None),
    };
    let named = header("MCP-Protocol-Version");
    match &message {
        Value::Array(all) if !all.is_empty() && named.as_deref().is_none_or(|v| v == WITH_LISTS) => {
            let answers = join_all(all.iter().map(|m| one(&header, m, shown, &run))).await;
            let all: Vec<Value> = answers.into_iter().filter_map(|a| a.body).collect();
            if all.is_empty() { nothing() } else { Answer { status: 200, body: Some(all.into()) } }
        }
        message => one(&header, message, shown, &run).await,
    }
}

fn nothing() -> Answer {
    Answer { status: 202, body: None }
}

async fn one<R: Future<Output = Said>>(
    header: &impl Fn(&str) -> Option<String>,
    message: &Value,
    shown: &Shown,
    run: &impl Fn(String, Value) -> R,
) -> Answer {
    let wrong = |why: &str| No::new(NO_REQUEST, why).told(400, None);
    if message["jsonrpc"] != "2.0" {
        return wrong("This is not a message of JSON-RPC 2.0.");
    }
    let Some(method) = message["method"].as_str() else {
        // An answer to something that this server never asks.
        let answers = message.get("result").or(message.get("error")).is_some();
        return if answers { nothing() } else { wrong("The message names no method.") };
    };
    // News from the client. Nothing here depends on it.
    let Some(id) = message.get("id") else { return nothing() };
    if !(id.is_string() || id.is_i64() || id.is_u64()) {
        return wrong("The id of a request is a text or a whole number.");
    }
    let params = &message["params"];
    let (named, told) = (header("MCP-Protocol-Version"), params["_meta"][VERSION].as_str());
    let known = |v: &str| CLASSIC.contains(&v);
    let is_new = match told {
        Some(version) => !known(version),
        None => method == "server/discover" || named.as_deref() == Some(MODERN),
    };
    if is_new && let Err(no) = checked(header, method, params) {
        return no.told(400, Some(id));
    }
    if let Some(version) = named.filter(|v| !is_new && method != "initialize" && !known(v)) {
        return other_version(&version).told(400, Some(id));
    }
    match result(method, params, is_new, shown, run).await {
        Ok(mut result) => {
            if is_new {
                result["resultType"] = "complete".into();
                result["_meta"] = json!({ SERVER: info(&shown.me) });
            }
            Answer { status: 200, body: Some(json!({ "jsonrpc": "2.0", "id": id, "result": result })) }
        }
        // For older clients this status would mean that the server has forgotten them.
        Err(no) if is_new && no.code == NO_METHOD => no.told(404, Some(id)),
        Err(no) => no.told(200, Some(id)),
    }
}

fn info(me: &Me) -> Value {
    json!({ "name": me.name, "title": me.title, "version": me.version })
}

fn other_version(asked: &str) -> No {
    let all: Vec<&str> = std::iter::once(MODERN).chain(CLASSIC).collect();
    let message = format!("This server does not speak version \"{asked}\" of the protocol.");
    No { code: OTHER_VERSION, message, data: Some(json!({ "supported": all, "requested": asked })) }
}

/// What the version without a handshake wants of every request. Its headers repeat what the message says, for others on the
/// way who do not read messages. So both have to say the same.
fn checked(header: &impl Fn(&str) -> Option<String>, method: &str, params: &Value) -> Result<(), No> {
    let meta = &params["_meta"];
    let version = meta[VERSION].as_str();
    let version = version.ok_or_else(|| No::new(WRONG_PARAMS, format!("\"_meta\" has to name \"{VERSION}\".")))?;
    let same = |name: &str, value: &str| match header(name) {
        Some(h) if plain(&h) == value => Ok(()),
        Some(h) => {
            Err(No::new(OTHER_HEADERS, format!("The header {name} says \"{h}\", but the message says \"{value}\".")))
        }
        None => Err(No::new(OTHER_HEADERS, format!("The header {name} is missing."))),
    };
    same("MCP-Protocol-Version", version)?;
    if version != MODERN {
        return Err(other_version(version));
    }
    if !meta[CAPABILITIES].is_object() {
        return Err(No::new(WRONG_PARAMS, format!("\"_meta\" has to name \"{CAPABILITIES}\".")));
    }
    same("Mcp-Method", method)?;
    if method == "tools/call" { same("Mcp-Name", params["name"].as_str().unwrap_or("")) } else { Ok(()) }
}

/// A header can only hold plain characters. Everything else travels in Base64 with a mark around it.
fn plain(header: &str) -> String {
    let wrapped = header.strip_prefix("=?base64?").and_then(|h| h.strip_suffix("?="));
    let read = wrapped.and_then(|h| BASE64_STANDARD.decode(h).ok()).and_then(|b| String::from_utf8(b).ok());
    read.unwrap_or_else(|| header.into())
}

async fn result<R: Future<Output = Said>>(
    method: &str,
    params: &Value,
    is_new: bool,
    shown: &Shown,
    run: &impl Fn(String, Value) -> R,
) -> Result<Value, No> {
    let instructions = &shown.instructions;
    Ok(match method {
        "server/discover" if is_new => {
            let all: Vec<&str> = std::iter::once(MODERN).chain(CLASSIC).collect();
            json!({ "supportedVersions": all, "capabilities": { "tools": {} }, "instructions": instructions,
                "ttlMs": FRESH_MS, "cacheScope": "private" })
        }
        "initialize" if !is_new => {
            let asked = params["protocolVersion"].as_str().unwrap_or("");
            let version = CLASSIC.into_iter().find(|v| *v == asked).unwrap_or(CLASSIC[0]);
            json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "serverInfo": info(&shown.me),
                "instructions": instructions })
        }
        "ping" if !is_new => json!({}),
        "tools/list" => {
            if !params["cursor"].is_null() {
                return Err(No::new(WRONG_PARAMS, "All tools are on the first page."));
            }
            let mut page = json!({ "tools": shown.tools.iter().map(described).collect::<Vec<_>>() });
            if is_new {
                (page["ttlMs"], page["cacheScope"]) = (FRESH_MS.into(), "private".into());
            }
            page
        }
        "tools/call" => {
            let name = words(&params["name"]);
            let Some(tool) = shown.tools.iter().find(|t| t.name == name) else {
                let all: Vec<&str> = shown.tools.iter().map(|t| t.name.as_str()).collect();
                return Err(No::new(
                    WRONG_PARAMS,
                    format!("There is no tool \"{name}\". There are: {}.", all.join(", ")),
                ));
            };
            let given = &params["arguments"];
            let given = if given.is_null() { "{}".into() } else { given.to_string() };
            // A model can put these right, so it hears them as the answer of the tool.
            let said = match tools::parse(&tool.input, &given) {
                Ok(args) => run(name, args).await,
                Err(e) => Said { text: e.message, failed: true },
            };
            json!({ "content": [{ "type": "text", "text": said.text }], "isError": said.failed })
        }
        _ => return Err(No::new(NO_METHOD, format!("There is no \"{method}\" here. This server only has tools."))),
    })
}

fn described(t: &Tool) -> Value {
    json!({ "name": t.name, "title": t.title, "description": t.description, "inputSchema": t.input,
        "annotations": { "readOnlyHint": t.read_only, "destructiveHint": t.destructive.unwrap_or(!t.read_only), "idempotentHint": t.idempotent } })
}
