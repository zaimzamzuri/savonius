//! The Chat Completions protocol, which almost every provider speaks, each with its own accent.

use crate::errors;
use crate::profile::Quirks;
use crate::sse::SseEvent;
use crate::think::ThinkFilter;
use domain::chat::{ChatRequest, Finish, Message, Part, ResponseFormat, Role, ToolChoice, Usage};
use domain::error::{ErrorKind, ProviderError};
use domain::event::ProviderEvent;
use serde_json::{Map, Value, json};
use std::borrow::Cow;
use std::collections::HashMap;

pub type Out = Vec<Result<ProviderEvent, ProviderError>>;

/// Which model at which provider a message is written for. Continuation data only goes back to where it came from.
pub struct Target<'a> {
    pub provider: &'a str,
    pub model: &'a str,
}

fn part(p: &Part) -> Value {
    match p {
        Part::Text { text } => json!({ "type": "text", "text": text }),
        Part::Image { mime, data } => {
            json!({ "type": "image_url", "image_url": { "url": format!("data:{mime};base64,{data}") } })
        }
        Part::Audio { mime, data } => {
            let format = if mime.contains("wav") { "wav" } else { "mp3" };
            json!({ "type": "input_audio", "input_audio": { "data": data, "format": format } })
        }
        Part::File { name, mime, data } => {
            json!({ "type": "file", "file": { "filename": name, "file_data": format!("data:{mime};base64,{data}") } })
        }
    }
}

fn message(m: &Message, to: &Target) -> Value {
    let mut out = Map::new();
    let role = match m.role {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
    };
    out.insert("role".into(), role.into());
    let only_text = m.parts.iter().all(|p| matches!(p, Part::Text { .. }));
    let content = if only_text { Value::String(m.text()) } else { m.parts.iter().map(part).collect() };
    let calls = !m.tool_calls.is_empty();
    out.insert("content".into(), if calls && m.parts.is_empty() { Value::Null } else { content });
    if calls {
        let list: Vec<Value> = m
            .tool_calls
            .iter()
            .map(|c| {
                // Models write broken JSON now and then. The answer to such a call says so, but the call itself stays in the
                // conversation, and servers that read it refuse everything from then on.
                let whole = serde_json::from_str::<Map<String, Value>>(&c.arguments).is_ok();
                let arguments = if whole { &c.arguments } else { "{}" };
                json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": arguments } })
            })
            .collect();
        out.insert("tool_calls".into(), list.into());
    }
    if let Some(id) = &m.tool_call_id {
        out.insert("tool_call_id".into(), id.as_str().into());
    }
    if let Some(c) = &m.continuation
        && c.provider == to.provider
        && c.model == to.model
        && let Some(fields) = c.data.as_object()
    {
        out.extend(fields.clone());
    }
    Value::Object(out)
}

/// What `m` says goes behind what `last` says.
fn join(last: &mut Message, m: &Message) {
    let mut more = m.parts.iter().peekable();
    if let (Some(Part::Text { text }), Some(Part::Text { text: next })) = (last.parts.last_mut(), more.peek()) {
        text.push_str("\n\n");
        text.push_str(next);
        more.next();
    }
    last.parts.extend(more.cloned());
}

/// A question that never got an answer leaves two messages of the user in a row, and a model that was asked to go on
/// leaves two of its own. Models with a strict template refuse the whole conversation because of it.
///
/// Other programs send instructions in several parts, or new ones later. Those become one message at the start. Of two, the
/// templates of gpt-oss and MiniMax leave one out without a word, and those of Qwen 3.5 and Mistral refuse the conversation.
fn one_after_the_other(messages: &[Message]) -> Vec<Cow<'_, Message>> {
    let mut out: Vec<Cow<Message>> = Vec::with_capacity(messages.len());
    for m in messages.iter().filter(|m| m.role == Role::System) {
        match out.first_mut() {
            Some(rules) => join(rules.to_mut(), m),
            None => out.push(Cow::Borrowed(m)),
        }
    }
    for m in messages.iter().filter(|m| m.role != Role::System) {
        let goes_on = |l: &Message| match m.role {
            Role::User => l.role == Role::User,
            Role::Assistant => l.role == Role::Assistant && l.tool_calls.is_empty(),
            _ => false,
        };
        let Some(last) = out.last_mut().filter(|l| goes_on(l)) else {
            out.push(Cow::Borrowed(m));
            continue;
        };
        let last = last.to_mut();
        last.tool_calls.clone_from(&m.tool_calls);
        last.continuation = m.continuation.clone().or(last.continuation.take());
        join(last, m);
    }
    out
}

