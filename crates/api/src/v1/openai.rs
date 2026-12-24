//! OpenAI's Chat Completions, as other programs send them and as they want to be answered.

use super::{Entry, Read, Reply, checked};
use axum::http::StatusCode;
use domain::chat::{ChatRequest, Finish, Message, Part, ResponseFormat, Role, ToolCall, ToolChoice, ToolSpec, Usage};
use serde_json::{Value, json};

/// "data:image/png;base64,…" as kind and data. A link is refused: it would make a provider open something in the user's name.
fn data_url(url: &str) -> Read<(String, String)> {
    let inside = url.strip_prefix("data:").and_then(|u| u.split_once(','));
    let Some((kind, data)) = inside.filter(|(kind, _)| kind.ends_with(";base64")) else {
        return Err("Send pictures and files as data (\"data:image/png;base64,…\"), not as a link.".into());
    };
    checked(data)?;
    Ok((kind.trim_end_matches(";base64").to_string(), data.to_string()))
}

fn part(p: &Value) -> Read<Part> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    match p["type"].as_str().unwrap_or("") {
        "text" | "input_text" | "output_text" => Ok(Part::Text { text: text(&p["text"]) }),
        "refusal" => Ok(Part::Text { text: text(&p["refusal"]) }),
        "image_url" | "input_image" => {
            let url = p["image_url"]["url"].as_str().or(p["image_url"].as_str()).unwrap_or("");
            data_url(url).map(|(mime, data)| Part::Image { mime, data })
        }
        "input_audio" => {
            let data = text(&p["input_audio"]["data"]);
            checked(&data)?;
            let mime = match p["input_audio"]["format"].as_str() {
                Some("mp3") => "audio/mpeg".into(),
                Some(other) => format!("audio/{other}"),
                None => "audio/wav".into(),
            };
            Ok(Part::Audio { mime, data })
        }
        "file" => {
            let (mime, data) = data_url(p["file"]["file_data"].as_str().unwrap_or(""))?;
            Ok(Part::File { name: p["file"]["filename"].as_str().unwrap_or("file").into(), mime, data })
        }
        other => Err(format!("A message has a part of the kind \"{other}\", which is not supported.")),
    }
}

fn message(m: &Value) -> Read<Message> {
    let role = match m["role"].as_str().unwrap_or("") {
        "system" | "developer" => Role::System,
        "user" => Role::User,
        "assistant" => Role::Assistant,
        "tool" => Role::Tool,
        other => return Err(format!("\"{other}\" is not a role of a message.")),
    };
    let mut out = Message { role, ..Message::user("") };
    match &m["content"] {
        Value::String(text) if !text.is_empty() => out.parts.push(Part::Text { text: text.clone() }),
        Value::Array(parts) => out.parts = parts.iter().map(part).collect::<Read<_>>()?,
        _ => {}
    }
    for call in m["tool_calls"].as_array().into_iter().flatten() {
        let f = &call["function"];
        let arguments = f["arguments"].as_str().map_or_else(|| f["arguments"].to_string(), str::to_string);
        out.tool_calls.push(ToolCall {
            id: call["id"].as_str().unwrap_or_default().into(),
            name: f["name"].as_str().ok_or("A tool call has no name.")?.into(),
            arguments,
        });
    }
    out.tool_call_id = m["tool_call_id"].as_str().map(str::to_string);
    if role == Role::Tool && out.tool_call_id.is_none() {
        return Err("A tool result needs the \"tool_call_id\" of the call it belongs to.".into());
    }
    Ok(out)
}

pub fn request(body: &Value) -> Read<ChatRequest> {
    let messages = body["messages"].as_array().ok_or("\"messages\" is missing.")?;
    let messages = messages.iter().map(message).collect::<Read<_>>()?;
    if body["n"].as_u64().is_some_and(|n| n > 1) {
        return Err("Only one answer at a time (\"n\": 1).".into());
    }
    let mut tools = Vec::new();
    for t in body["tools"].as_array().into_iter().flatten() {
        if t["type"].as_str().unwrap_or("function") != "function" {
            return Err("Only tools of the type \"function\" are supported.".into());
        }
        let f = &t["function"];
        tools.push(ToolSpec {
            name: f["name"].as_str().ok_or("A tool has no name.")?.into(),
            description: f["description"].as_str().unwrap_or_default().into(),
            parameters: if f["parameters"].is_object() {
                f["parameters"].clone()
            } else {
                json!({ "type": "object", "properties": {} })
            },
        });
    }
    let tool_choice = match &body["tool_choice"] {
        Value::String(s) if s == "none" => ToolChoice::None,
        Value::String(s) if s == "required" => ToolChoice::Required,
        Value::Object(o) => match o.get("function").and_then(|f| f["name"].as_str()) {
            Some(name) => ToolChoice::Tool(name.into()),
            None => ToolChoice::Auto,
        },
        _ => ToolChoice::Auto,
    };
    let format = &body["response_format"];
    let response_format = match format["type"].as_str() {
        Some("json_object") => Some(ResponseFormat::Json),
        Some("json_schema") => Some(ResponseFormat::Schema {
            name: format["json_schema"]["name"].as_str().unwrap_or("answer").into(),
            schema: format["json_schema"]["schema"].clone(),
        }),
        _ => None,
    };
    let stop = match &body["stop"] {
        Value::String(s) => vec![s.clone()],
        Value::Array(list) => list.iter().filter_map(|s| s.as_str().map(str::to_string)).collect(),
        _ => vec![],
    };
    let most = body["max_completion_tokens"].as_u64().or(body["max_tokens"].as_u64());
    Ok(ChatRequest {
        messages,
        tools,
        tool_choice,
        response_format,
        temperature: body["temperature"].as_f64(),
        top_p: body["top_p"].as_f64(),
        max_output_tokens: most.map(|n| n.clamp(1, u32::MAX as u64) as u32),
        stop,
        reasoning_effort: body["reasoning_effort"].as_str().map(str::to_string),
        max_thinking: None,
        seed: body["seed"].as_i64(),
    })
}

