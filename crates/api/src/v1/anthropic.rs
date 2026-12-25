//! Anthropic's Messages, as other programs send them and as they want to be answered.
//! https://platform.claude.com/docs/en/api/messages, read on 2026-12-25.

use super::reply::Head;
use super::{Entry, No, Read, checked, number, tokens, yes_or_no};
use axum::http::StatusCode;
use domain::chat::{ChatRequest, Finish, Message, Part, ResponseFormat, Role, ToolCall, ToolChoice, ToolSpec};
use domain::clock::format_time;
use domain::tokens::estimate_text;
use serde_json::{Value, json};
use std::slice;

/// Fields that are used or refused, and those that say nothing about the answer itself. All others have no effect here, and
/// a program is told so.
pub const KNOWN: &[&str] = &[
    "cache_control",
    "max_tokens",
    "mcp_servers",
    "messages",
    "metadata",
    "model",
    "output_config",
    "service_tier",
    "stop_sequences",
    "stream",
    "system",
    "temperature",
    "thinking",
    "tool_choice",
    "tools",
    "top_p",
];

fn words(text: &str) -> Part {
    Part::Text { text: text.into() }
}

/// What a message is made of. A plain text is the short form of one block.
fn blocks(content: &Value) -> &[Value] {
    match content {
        Value::Array(list) => list,
        Value::Null => &[],
        one => slice::from_ref(one),
    }
}

/// A picture or a document. A link is refused: it would make a provider open something in the user's name.
fn file(b: &Value) -> Read<Part> {
    let source = &b["source"];
    let data = source["data"].as_str().unwrap_or_default().to_string();
    let mime = source["media_type"].as_str().unwrap_or_default().to_string();
    match source["type"].as_str().unwrap_or("") {
        "base64" => {
            checked(&data)?;
            Ok(if b["type"] == "image" {
                Part::Image { mime, data }
            } else {
                Part::File { name: b["title"].as_str().unwrap_or("document").into(), mime, data }
            })
        }
        "text" => Ok(Part::Text { text: data }),
        "content" => {
            let texts: Vec<&str> = blocks(&source["content"]).iter().filter_map(text_of).collect();
            Ok(words(&texts.join("\n")))
        }
        _ => Err("Send pictures and files as data (\"type\": \"base64\"), not as a link.".into()),
    }
}

fn text_of(b: &Value) -> Option<&str> {
    b.as_str().or_else(|| b["text"].as_str())
}

/// The result of a tool. Most services take only text there, so pictures come back to be shown right after it.
fn result(b: &Value) -> Read<(Message, Vec<Part>)> {
    let id = b["tool_use_id"].as_str().ok_or("A tool result needs the \"tool_use_id\" of the call it belongs to.")?;
    let (mut parts, mut shown) = (vec![], vec![]);
    if b["is_error"] == true {
        parts.push(words("The tool failed:"));
    }
    for one in blocks(&b["content"]) {
        match text_of(one) {
            Some(text) => parts.push(words(text)),
            None if matches!(one["type"].as_str(), Some("image" | "document")) => match file(one)? {
                Part::Text { text } => parts.push(words(&text)),
                picture => shown.push(picture),
            },
            None => {
                let kind = one["type"].as_str().unwrap_or("");
                let why = format!("A tool result has a block of the kind \"{kind}\", which is not supported here.");
                return Err(why.into());
            }
        }
    }
    if !shown.is_empty() {
        parts.push(words("What the tool shows is attached below."));
    }
    let message = Message { role: Role::Tool, parts, tool_call_id: Some(id.into()), ..Message::user("") };
    Ok((message, shown))
}