/// What the chat templates of some families of models insist on, as read in the templates themselves. A server that runs
/// one refuses the whole conversation otherwise, or leaves a part of it out without a word. Models take over from each
/// other in the middle of a job, so each of them gets to see steps that another one wrote.
struct Habits {
    /// The names of calls have nine letters or digits (Mistral).
    nine_letters: bool,
    /// They are "functions.NAME:NUMBER", counted through the whole conversation (Kimi).
    counted: bool,
    /// One call in each message. Llama 3 refuses more, and gpt-oss only gets to see the first.
    one_call: bool,
    /// After a result the model has to speak before the user does (Mistral).
    model_first: bool,
}

impl Habits {
    fn of(model: &str) -> Self {
        let name = model.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
        // Mistral, Ministral, Magistral, Devstral, Codestral; Mixtral, Pixtral, Voxtral.
        let mistral = has(&["stral", "xtral"]);
        Self {
            nine_letters: mistral,
            counted: has(&["kimi"]),
            one_call: has(&["llama-3", "llama3", "gpt-oss", "gigachat"]),
            model_first: mistral,
        }
    }

    fn apply<'a>(&self, messages: Vec<Cow<'a, Message>>) -> Vec<Cow<'a, Message>> {
        let messages = if self.one_call { one_call_each(messages) } else { messages };
        let mut out: Vec<Cow<Message>> = Vec::with_capacity(messages.len() + 1);
        let mut names: HashMap<String, String> = HashMap::new();
        let mut count = 0;
        for mut m in messages {
            if self.model_first && m.role == Role::User && out.last().is_some_and(|l| l.role == Role::Tool) {
                out.push(Cow::Owned(Message::assistant("I have read this.")));
            }
            if self.nine_letters || self.counted {
                for i in 0..m.tool_calls.len() {
                    let call = &m.tool_calls[i];
                    let name =
                        if self.counted { format!("functions.{}:{count}", call.name) } else { nine_letters(&call.id) };
                    count += 1;
                    names.insert(call.id.clone(), name.clone());
                    m.to_mut().tool_calls[i].id = name;
                }
                if let Some(name) = m.tool_call_id.as_ref().and_then(|id| names.get(id)).cloned() {
                    m.to_mut().tool_call_id = Some(name);
                }
            }
            out.push(m);
        }
        out
    }
}

/// Always the same name for the same call.
fn nine_letters(id: &str) -> String {
    if id.len() == 9 && id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return id.into();
    }
    let mut n = id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |n, b| (n ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    let mut letter = || {
        let c = b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize];
        n /= 36;
        char::from(c)
    };
    (0..9).map(|_| letter()).collect()
}

