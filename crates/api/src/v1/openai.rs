//! OpenAI's Chat Completions, as other programs send them and as they want to be answered.

use super::reply::{Head, counted};
use super::{Entry, No, Read, checked, given, neutral, number, tokens, yes_or_no};
use domain::chat::{ChatRequest, Finish, Message, Part, ResponseFormat, Role, ToolCall, ToolChoice, ToolSpec, Usage};
use serde_json::{Value, json};

/// Fields that are used or refused, and those that say nothing about the answer itself. All others have no effect here, and
/// a program is told so.
pub const KNOWN: &[&str] = &[
    "audio",
    "function_call",
    "functions",
    "logit_bias",
    "logprobs",
    "max_completion_tokens",
    "max_tokens",
    "messages",
    "metadata",
    "modalities",
    "model",
    "n",
    "parallel_tool_calls",
    "prompt_cache_key",
    "prompt_cache_options",
    "prompt_cache_retention",
    "reasoning_effort",
    "response_format",
    "safety_identifier",
    "seed",
    "service_tier",
    "stop",
    "store",
    "stream",
    "stream_options",
    "temperature",
    "tool_choice",
    "tools",
    "top_logprobs",
    "top_p",
    "user",
    "web_search_options",
];

/// What a program asks for although nobody here can do it.
fn cannot(body: &Value) -> Read<()> {
    let asks = |name: &str| given(body, name).is_some_and(|v| !neutral(v));
    let more = body["modalities"].as_array().is_some_and(|m| m.iter().any(|m| m != "text"));
    let (name, why) = match () {
        _ if body["n"].as_u64().is_some_and(|n| n > 1) => ("n", "Only one answer at a time (\"n\": 1)."),
        _ if asks("logprobs") => ("logprobs", "Nobody here says how likely a word was."),
        _ if asks("top_logprobs") => ("top_logprobs", "Nobody here says how likely a word was."),
        _ if asks("logit_bias") => ("logit_bias", "Single words cannot be made more or less likely here."),
        _ if more => ("modalities", "The answers here are text."),
        _ if asks("audio") => ("audio", "The answers here are text."),
        _ if asks("web_search_options") => (
            "web_search_options",
            "Nobody searches the web for this request. Give the model a tool of your own for it.",
        ),
        _ if asks("functions") => ("functions", "This is the old form. Send \"tools\" instead."),
        _ if asks("function_call") => ("function_call", "This is the old form. Send \"tool_choice\" instead."),
        _ => return Ok(()),
    };
    Err(No::unsupported(name, why))
}

/// "data:image/png;base64,…" as kind and data. A link is refused: it would make a provider open something in the user's name.
fn data_url(url: &str) -> Read<(String, String)> {
    let inside = url.strip_prefix("data:").and_then(|u| u.split_once(','));
    let Some((kind, data)) = inside.filter(|(kind, _)| kind.ends_with(";base64")) else {
        let why = "Send pictures and files as data (\"data:image/png;base64,…\"), not as a link and not as the id of an upload.";
        return Err(No { code: "unsupported_feature", ..No::wrong(why) });
    };
    checked(data)?;
    Ok((kind.trim_end_matches(";base64").to_string(), data.to_string()))
}

pub fn part(p: &Value) -> Read<Part> {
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
        kind @ ("file" | "input_file") => {
            let file = if kind == "file" { &p["file"] } else { p };
            let (mime, data) = data_url(file["file_data"].as_str().unwrap_or(""))?;
            Ok(Part::File { name: file["filename"].as_str().unwrap_or("file").into(), mime, data })
        }
        other => {
            let why = format!("A message has a part of the kind \"{other}\", which is not supported.");
            Err(No { code: "unsupported_feature", ..No::wrong(why) })
        }
    }
}

/// Who says it, and what.
pub fn said(m: &Value) -> Read<Message> {
    let role = match m["role"].as_str().unwrap_or("") {
        "system" | "developer" => Role::System,
        "user" => Role::User,
        "assistant" => Role::Assistant,
        "tool" => Role::Tool,
        other => return Err(format!("\"{other}\" is not a role of a message.").into()),
    };
    let mut out = Message { role, ..Message::user("") };
    match &m["content"] {
        Value::String(text) if !text.is_empty() => out.parts.push(Part::Text { text: text.clone() }),
        Value::Array(parts) => out.parts = parts.iter().map(part).collect::<Read<_>>()?,
        _ => {}
    }
    Ok(out)
}