/// One turn. Each result of a tool in it is a message of its own here, and all of them come before what the user says.
fn turn(m: &Value, out: &mut Vec<Message>) -> Read<()> {
    let role = match m["role"].as_str().unwrap_or("") {
        "user" => Role::User,
        "assistant" => Role::Assistant,
        "system" => Role::System,
        other => return Err(format!("\"{other}\" is not a role of a message.").into()),
    };
    let mut said = Message { role, ..Message::user("") };
    for b in blocks(&m["content"]) {
        if let Some(text) = b.as_str().or_else(|| b["text"].as_str().filter(|_| b["type"] == "text")) {
            if !text.is_empty() {
                said.parts.push(words(text));
            }
            continue;
        }
        match b["type"].as_str().unwrap_or("") {
            "image" | "document" => said.parts.push(file(b)?),
            "tool_use" if role == Role::Assistant => said.tool_calls.push(ToolCall {
                id: b["id"].as_str().unwrap_or_default().into(),
                name: b["name"].as_str().ok_or("A tool call has no name.")?.into(),
                arguments: if b["input"].is_object() { b["input"].to_string() } else { "{}".into() },
            }),
            "tool_result" if role == Role::User => {
                let (message, shown) = result(b)?;
                out.push(message);
                said.parts.extend(shown);
            }
            // Only the model that wrote them can read them.
            "thinking" | "redacted_thinking" => {}
            other => {
                return Err(
                    format!("A message has a block of the kind \"{other}\", which is not supported here.").into()
                );
            }
        }
    }
    if !said.parts.is_empty() || !said.tool_calls.is_empty() {
        out.push(said);
    }
    Ok(())
}

pub fn request(body: &Value) -> Read<ChatRequest> {
    let mut messages = Vec::new();
    let rules: Vec<Part> = blocks(&body["system"]).iter().filter_map(text_of).map(words).collect();
    if !rules.is_empty() {
        messages.push(Message { parts: rules, ..Message::system("") });
    }
    for m in body["messages"].as_array().ok_or("\"messages\" is missing.")? {
        turn(m, &mut messages)?;
    }
    if body["mcp_servers"].as_array().is_some_and(|s| !s.is_empty()) {
        return Err("\"mcp_servers\" are not called from here. Connect them in your program, or in the app.".into());
    }
    let mut tools = Vec::new();
    for t in body["tools"].as_array().into_iter().flatten() {
        let name = t["name"].as_str().ok_or("A tool has no name.")?;
        if !t["input_schema"].is_object() {
            let why = format!(
                "The tool \"{name}\" exists only at Anthropic, so no model here can use it. Leave it out, or describe it with an \"input_schema\"."
            );
            return Err(why.into());
        }
        tools.push(ToolSpec {
            name: name.into(),
            description: t["description"].as_str().unwrap_or_default().into(),
            parameters: t["input_schema"].clone(),
        });
    }
    let choice = &body["tool_choice"];
    let tool_choice = match (choice["type"].as_str(), choice["name"].as_str()) {
        (Some("none"), _) => ToolChoice::None,
        (Some("any"), _) => ToolChoice::Required,
        (Some("tool"), Some(name)) => ToolChoice::Tool(name.into()),
        _ => ToolChoice::Auto,
    };
    let output = &body["output_config"];
    let response_format = (output["format"]["type"] == "json_schema")
        .then(|| ResponseFormat::Schema { name: "answer".into(), schema: output["format"]["schema"].clone() });
    let quiet = (body["thinking"]["type"] == "disabled").then_some("none");
    let stop = body["stop_sequences"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_string));
    yes_or_no(body, "stream", false)?;
    Ok(ChatRequest {
        messages,
        tools,
        tool_choice,
        response_format,
        temperature: number(body, "temperature")?,
        top_p: number(body, "top_p")?,
        max_output_tokens: tokens(body, "max_tokens")?,
        stop: stop.collect(),
        reasoning_effort: output["effort"].as_str().or(quiet).map(str::to_string),
        max_thinking: body["thinking"]["budget_tokens"].as_u64().map(|n| n.min(u32::MAX as u64) as u32),
        seed: None,
    })
}

fn stop_reason(head: &Head) -> &'static str {
    match head.finish() {
        _ if !head.row.calls().is_empty() => "tool_use",
        Finish::Length => "max_tokens",
        Finish::Refused => "refusal",
        Finish::Stop | Finish::ToolCalls | Finish::Unknown => "end_turn",
    }
}

/// This format has no way to leave the numbers out. Where the provider did not count, they are our own estimate.
fn count(head: &Head) -> Value {
    let usage = &head.row.end.usage;
    let cached = usage.cached_tokens.unwrap_or(0);
    let input = usage.input_tokens.map_or(head.asked.into(), |n| n.saturating_sub(cached));
    let calls = || head.row.calls().iter().map(|c| estimate_text(&c.arguments));
    let written = || calls().fold(estimate_text(&head.row.text()), u32::saturating_add);
    let output = usage.output_tokens.unwrap_or_else(|| written().into());
    json!({ "input_tokens": input, "cache_read_input_tokens": cached, "output_tokens": output })
}