/// Calls that were made at the same time, as if they had been made one after the other.
fn one_call_each(messages: Vec<Cow<'_, Message>>) -> Vec<Cow<'_, Message>> {
    let mut out = Vec::with_capacity(messages.len());
    let mut rest = messages.into_iter().peekable();
    while let Some(m) = rest.next() {
        if m.tool_calls.len() < 2 {
            out.push(m);
            continue;
        }
        let mut results: Vec<Cow<Message>> = Vec::new();
        while let Some(result) = rest.next_if(|r| r.role == Role::Tool) {
            results.push(result);
        }
        for (i, call) in m.tool_calls.iter().enumerate() {
            // Words and thoughts came before the first of them.
            let step = if i == 0 { m.clone().into_owned() } else { Message::assistant("") };
            out.push(Cow::Owned(Message { tool_calls: vec![call.clone()], ..step }));
            let (mine, others) = results.into_iter().partition(|r| r.tool_call_id.as_ref() == Some(&call.id));
            out.extend::<Vec<_>>(mine);
            results = others;
        }
        out.append(&mut results);
    }
    out
}

/// Puts `value` at a path such as "reasoning.effort".
fn put(body: &mut Map<String, Value>, path: &str, value: Value) {
    match path.split_once('.') {
        None => {
            body.insert(path.to_string(), value);
        }
        Some((first, rest)) => {
            let inner = body.entry(first).or_insert_with(|| json!({}));
            if let Some(inner) = inner.as_object_mut() {
                put(inner, rest, value);
            }
        }
    }
}

pub fn body(request: &ChatRequest, to: &Target, quirks: &Quirks, extra: &Value) -> Value {
    let mut out = Map::new();
    out.insert("model".into(), to.model.into());
    let messages = Habits::of(to.model).apply(one_after_the_other(&request.messages));
    out.insert("messages".into(), messages.iter().map(|m| message(m, to)).collect());
    let format = request
        .response_format
        .as_ref()
        .filter(|_| !quirks.no_answer_format && (request.tools.is_empty() || !quirks.no_schema_with_tools));
    let whole = quirks.no_schema_in_stream && matches!(format, Some(ResponseFormat::Schema { .. }));
    out.insert("stream".into(), (!whole).into());
    if quirks.stream_usage != Some(false) && !whole {
        out.insert("stream_options".into(), json!({ "include_usage": true }));
    }
    if !request.tools.is_empty() {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.parameters } }))
            .collect();
        out.insert("tools".into(), tools.into());
        let choice = match &request.tool_choice {
            ToolChoice::Auto => None,
            ToolChoice::None => Some(json!("none")),
            ToolChoice::Required => Some(json!("required")),
            ToolChoice::Tool(name) => Some(json!({ "type": "function", "function": { "name": name } })),
        };
        if let Some(choice) = choice {
            out.insert("tool_choice".into(), choice);
        }
    }
    if let Some(format) = format {
        let value = match format {
            ResponseFormat::Json => json!({ "type": "json_object" }),
            ResponseFormat::Schema { name, schema } => {
                json!({ "type": "json_schema", "json_schema": { "name": name, "strict": true, "schema": schema } })
            }
        };
        out.insert("response_format".into(), value);
    }
    if let Some(n) = request.max_output_tokens {
        put(&mut out, quirks.max_tokens_field.as_deref().unwrap_or("max_tokens"), n.into());
    }
    if let Some(level) = &request.reasoning_effort {
        put(&mut out, quirks.reasoning_field.as_deref().unwrap_or("reasoning_effort"), level.as_str().into());
    }
    if let (Some(field), Some(n)) = (&quirks.thinking_limit_field, request.max_thinking) {
        put(&mut out, field, n.into());
    }
    for (name, value) in [("temperature", request.temperature), ("top_p", request.top_p)] {
        if let Some(value) = value {
            out.insert(name.into(), value.into());
        }
    }
    if !request.stop.is_empty() {
        out.insert("stop".into(), request.stop.clone().into());
    }
    if let Some(seed) = request.seed {
        out.insert("seed".into(), seed.into());
    }
    for fields in [&quirks.body, extra] {
        if let Some(fields) = fields.as_object() {
            out.extend(fields.clone());
        }
    }
    Value::Object(out)
}

fn count(value: &Value, pointer: &str) -> Option<u64> {
    let v = value.pointer(pointer)?;
    v.as_u64().or_else(|| v.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64))
}

fn usage(value: &Value) -> Usage {
    Usage {
        input_tokens: count(value, "/prompt_tokens"),
        output_tokens: count(value, "/completion_tokens"),
        reasoning_tokens: count(value, "/completion_tokens_details/reasoning_tokens"),
        cached_tokens: count(value, "/prompt_tokens_details/cached_tokens")
            .or_else(|| count(value, "/prompt_cache_hit_tokens")),
        request_units: None,
        cost_usd: value.get("cost").and_then(|c| c.as_f64().or_else(|| c.as_str()?.parse().ok())),
    }
}

#[derive(Default)]
struct Slot {
    /// The number the provider uses for the call, if it uses one.
    theirs: Option<u64>,
    id: String,
    name: String,
    /// Arguments that arrived before the name did.
    waiting: String,
}

