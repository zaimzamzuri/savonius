//! The Messages protocol of Anthropic, which many other services and programs for local models speak as well. Written after
//! https://platform.claude.com/docs/en/api/messages and https://platform.claude.com/docs/en/build-with-claude/streaming
//!
//! `temperature`, `top_p` and `seed` are not sent: the newest version of the protocol refuses the first two on every
//! model, and it never had the third. A profile can still add them under `[request] body`.

use crate::errors;
use crate::openai::{Out, Target};
use crate::profile::Quirks;
use crate::sse::SseEvent;
use domain::chat::{ChatRequest, Finish, Message, Part, ResponseFormat, Role, ToolChoice, Usage};
use domain::error::{ErrorKind, ProviderError};
use domain::event::ProviderEvent;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The version every server knows. A profile can ask for another one with a header of its own.
pub const VERSION: &str = "2023-06-01";

/// The protocol demands a limit for the answer. This one counts when nobody gave one.
const MOST: u32 = 8_192;

fn part(p: &Part) -> Option<Value> {
    let source = |mime: &str, data: &str| json!({ "type": "base64", "media_type": mime, "data": data });
    Some(match p {
        // A piece of text without a letter in it is refused.
        Part::Text { text } if text.trim().is_empty() => return None,
        Part::Text { text } => json!({ "type": "text", "text": text }),
        Part::Image { mime, data } => json!({ "type": "image", "source": source(mime, data) }),
        Part::File { name, mime, data } if name.is_empty() => {
            json!({ "type": "document", "source": source(mime, data) })
        }
        Part::File { name, mime, data } => json!({ "type": "document", "title": name, "source": source(mime, data) }),
        // The protocol has no place for sound. The router sends none here, and if some comes along, the model has to know.
        Part::Audio { .. } => {
            json!({ "type": "text", "text": "[A sound was left out: this service cannot take any.]" })
        }
    })
}

/// Some providers write signs into the ids of their calls that are refused here.
fn call_id(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') { c } else { '_' }).collect()
}

fn blocks(m: &Message, to: &Target) -> Vec<Value> {
    if m.role == Role::Tool {
        let only_text = m.parts.iter().all(|p| matches!(p, Part::Text { .. }));
        let content: Value =
            if only_text { m.text().into() } else { m.parts.iter().filter_map(part).collect::<Vec<_>>().into() };
        let id = call_id(m.tool_call_id.as_deref().unwrap_or_default());
        return vec![json!({ "type": "tool_result", "tool_use_id": id, "content": content })];
    }
    // What the model thought before it called a tool goes back unchanged, and only to where it came from.
    let mine = m.continuation.as_ref().filter(|c| c.provider == to.provider && c.model == to.model);
    let mut out = mine.and_then(|c| c.data.get("thinking")?.as_array()).cloned().unwrap_or_default();
    out.extend(m.parts.iter().filter_map(part));
    out.extend(m.tool_calls.iter().map(|call| {
        let input =
            serde_json::from_str::<Value>(&call.arguments).ok().filter(Value::is_object).unwrap_or_else(|| json!({}));
        json!({ "type": "tool_use", "id": call_id(&call.id), "name": call.name, "input": input })
    }));
    out
}