/// The arguments of a call have to be an object here. What a model wrote instead is handed on as it is, so that the
/// program can tell the model.
fn input(c: &ToolCall) -> Value {
    match serde_json::from_str(&c.arguments) {
        Ok(object @ Value::Object(_)) => object,
        _ => json!({ "unreadable_arguments": c.arguments }),
    }
}

fn event(kind: &str, data: Value) -> String {
    format!("event: {kind}\ndata: {data}\n\n")
}

/// This format numbers the blocks of an answer: which one a stream is at, and whether that is open.
#[derive(Default)]
pub struct Blocks {
    at: usize,
    open: bool,
}

pub fn begin(head: &Head) -> String {
    let message = json!({ "id": head.row.id, "type": "message", "role": "assistant", "model": head.model, "content": [],
        "stop_reason": null, "stop_sequence": null, "usage": { "input_tokens": head.asked, "output_tokens": 0 } });
    event("message_start", json!({ "type": "message_start", "message": message }))
}

fn open(at: usize, block: Value) -> String {
    event("content_block_start", json!({ "type": "content_block_start", "index": at, "content_block": block }))
}
fn piece(at: usize, delta: Value) -> String {
    event("content_block_delta", json!({ "type": "content_block_delta", "index": at, "delta": delta }))
}
fn close(at: usize) -> String {
    event("content_block_stop", json!({ "type": "content_block_stop", "index": at }))
}

pub fn text(blocks: &mut Blocks, text: &str) -> String {
    let mut out = String::new();
    if !std::mem::replace(&mut blocks.open, true) {
        out.push_str(&open(blocks.at, json!({ "type": "text", "text": "" })));
    }
    out.push_str(&piece(blocks.at, json!({ "type": "text_delta", "text": text })));
    out
}

pub fn alive() -> String {
    event("ping", json!({ "type": "ping" }))
}

pub fn error(no: &No) -> String {
    event("error", fault(no.status, &no.message))
}