#[derive(Default)]
pub struct Decoder {
    pub now: i64,
    think: ThinkFilter,
    slots: Vec<Slot>,
    usage: Usage,
    finish: Option<Finish>,
    model_seen: bool,
    anything: bool,
    details: Vec<Value>,
    reasoning: String,
    reasoning_field: &'static str,
    closed: bool,
}

impl Decoder {
    pub fn new(now: i64) -> Self {
        Self { now, ..Default::default() }
    }

    /// The model has said why it stopped; only the token count may still follow.
    pub fn is_winding_down(&self) -> bool {
        self.finish.is_some()
    }
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn event(&mut self, event: SseEvent, out: &mut Out) {
        if self.closed {
            return;
        }
        let data = event.data.trim();
        if data == "[DONE]" {
            return self.end(true, out);
        }
        let Ok(chunk) = serde_json::from_str::<Value>(data) else {
            // Not JSON: some gateways put a plain sentence on the line when they give up.
            if !data.is_empty() {
                self.fail(errors::from_event(&json!({ "message": data }), self.now), out);
            }
            return;
        };
        self.chunk(&chunk, out);
    }

    /// One piece of a stream, or a whole reply from a provider that ignored the wish for a stream.
    pub fn chunk(&mut self, chunk: &Value, out: &mut Out) {
        if let Some(error) = chunk.get("error").filter(|e| !e.is_null()) {
            return self.fail(errors::from_event(error, self.now), out);
        }
        if !self.model_seen
            && let Some(model) = chunk.get("model").and_then(Value::as_str).filter(|m| !m.is_empty())
        {
            self.model_seen = true;
            out.push(Ok(ProviderEvent::Model(model.to_string())));
        }
        for place in ["/usage", "/x_groq/usage"] {
            if let Some(value) = chunk.pointer(place).filter(|u| u.is_object()) {
                self.usage.merge(usage(value));
            }
        }
        if let Some(error) = chunk.pointer("/x_groq/error").and_then(Value::as_str) {
            return self.fail(errors::from_event(&json!({ "message": error }), self.now), out);
        }
        let Some(choice) = chunk.pointer("/choices/0") else { return };
        if let Some(delta) = choice.get("delta").or_else(|| choice.get("message")).filter(|d| d.is_object()) {
            self.delta(delta, out);
        }
        match choice.get("finish_reason").and_then(Value::as_str) {
            None | Some("") => {}
            Some("error") => self.fail(
                ProviderError::new(ErrorKind::ProviderUnavailable, "The provider stopped the answer with an error."),
                out,
            ),
            Some(reason) => {
                self.finish = Some(match reason {
                    "stop" | "end_turn" | "eos" | "eos_token" | "stop_sequence" => Finish::Stop,
                    "length" | "max_tokens" | "model_length" => Finish::Length,
                    "tool_calls" | "function_call" | "tool_use" => Finish::ToolCalls,
                    "content_filter" | "refusal" | "safety" => Finish::Refused,
                    _ => Finish::Unknown,
                })
            }
        }
    }