/// A call as a model wrote it. Some programs send the arguments as an object.
pub fn call_of(id: &Value, f: &Value) -> Read<ToolCall> {
    Ok(ToolCall {
        id: id.as_str().unwrap_or_default().into(),
        name: f["name"].as_str().ok_or("A tool call has no name.")?.into(),
        arguments: f["arguments"].as_str().map_or_else(|| f["arguments"].to_string(), str::to_string),
    })
}

fn message(m: &Value) -> Read<Message> {
    let mut out = said(m)?;
    for call in m["tool_calls"].as_array().into_iter().flatten() {
        out.tool_calls.push(call_of(&call["id"], &call["function"])?);
    }
    out.tool_call_id = m["tool_call_id"].as_str().map(str::to_string);
    if out.role == Role::Tool && out.tool_call_id.is_none() {
        return Err("A tool result needs the \"tool_call_id\" of the call it belongs to.".into());
    }
    Ok(out)
}

pub fn request(body: &Value) -> Read<ChatRequest> {
    let messages = body["messages"].as_array().ok_or_else(|| No::wrong("\"messages\" is missing.").at("messages"))?;
    let read = |(i, m)| message(m).map_err(|no: No| no.at(format!("messages[{i}]")));
    let messages = messages.iter().enumerate().map(read).collect::<Read<_>>()?;
    cannot(body)?;
    let format = &body["response_format"];
    let schema = &format["json_schema"];
    let stop = match &body["stop"] {
        Value::Null => vec![],
        Value::String(s) => vec![s.clone()],
        Value::Array(list) if list.iter().all(Value::is_string) => {
            list.iter().filter_map(|s| s.as_str().map(str::to_string)).collect()
        }
        _ => return Err(No::wrong("\"stop\" is a text or a list of texts.").at("stop")),
    };
    let (most, old) = (tokens(body, "max_completion_tokens")?, tokens(body, "max_tokens")?);
    if most.zip(old).is_some_and(|(a, b)| a != b) {
        let why = "\"max_tokens\" is the old name of \"max_completion_tokens\". Send only one of them.";
        return Err(No::wrong(why).at("max_tokens"));
    }
    yes_or_no(body, "stream", false)?;
    yes_or_no(body, "parallel_tool_calls", true)?;
    Ok(ChatRequest {
        messages,
        tools: tools(body, |t| &t["function"])?,
        tool_choice: choice(&body["tool_choice"], &body["tool_choice"]["function"]["name"])?,
        response_format: wants(format, schema, "response_format")?,
        temperature: number(body, "temperature")?,
        top_p: number(body, "top_p")?,
        max_output_tokens: most.or(old),
        stop,
        reasoning_effort: body["reasoning_effort"].as_str().map(str::to_string),
        max_thinking: None,
        seed: number(body, "seed")?.map(|n| n as i64),
    })
}

/// The tools of the program. `inside`: where the format describes one.
pub fn tools(body: &Value, inside: impl Fn(&Value) -> &Value) -> Read<Vec<ToolSpec>> {
    let one = |(i, t): (usize, &Value)| {
        let at = format!("tools[{i}]");
        let kind = t["type"].as_str().unwrap_or("function");
        if kind != "function" {
            let why = format!("Only tools of the type \"function\" are supported, and not \"{kind}\".");
            return Err(No::unsupported(&at, why));
        }
        let f = inside(t);
        Ok(ToolSpec {
            name: f["name"].as_str().ok_or_else(|| No::wrong("A tool has no name.").at(at))?.into(),
            description: f["description"].as_str().unwrap_or_default().into(),
            parameters: if f["parameters"].is_object() {
                f["parameters"].clone()
            } else {
                json!({ "type": "object", "properties": {} })
            },
        })
    };
    body["tools"].as_array().into_iter().flatten().enumerate().map(one).collect()
}

/// Which tool the model has to use, if any. `name`: where the format puts the name of one.
pub fn choice(choice: &Value, name: &Value) -> Read<ToolChoice> {
    match (choice.as_str().or(choice["type"].as_str()), name.as_str()) {
        (None, _) if choice.is_null() => Ok(ToolChoice::Auto),
        (Some("auto"), _) => Ok(ToolChoice::Auto),
        (Some("none"), _) => Ok(ToolChoice::None),
        (Some("required"), _) => Ok(ToolChoice::Required),
        (Some("function"), Some(name)) => Ok(ToolChoice::Tool(name.into())),
        _ => {
            let why = "\"tool_choice\" is \"auto\", \"none\", \"required\" or the name of one function here.";
            Err(No::unsupported("tool_choice", why))
        }
    }
}