pub fn body(request: &ChatRequest, to: &Target, quirks: &Quirks, extra: &Value) -> Value {
    let mut turns: Vec<Value> = Vec::new();
    let mut system: Vec<String> = Vec::new();
    for m in &request.messages {
        if m.role == Role::System {
            system.extend(Some(m.text()).filter(|t| !t.trim().is_empty()));
            continue;
        }
        let role = if m.role == Role::Assistant { "assistant" } else { "user" };
        let new = blocks(m, to);
        if new.is_empty() {
            continue;
        }
        // The results of parallel calls belong in one turn, and servers with a strict template refuse two turns of the
        // same role in a row.
        match turns.last_mut().filter(|t| t["role"] == role).and_then(|t| t["content"].as_array_mut()) {
            Some(list) => list.extend(new),
            None => turns.push(json!({ "role": role, "content": new })),
        }
    }
    let mut out = Map::new();
    out.insert("model".into(), to.model.into());
    out.insert("max_tokens".into(), request.max_output_tokens.unwrap_or(MOST).into());
    if !system.is_empty() {
        out.insert("system".into(), system.join("\n\n").into());
    }
    out.insert("messages".into(), turns.into());
    out.insert("stream".into(), true.into());
    if !request.tools.is_empty() {
        let list = request.tools.iter().map(|t| {
            let input = if t.parameters.is_object() { t.parameters.clone() } else { json!({ "type": "object" }) };
            json!({ "name": t.name, "description": t.description, "input_schema": input })
        });
        out.insert("tools".into(), list.collect::<Vec<_>>().into());
        let choice = match &request.tool_choice {
            ToolChoice::Auto => None,
            ToolChoice::None => Some(json!({ "type": "none" })),
            ToolChoice::Required => Some(json!({ "type": "any" })),
            ToolChoice::Tool(name) => Some(json!({ "type": "tool", "name": name })),
        };
        if let Some(choice) = choice {
            out.insert("tool_choice".into(), choice);
        }
    }
    let mut wishes = Map::new();
    // Plain JSON without a shape is not something the protocol knows. The question itself says it.
    if let Some(ResponseFormat::Schema { schema, .. }) = &request.response_format
        && !quirks.no_answer_format
    {
        wishes.insert("format".into(), json!({ "type": "json_schema", "schema": schema }));
    }
    if let Some(level) = request.reasoning_effort.as_deref() {
        match level {
            "none" => out.insert("thinking".into(), json!({ "type": "disabled" })),
            "minimal" => wishes.insert("effort".into(), "low".into()),
            level => wishes.insert("effort".into(), level.into()),
        };
    }
    if !wishes.is_empty() {
        out.insert("output_config".into(), wishes.into());
    }
    if !request.stop.is_empty() {
        out.insert("stop_sequences".into(), request.stop.clone().into());
    }
    for fields in [&quirks.body, extra] {
        if let Some(fields) = fields.as_object() {
            out.extend(fields.clone());
        }
    }
    Value::Object(out)
}

/// An error that has a name instead of a number, as they arrive inside a stream.
fn problem(error: &Value, now: i64) -> ProviderError {
    let status = match error.get("type").and_then(Value::as_str).unwrap_or_default() {
        "invalid_request_error" => 400,
        "authentication_error" => 401,
        "billing_error" => 402,
        "permission_error" => 403,
        "not_found_error" => 404,
        "request_too_large" => 413,
        "rate_limit_error" => 429,
        "timeout_error" => 504,
        "overloaded_error" => 529,
        _ => 500,
    };
    let mut error = error.clone();
    if let Some(fields) = error.as_object_mut() {
        fields.entry("code").or_insert_with(|| status.into());
    }
    errors::from_event(&error, now)
}

/// One block of an answer while it is being written.
enum Block {
    Tool {
        index: usize,
        /// Some servers send the arguments whole with the first piece.
        input: Value,
        in_pieces: bool,
    },
    /// Kept as it came, because it has to go back unchanged while the model waits for a tool.
    Thought(Value),
    Other,
}

#[derive(Default)]
pub struct Decoder {
    now: i64,
    usage: Usage,
    finish: Option<Finish>,
    blocks: BTreeMap<u64, Block>,
    thoughts: Vec<Value>,
    calls: usize,
    model_seen: bool,
    anything: bool,
    closed: bool,
}

impl Decoder {
    pub fn new(now: i64) -> Self {
        Self { now, ..Default::default() }
    }
    /// The model has said why it stopped; only the end of the stream is still to come.
    pub fn is_winding_down(&self) -> bool {
        self.finish.is_some()
    }
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn event(&mut self, event: SseEvent, out: &mut Out) {
        let data = event.data.trim();
        if self.closed || data.is_empty() {
            return;
        }
        // Not part of this protocol, but some servers end every stream like this.
        if data == "[DONE]" {
            return self.end(true, out);
        }
        match serde_json::from_str::<Value>(data) {
            Ok(message) => self.chunk(&message, out),
            Err(_) => self.fail(errors::from_event(&json!({ "message": data }), self.now), out),
        }
    }