    fn delta(&mut self, delta: &Value, out: &mut Out) {
        let mut thought = 0;
        for field in ["reasoning_content", "reasoning"] {
            if let Some(text) = delta.get(field).and_then(Value::as_str).filter(|t| !t.is_empty()) {
                thought += text.chars().count();
                if self.reasoning_field.is_empty() {
                    self.reasoning_field = field;
                }
                if self.reasoning_field == field {
                    self.reasoning.push_str(text);
                }
                break;
            }
        }
        if let Some(details) = delta.get("reasoning_details").and_then(Value::as_array) {
            details.iter().for_each(|d| self.detail(d));
        }
        let content = match delta.get("content") {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Array(parts)) => parts.iter().filter_map(|p| p.get("text").and_then(Value::as_str)).collect(),
            _ => String::new(),
        };
        if !content.is_empty() {
            let split = self.think.feed(&content);
            thought += split.thought.chars().count();
            self.text(split.answer, out);
        }
        if let Some(text) = delta.get("refusal").and_then(Value::as_str).filter(|t| !t.is_empty()) {
            self.text(text.to_string(), out);
            self.finish = Some(Finish::Refused);
        }
        if thought > 0 {
            self.anything = true;
            out.push(Ok(ProviderEvent::Thinking { chars: thought }));
        }
        for call in delta.get("tool_calls").and_then(Value::as_array).into_iter().flatten() {
            self.tool(call, out);
        }
    }

    fn text(&mut self, text: String, out: &mut Out) {
        if !text.is_empty() {
            self.anything = true;
            out.push(Ok(ProviderEvent::Text(text)));
        }
    }

    /// Pieces of the same thought are joined again, because the provider wants them back whole.
    fn detail(&mut self, piece: &Value) {
        let same = |a: &Value, b: &Value| {
            a.get("type") == b.get("type")
                && a.get("index") == b.get("index")
                && a.get("id").is_none_or(|id| Some(id) == b.get("id") || b.get("id").is_none_or(Value::is_null))
        };
        match (self.details.last_mut(), piece) {
            (Some(last), Value::Object(new)) if same(last, piece) => {
                let Some(last) = last.as_object_mut() else { return };
                for (key, value) in new {
                    match (last.get_mut(key), value) {
                        (Some(Value::String(old)), Value::String(more))
                            if matches!(key.as_str(), "text" | "summary" | "data") =>
                        {
                            old.push_str(more)
                        }
                        (_, Value::Null) => {}
                        _ => {
                            last.insert(key.clone(), value.clone());
                        }
                    }
                }
            }
            _ => self.details.push(piece.clone()),
        }
    }

    fn tool(&mut self, call: &Value, out: &mut Out) {
        let theirs = call.get("index").and_then(Value::as_u64);
        let text = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").to_string();
        let id = text(call.get("id"));
        let name = text(call.pointer("/function/name"));
        let arguments = match call.pointer("/function/arguments") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            // Sent as JSON instead of as text.
            Some(other) => other.to_string(),
        };
        // The newest call with this number. Some providers number every call 0 and only the id tells them apart.
        let known = match theirs {
            Some(n) => self
                .slots
                .iter()
                .rposition(|s| s.theirs == Some(n))
                .filter(|i| id.is_empty() || self.slots[*i].id == id || name.is_empty()),
            None if !id.is_empty() => self.slots.iter().rposition(|s| s.id == id),
            None if name.is_empty() => self.slots.len().checked_sub(1),
            None => None,
        };
        let index = known.unwrap_or_else(|| {
            let id = if id.is_empty() { domain::ids::new_id("call") } else { id };
            self.slots.push(Slot { theirs, id, ..Default::default() });
            self.slots.len() - 1
        });
        self.anything = true;
        let slot = &mut self.slots[index];
        if slot.name.is_empty() {
            if name.is_empty() {
                slot.waiting.push_str(&arguments);
                return;
            }
            slot.name = name;
            out.push(Ok(ProviderEvent::ToolStart { index, id: slot.id.clone(), name: slot.name.clone() }));
            let delta = std::mem::take(&mut slot.waiting) + &arguments;
            if !delta.is_empty() {
                out.push(Ok(ProviderEvent::ToolArguments { index, delta }));
            }
        } else if !arguments.is_empty() {
            out.push(Ok(ProviderEvent::ToolArguments { index, delta: arguments }));
        }
    }

    fn fail(&mut self, error: ProviderError, out: &mut Out) {
        self.closed = true;
        if self.usage != Usage::default() {
            out.push(Ok(ProviderEvent::Usage(self.usage)));
        }
        out.push(Err(error));
    }

    /// `said_done`: the provider ended the stream itself, as opposed to the connection being gone.
    pub fn end(&mut self, said_done: bool, out: &mut Out) {
        if self.closed {
            return;
        }
        let split = self.think.finish();
        self.text(split.answer, out);
        if !split.thought.is_empty() {
            out.push(Ok(ProviderEvent::Thinking { chars: split.thought.chars().count() }));
        }
        if self.finish.is_none() && !(said_done && self.anything) {
            let why = if self.anything {
                "The connection closed before the answer was complete."
            } else {
                "The provider closed the connection without an answer."
            };
            return self.fail(ProviderError::new(ErrorKind::StreamInterrupted, why), out);
        }
        self.closed = true;
        let calls = self.slots.iter().any(|s| !s.name.is_empty());
        if calls {
            // Only needed while the model waits for the results of its tools.
            let back = if !self.details.is_empty() {
                json!({ "reasoning_details": self.details })
            } else if !self.reasoning.is_empty() {
                json!({ self.reasoning_field: self.reasoning })
            } else {
                Value::Null
            };
            if !back.is_null() {
                out.push(Ok(ProviderEvent::Continuation(back)));
            }
        }
        if self.usage != Usage::default() {
            out.push(Ok(ProviderEvent::Usage(self.usage)));
        }
        let finish = match self.finish {
            // Several providers say "stop" although they are waiting for a tool.
            Some(Finish::Stop | Finish::Unknown) | None if calls => Finish::ToolCalls,
            Some(finish) => finish,
            None => Finish::Unknown,
        };
        out.push(Ok(ProviderEvent::Finish(finish)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::chat::ToolCall;

    #[test]
    fn a_question_without_an_answer_and_the_next_one_go_as_one() {
        let picture = Part::Image { mime: "image/png".into(), data: "AAAA".into() };
        let request = ChatRequest {
            messages: vec![
                Message::system("Help."),
                Message::user("First?"),
                Message { parts: vec![Part::Text { text: "Second?".into() }, picture], ..Message::user("") },
                Message::user("Third?"),
                Message::assistant("Yes."),
                Message::user("Fourth?"),
            ],
            ..Default::default()
        };
        let out = body(&request, &Target { provider: "p", model: "m" }, &Quirks::default(), &Value::Null);
        let roles: Vec<&str> = out["messages"].as_array().unwrap().iter().filter_map(|m| m["role"].as_str()).collect();
        assert_eq!(roles, ["system", "user", "assistant", "user"]);
        let parts = out["messages"][1]["content"].as_array().unwrap();
        assert_eq!(parts[0]["text"], "First?\n\nSecond?");
        assert_eq!((parts[1]["type"].as_str(), parts[2]["text"].as_str()), (Some("image_url"), Some("Third?")));
        assert_eq!(out["messages"][3]["content"], "Fourth?");
        assert_eq!(request.messages.len(), 6, "what is stored stays as it is");
    }

    #[test]
    fn every_model_gets_all_instructions() {
        let messages = vec![
            Message::system("Be short."),
            Message::system("Speak Malay."),
            Message::user("Hello"),
            Message::assistant("Hai."),
            Message::system("The user is in a hurry."),
            Message::user("The weather?"),
        ];
        let request = ChatRequest { messages, ..Default::default() };
        let out = body(&request, &Target { provider: "p", model: "m" }, &Quirks::default(), &Value::Null);
        let messages = out["messages"].as_array().unwrap();
        assert_eq!(roles(messages), ["system", "user", "assistant", "user"]);
        assert_eq!(messages[0]["content"], "Be short.\n\nSpeak Malay.\n\nThe user is in a hurry.");
    }

    /// The app asked it to go on, and that stands in no conversation.
    #[test]
    fn two_answers_in_a_row_go_as_one() {
        let call = ToolCall { id: "c".into(), name: "read_file".into(), arguments: "{}".into() };
        let thought = |what: &str| {
            let data = json!({ "reasoning_content": what });
            Some(domain::chat::Continuation { provider: "p".into(), model: "m".into(), data })
        };
        let request = ChatRequest {
            messages: vec![
                Message::user("Do both."),
                Message { continuation: thought("first"), ..Message::assistant("One is there.") },
                Message {
                    continuation: thought("second"),
                    tool_calls: vec![call.clone()],
                    ..Message::assistant("Now the other.")
                },
                Message::tool(&call, "ok"),
                Message::assistant("Both are there."),
                Message::assistant("Nothing is left."),
            ],
            ..Default::default()
        };
        let out = body(&request, &Target { provider: "p", model: "m" }, &Quirks::default(), &Value::Null);
        let messages = out["messages"].as_array().unwrap();
        assert_eq!(roles(messages), ["user", "assistant", "tool", "assistant"]);
        assert_eq!(messages[1]["content"], "One is there.\n\nNow the other.");
        assert_eq!(
            (&messages[1]["tool_calls"][0]["id"], &messages[1]["reasoning_content"]),
            (&json!("c"), &json!("second"))
        );
        assert_eq!(messages[3]["content"], "Both are there.\n\nNothing is left.");
    }

    /// Two calls at the same time with what came back, and then the user speaks.
    fn steps() -> ChatRequest {
        let call = |id: &str, name: &str, arguments: &str| ToolCall {
            id: id.into(),
            name: name.into(),
            arguments: arguments.into(),
        };
        let calls = vec![call("call_1a", "read_file", "{\"path\":\"a\"}"), call("call_2b", "list_files", "{\"pa")];
        let results = [Message::tool(&calls[0], "A"), Message::tool(&calls[1], "B")];
        let mut messages = vec![Message::system("Help."), Message::user("Look")];
        messages.push(Message { tool_calls: calls, ..Message::assistant("I look.") });
        messages.extend(results);
        messages.push(Message::user("And now?"));
        ChatRequest { messages, ..Default::default() }
    }
    fn sent(model: &str) -> Vec<Value> {
        let out = body(&steps(), &Target { provider: "p", model }, &Quirks::default(), &Value::Null);
        out["messages"].as_array().unwrap().clone()
    }
    fn roles(messages: &[Value]) -> Vec<&str> {
        messages.iter().filter_map(|m| m["role"].as_str()).collect()
    }

    #[test]
    fn each_family_gets_the_steps_of_the_others_as_its_template_wants_them() {
        let usual = sent("qwen4-35b-a3b");
        assert_eq!(roles(&usual), ["system", "user", "assistant", "tool", "tool", "user"]);
        assert_eq!(
            (usual[2]["tool_calls"][0]["id"].as_str(), usual[3]["tool_call_id"].as_str()),
            (Some("call_1a"), Some("call_1a"))
        );

        for model in ["openai/gpt-oss-120b", "llama3.1-8b", "meta-llama/Llama-3.3-70B-Instruct"] {
            let one = sent(model);
            assert_eq!(roles(&one), ["system", "user", "assistant", "tool", "assistant", "tool", "user"], "{model}");
            assert_eq!((one[2]["content"].as_str(), one[4]["content"].is_null()), (Some("I look."), true));
            for (step, name) in [(2, "read_file"), (4, "list_files")] {
                let calls = one[step]["tool_calls"].as_array().unwrap();
                assert_eq!((calls.len(), calls[0]["function"]["name"].as_str()), (1, Some(name)));
                assert_eq!(calls[0]["id"], one[step + 1]["tool_call_id"], "each result stands behind its call");
            }
        }

        for model in ["mistral-small-latest", "devstral-2512", "open-mixtral-8x22b"] {
            let strict = sent(model);
            assert_eq!(roles(&strict), ["system", "user", "assistant", "tool", "tool", "assistant", "user"], "{model}");
            for (i, result) in [(0, 3), (1, 4)] {
                let id = strict[2]["tool_calls"][i]["id"].as_str().unwrap();
                assert!(id.len() == 9 && id.bytes().all(|b| b.is_ascii_alphanumeric()), "{id}");
                assert_eq!(strict[result]["tool_call_id"], id);
            }
            assert_ne!(strict[3]["tool_call_id"], strict[4]["tool_call_id"]);
        }
        assert_eq!(nine_letters("D681PevKs"), "D681PevKs", "its own names stay");

        let counted = sent("moonshotai/kimi-k3");
        let ids: Vec<&str> =
            counted[2]["tool_calls"].as_array().unwrap().iter().filter_map(|c| c["id"].as_str()).collect();
        assert_eq!(ids, ["functions.read_file:0", "functions.list_files:1"]);
        assert_eq!((&counted[3]["tool_call_id"], &counted[4]["tool_call_id"]), (&json!(ids[0]), &json!(ids[1])));
    }

    #[test]
    fn a_call_with_broken_arguments_does_not_spoil_the_conversation() {
        let calls = sent("qwen3.5-9b")[2]["tool_calls"].clone();
        assert_eq!(calls[0]["function"]["arguments"], "{\"path\":\"a\"}");
        assert_eq!(calls[1]["function"]["arguments"], "{}");
    }
}