/// The form an answer has to have. `param`: how the format calls it.
pub fn wants(format: &Value, schema: &Value, param: &str) -> Read<Option<ResponseFormat>> {
    match format["type"].as_str() {
        _ if format.is_null() => Ok(None),
        Some("text") => Ok(None),
        Some("json_schema") if schema["schema"].is_object() => Ok(Some(ResponseFormat::Schema {
            name: schema["name"].as_str().unwrap_or("answer").into(),
            schema: schema["schema"].clone(),
        })),
        Some("json_object" | "json_schema") => Ok(Some(ResponseFormat::Json)),
        _ => {
            let why = "An answer can be text, a JSON object, or JSON that follows a schema.";
            Err(No::unsupported(param, why))
        }
    }
}

fn finish_word(finish: Finish) -> &'static str {
    match finish {
        Finish::Length => "length",
        Finish::ToolCalls => "tool_calls",
        Finish::Refused => "content_filter",
        Finish::Stop | Finish::Unknown => "stop",
    }
}

/// What stands where the words would be.
pub const DECLINED: &str = "The model declined to answer.";

fn count(u: &Usage) -> Option<Value> {
    let (input, output) = counted(u)?;
    Some(json!({
        "prompt_tokens": input, "completion_tokens": output, "total_tokens": input + output,
        "prompt_tokens_details": { "cached_tokens": u.cached_tokens }, "completion_tokens_details": { "reasoning_tokens": u.reasoning_tokens },
    }))
}

fn call(c: &ToolCall) -> Value {
    json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": c.arguments } })
}

fn chunk(head: &Head, delta: Value, finish: Option<&str>) -> String {
    let body = json!({ "id": head.row.id, "object": "chat.completion.chunk", "created": head.created(), "model": head.model,
        "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }] });
    format!("data: {body}\n\n")
}

pub fn begin(head: &Head) -> String {
    chunk(head, json!({ "role": "assistant", "content": "" }), None)
}

pub fn text(head: &Head, text: &str) -> String {
    chunk(head, json!({ "content": text }), None)
}

/// The end of a stream that went wrong. "[DONE]" would say that all of it is there.
pub fn error(no: &No) -> String {
    format!("data: {}\n\n", fault(no))
}

pub fn end(head: &Head, with_usage: bool) -> String {
    let mut out = String::new();
    if head.declined() {
        out.push_str(&chunk(head, json!({ "refusal": DECLINED }), None));
    }
    for (i, c) in head.row.calls().iter().enumerate() {
        let mut call = call(c);
        call["index"] = i.into();
        out.push_str(&chunk(head, json!({ "tool_calls": [call] }), None));
    }
    out.push_str(&chunk(head, json!({}), Some(finish_word(head.finish()))));
    if with_usage {
        let body = json!({ "id": head.row.id, "object": "chat.completion.chunk", "created": head.created(), "model": head.model,
            "choices": [], "usage": count(&head.row.end.usage) });
        out.push_str(&format!("data: {body}\n\n"));
    }
    out.push_str("data: [DONE]\n\n");
    out
}

pub fn whole(head: &Head) -> Value {
    let (text, calls, declined) = (head.row.text(), head.row.calls(), head.declined());
    let content = if text.is_empty() && (declined || !calls.is_empty()) { Value::Null } else { text.into() };
    let mut message = json!({ "role": "assistant", "content": content });
    if declined {
        message["refusal"] = DECLINED.into();
    }
    if !calls.is_empty() {
        message["tool_calls"] = calls.iter().map(call).collect();
    }
    let mut body = json!({ "id": head.row.id, "object": "chat.completion", "created": head.created(), "model": head.model,
        "choices": [{ "index": 0, "message": message, "finish_reason": finish_word(head.finish()) }] });
    if let Some(usage) = count(&head.row.end.usage) {
        body["usage"] = usage;
    }
    body
}

pub fn fault(no: &No) -> Value {
    let kind = match no.status.as_u16() {
        // In a stream some programs go by this word alone, and work that has changed something must not be done twice.
        _ if no.code == "run_failed" => "run_error",
        429 => "rate_limit_error",
        400..500 => "invalid_request_error",
        _ => "api_error",
    };
    json!({ "error": { "message": no.message, "type": kind, "param": no.param, "code": no.code } })
}

pub fn entry(e: &Entry) -> Value {
    let mut out =
        json!({ "id": e.id, "object": "model", "created": e.since / 1_000, "owned_by": e.owner, "name": e.name });
    let more = [
        ("context_window", e.context.map(Value::from)),
        ("max_output_tokens", e.output.map(Value::from)),
        ("simulated", e.simulated.map(Value::from)),
        ("by_hand", e.by_hand.then_some(Value::from(true))),
    ];
    for (key, value) in more {
        if let Some(value) = value {
            out[key] = value;
        }
    }
    out
}