fn finish_word(finish: Finish) -> &'static str {
    match finish {
        Finish::Length => "length",
        Finish::ToolCalls => "tool_calls",
        Finish::Refused => "content_filter",
        Finish::Stop | Finish::Unknown => "stop",
    }
}

/// None when the provider did not say: a made-up zero would be a lie.
fn count(u: &Usage) -> Option<Value> {
    let (input, output) = (u.input_tokens?, u.output_tokens?);
    Some(json!({
        "prompt_tokens": input, "completion_tokens": output, "total_tokens": input + output,
        "prompt_tokens_details": { "cached_tokens": u.cached_tokens }, "completion_tokens_details": { "reasoning_tokens": u.reasoning_tokens },
    }))
}

fn call(c: &ToolCall) -> Value {
    json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": c.arguments } })
}

fn chunk(reply: &Reply, delta: Value, finish: Option<&str>) -> String {
    let body = json!({ "id": reply.id, "object": "chat.completion.chunk", "created": reply.created, "model": reply.model,
        "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }] });
    format!("data: {body}\n\n")
}

pub fn begin(reply: &Reply) -> String {
    chunk(reply, json!({ "role": "assistant", "content": "" }), None)
}

pub fn text(reply: &Reply, text: &str) -> String {
    chunk(reply, json!({ "content": text }), None)
}

pub fn error(code: &str, message: &str) -> String {
    let body = json!({ "error": { "message": message, "type": "api_error", "code": code } });
    format!("data: {body}\n\ndata: [DONE]\n\n")
}

pub fn end(reply: &Reply, calls: &[ToolCall], finish: Finish, usage: &Usage) -> String {
    let mut out = String::new();
    for (i, c) in calls.iter().enumerate() {
        let mut call = call(c);
        call["index"] = i.into();
        out.push_str(&chunk(reply, json!({ "tool_calls": [call] }), None));
    }
    out.push_str(&chunk(reply, json!({}), Some(finish_word(finish))));
    if reply.with_usage {
        let body = json!({ "id": reply.id, "object": "chat.completion.chunk", "created": reply.created, "model": reply.model,
            "choices": [], "usage": count(usage) });
        out.push_str(&format!("data: {body}\n\n"));
    }
    out.push_str("data: [DONE]\n\n");
    out
}

pub fn whole(reply: &Reply, text: &str, calls: &[ToolCall], finish: Finish, usage: &Usage) -> Value {
    let content = if text.is_empty() && !calls.is_empty() { Value::Null } else { text.into() };
    let mut message = json!({ "role": "assistant", "content": content });
    if !calls.is_empty() {
        message["tool_calls"] = calls.iter().map(call).collect();
    }
    let mut body = json!({ "id": reply.id, "object": "chat.completion", "created": reply.created, "model": reply.model,
        "choices": [{ "index": 0, "message": message, "finish_reason": finish_word(finish) }] });
    if let Some(usage) = count(usage) {
        body["usage"] = usage;
    }
    body
}

pub fn fault(status: StatusCode, code: &str, message: &str) -> Value {
    let kind = if status.is_client_error() { "invalid_request_error" } else { "api_error" };
    json!({ "error": { "message": message, "type": kind, "code": code, "param": null } })
}

pub fn entry(e: &Entry) -> Value {
    let mut out =
        json!({ "id": e.id, "object": "model", "created": e.since / 1_000, "owned_by": e.owner, "name": e.name });
    let more = [
        ("context_window", e.context.map(Value::from)),
        ("max_output_tokens", e.output.map(Value::from)),
        ("simulated", e.simulated.map(Value::from)),
    ];
    for (key, value) in more {
        if let Some(value) = value {
            out[key] = value;
        }
    }
    out
}