    /// One event of a stream, or a whole reply from a server that ignored the wish for a stream.
    pub fn chunk(&mut self, message: &Value, out: &mut Out) {
        if self.closed {
            return;
        }
        if let Some(error) = message.get("error").filter(|e| !e.is_null()) {
            return self.fail(problem(error, self.now), out);
        }
        let at = message.get("index").and_then(Value::as_u64).unwrap_or(0);
        match message.get("type").and_then(Value::as_str).unwrap_or_default() {
            "message_start" => {
                if let Some(m) = message.get("message") {
                    self.model(m, out);
                    // The number for the answer is only a stand-in at this point.
                    self.count(m.get("usage"), false);
                }
            }
            "content_block_start" => {
                if let Some(block) = message.get("content_block") {
                    self.start(at, block, out);
                }
            }
            "content_block_delta" => {
                if let Some(delta) = message.get("delta") {
                    self.delta(at, delta, out);
                }
            }
            "content_block_stop" => self.stop(at, out),
            "message_delta" => {
                self.count(message.get("usage"), true);
                self.reason(message.pointer("/delta/stop_reason"), out);
            }
            "message_stop" => self.end(true, out),
            "message" => {
                self.model(message, out);
                self.count(message.get("usage"), true);
                for (at, block) in message.get("content").and_then(Value::as_array).into_iter().flatten().enumerate() {
                    self.start(at as u64, block, out);
                    self.stop(at as u64, out);
                }
                self.reason(message.get("stop_reason"), out);
            }
            // "ping", and whatever will be added one day.
            _ => {}
        }
    }

    fn model(&mut self, message: &Value, out: &mut Out) {
        if !self.model_seen
            && let Some(model) = message.get("model").and_then(Value::as_str).filter(|m| !m.is_empty())
        {
            self.model_seen = true;
            out.push(Ok(ProviderEvent::Model(model.to_string())));
        }
    }

    fn count(&mut self, usage: Option<&Value>, answer_too: bool) {
        let Some(usage) = usage else { return };
        let n = |key: &str| usage.get(key).and_then(Value::as_u64);
        // The number for the question leaves out everything that was written to a cache or read from one.
        let parts = [n("input_tokens"), n("cache_creation_input_tokens"), n("cache_read_input_tokens")];
        let input: u64 = parts.into_iter().flatten().sum();
        self.usage.merge(Usage {
            // Some servers write a zero where they do not know it yet, or not any more.
            input_tokens: Some(input.max(self.usage.input_tokens.unwrap_or(0))).filter(|n| *n > 0),
            output_tokens: n("output_tokens").filter(|_| answer_too),
            reasoning_tokens: usage.pointer("/output_tokens_details/thinking_tokens").and_then(Value::as_u64),
            cached_tokens: n("cache_read_input_tokens"),
            ..Default::default()
        });
    }

    fn say(&mut self, text: &str, out: &mut Out) {
        if !text.is_empty() {
            self.anything = true;
            out.push(Ok(ProviderEvent::Text(text.to_string())));
        }
    }

    fn think(&mut self, text: &str, out: &mut Out) {
        if !text.is_empty() {
            self.anything = true;
            out.push(Ok(ProviderEvent::Thinking { chars: text.chars().count() }));
        }
    }

    fn start(&mut self, at: u64, block: &Value, out: &mut Out) {
        let text = |key: &str| block.get(key).and_then(Value::as_str).unwrap_or_default();
        let new = match text("type") {
            "text" => {
                self.say(text("text"), out);
                Block::Other
            }
            "tool_use" if !text("name").is_empty() => {
                let index = self.calls;
                self.calls += 1;
                self.anything = true;
                let id = if text("id").is_empty() { domain::ids::new_id("call") } else { text("id").to_string() };
                out.push(Ok(ProviderEvent::ToolStart { index, id, name: text("name").to_string() }));
                Block::Tool { index, input: block.get("input").cloned().unwrap_or_default(), in_pieces: false }
            }
            "thinking" => {
                self.think(text("thinking"), out);
                Block::Thought(block.clone())
            }
            // It arrives whole, and only the provider can read it.
            "redacted_thinking" => Block::Thought(block.clone()),
            _ => Block::Other,
        };
        self.blocks.insert(at, new);
    }