pub fn end(head: &Head, blocks: &mut Blocks) -> String {
    let mut out = String::new();
    if std::mem::take(&mut blocks.open) {
        out.push_str(&close(blocks.at));
        blocks.at += 1;
    }
    for c in head.row.calls() {
        let at = blocks.at;
        out.push_str(&open(at, json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": {} })));
        out.push_str(&piece(at, json!({ "type": "input_json_delta", "partial_json": input(c).to_string() })));
        out.push_str(&close(at));
        blocks.at += 1;
    }
    let delta = json!({ "stop_reason": stop_reason(head), "stop_sequence": null });
    out.push_str(&event("message_delta", json!({ "type": "message_delta", "delta": delta, "usage": count(head) })));
    out.push_str(&event("message_stop", json!({ "type": "message_stop" })));
    out
}

pub fn whole(head: &Head) -> Value {
    let (text, calls) = (head.row.text(), head.row.calls());
    let mut content = Vec::new();
    if !text.is_empty() {
        content.push(json!({ "type": "text", "text": text }));
    }
    content.extend(calls.iter().map(|c| json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": input(c) })));
    json!({ "id": head.row.id, "type": "message", "role": "assistant", "model": head.model, "content": content,
        "stop_reason": stop_reason(head), "stop_sequence": null, "usage": count(head) })
}

pub fn fault(status: StatusCode, message: &str) -> Value {
    let kind = match status.as_u16() {
        401 => "authentication_error",
        402 => "billing_error",
        403 => "permission_error",
        404 => "not_found_error",
        413 => "request_too_large",
        429 => "rate_limit_error",
        503 => "overloaded_error",
        504 => "timeout_error",
        500.. => "api_error",
        _ => "invalid_request_error",
    };
    json!({ "type": "error", "error": { "type": kind, "message": message } })
}

pub fn entry(e: &Entry) -> Value {
    json!({ "type": "model", "id": e.id, "display_name": e.name, "created_at": format_time(e.since / 1_000 * 1_000),
        "max_input_tokens": e.context, "max_tokens": e.output })
}

pub fn list(all: &[Entry]) -> Value {
    json!({ "data": all.iter().map(entry).collect::<Vec<_>>(), "has_more": false,
        "first_id": all.first().map(|e| &e.id), "last_id": all.last().map(|e| &e.id) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers::{End, Kept};
    use domain::chat::Usage;

    #[test]
    fn a_turn_with_results_becomes_messages_in_the_right_order() {
        let r = request(&json!({
            "model": "x", "max_tokens": 100, "system": [{ "type": "text", "text": "Be short.", "cache_control": { "type": "ephemeral" } }],
            "messages": [
                { "role": "user", "content": "Look at both files." },
                { "role": "assistant", "content": [{ "type": "thinking", "thinking": "Hm.", "signature": "x" }, { "type": "text", "text": "Yes." },
                    { "type": "tool_use", "id": "a", "name": "read", "input": { "path": "a.txt" } }, { "type": "tool_use", "id": "b", "name": "read", "input": {} }] },
                { "role": "user", "content": [
                    { "type": "tool_result", "tool_use_id": "a", "content": "one" },
                    { "type": "tool_result", "tool_use_id": "b", "is_error": true, "content": [{ "type": "text", "text": "gone" },
                        { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AAAA" } }] },
                    { "type": "text", "text": "Go on." }] },
            ],
            "tools": [{ "name": "read", "input_schema": { "type": "object" } }], "tool_choice": { "type": "any" },
            "output_config": { "effort": "low" }, "thinking": { "type": "enabled", "budget_tokens": 40 }, "stop_sequences": ["END"]
        }))
        .unwrap();
        let roles: Vec<Role> = r.messages.iter().map(|m| m.role).collect();
        assert_eq!(roles, [Role::System, Role::User, Role::Assistant, Role::Tool, Role::Tool, Role::User]);
        assert_eq!(r.messages[2].text(), "Yes.");
        assert_eq!(r.messages[2].tool_calls[0].arguments, "{\"path\":\"a.txt\"}");
        assert!(r.messages[4].text().starts_with("The tool failed:\ngone"));
        assert!(matches!(r.messages[5].parts[0], Part::Image { .. }) && r.messages[5].text() == "Go on.");
        assert_eq!((r.tool_choice, r.max_output_tokens), (ToolChoice::Required, Some(100)));
        assert_eq!((r.reasoning_effort.as_deref(), r.max_thinking, r.stop.len()), (Some("low"), Some(40), 1));
    }

    #[test]
    fn what_cannot_work_here_is_named() {
        let ask = |more: Value| {
            let mut body = json!({ "messages": [{ "role": "user", "content": "Hi" }] });
            body.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            request(&body).map(|_| ()).unwrap_err().message
        };
        assert!(
            ask(json!({ "tools": [{ "type": "web_search_20260209", "name": "web_search" }] })).contains("web_search")
        );
        assert!(ask(json!({ "mcp_servers": [{ "url": "https://example.com" }] })).contains("mcp_servers"));
        let link = json!([{ "role": "user", "content": [{ "type": "image", "source": { "type": "url", "url": "https://example.com/a.png" } }] }]);
        assert!(ask(json!({ "messages": link })).contains("not as a link"));
    }

    #[test]
    fn a_stream_opens_and_closes_every_block() {
        let mut head = Head { row: Kept::new("msg_1".into(), 0), model: "x".into(), asked: 5 };
        let call = ToolCall { id: "a".into(), name: "read".into(), arguments: "not json".into() };
        let mut blocks = Blocks::default();
        let mut all = begin(&head);
        all.push_str(&text(&mut blocks, "Hel"));
        all.push_str(&text(&mut blocks, "lo"));
        let ended = |finish, usage| End { finish: Some(finish), usage, ..Default::default() };
        let answer = Message { tool_calls: vec![call], ..Message::assistant("Hello") };
        head.row.complete(answer, ended(Finish::ToolCalls, Usage::default()), None, 0);
        all.push_str(&end(&head, &mut blocks));
        let kinds: Vec<&str> = all.lines().filter_map(|l| l.strip_prefix("event: ")).collect();
        assert_eq!(
            kinds.join(" "),
            "message_start content_block_start content_block_delta content_block_delta content_block_stop \
             content_block_start content_block_delta content_block_stop message_delta message_stop"
        );
        assert!(all.contains("unreadable_arguments") && all.contains("\"stop_reason\":\"tool_use\""), "{all}");
        let counted =
            Usage { input_tokens: Some(100), cached_tokens: Some(40), output_tokens: Some(7), ..Default::default() };
        head.row.complete(Message::assistant("Hello"), ended(Finish::Stop, counted), None, 0);
        assert_eq!(
            whole(&head)["usage"],
            json!({ "input_tokens": 60, "cache_read_input_tokens": 40, "output_tokens": 7 })
        );
    }
}