    fn delta(&mut self, at: u64, delta: &Value, out: &mut Out) {
        let text = |key: &str| delta.get(key).and_then(Value::as_str).unwrap_or_default();
        match (text("type"), self.blocks.get_mut(&at)) {
            ("text_delta", _) => self.say(text("text"), out),
            ("input_json_delta", Some(Block::Tool { index, in_pieces, .. })) => {
                let delta = text("partial_json").to_string();
                if !delta.is_empty() {
                    *in_pieces = true;
                    out.push(Ok(ProviderEvent::ToolArguments { index: *index, delta }));
                }
            }
            ("thinking_delta", block) => {
                if let Some(Block::Thought(thought)) = block
                    && let Some(Value::String(so_far)) = thought.get_mut("thinking")
                {
                    so_far.push_str(text("thinking"));
                }
                self.think(text("thinking"), out);
            }
            ("signature_delta", Some(Block::Thought(thought))) if thought.is_object() => {
                thought["signature"] = text("signature").into();
            }
            _ => {}
        }
    }

    fn stop(&mut self, at: u64, out: &mut Out) {
        match self.blocks.remove(&at) {
            Some(Block::Tool { index, input, in_pieces: false }) => {
                let input = if input.is_object() { input } else { json!({}) };
                out.push(Ok(ProviderEvent::ToolArguments { index, delta: input.to_string() }));
            }
            Some(Block::Thought(thought)) => self.thoughts.push(thought),
            _ => {}
        }
    }

    fn reason(&mut self, reason: Option<&Value>, out: &mut Out) {
        let Some(reason) = reason.and_then(Value::as_str) else { return };
        self.finish = Some(match reason {
            "end_turn" | "stop_sequence" => Finish::Stop,
            "max_tokens" | "model_context_window_exceeded" => Finish::Length,
            "tool_use" => Finish::ToolCalls,
            "refusal" => Finish::Refused,
            // The protocol says that such an answer has to be thrown away, its tool calls too.
            "schema_enforcement_failed" => {
                let why = "The answer did not get the form that was asked for, so the provider took it back.";
                return self.fail(ProviderError::new(ErrorKind::InvalidToolCall, why), out);
            }
            _ => Finish::Unknown,
        });
    }

    fn fail(&mut self, error: ProviderError, out: &mut Out) {
        self.closed = true;
        if self.usage != Usage::default() {
            out.push(Ok(ProviderEvent::Usage(self.usage)));
        }
        out.push(Err(error));
    }

    /// `said_done`: the server ended the stream itself, as opposed to the connection being gone.
    pub fn end(&mut self, said_done: bool, out: &mut Out) {
        if self.closed {
            return;
        }
        if self.finish.is_none() && !(said_done && self.anything) {
            let why = if self.anything {
                "The connection closed before the answer was complete."
            } else {
                "The provider closed the connection without an answer."
            };
            return self.fail(ProviderError::new(ErrorKind::StreamInterrupted, why), out);
        }
        // A block may be left open at the end, and then nothing comes after it.
        while let Some(at) = self.blocks.keys().next().copied() {
            self.stop(at, out);
        }
        self.closed = true;
        // Only needed while the model waits for the results of its tools.
        if self.calls > 0 && !self.thoughts.is_empty() {
            out.push(Ok(ProviderEvent::Continuation(json!({ "thinking": self.thoughts }))));
        }
        if self.usage != Usage::default() {
            out.push(Ok(ProviderEvent::Usage(self.usage)));
        }
        let finish = match self.finish {
            Some(Finish::Stop | Finish::Unknown) | None if self.calls > 0 => Finish::ToolCalls,
            Some(finish) => finish,
            None => Finish::Unknown,
        };
        out.push(Ok(ProviderEvent::Finish(finish)));
    }
}
