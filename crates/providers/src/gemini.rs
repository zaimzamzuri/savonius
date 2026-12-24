//! Google's own protocol. Written after the machine-readable description at
//! https://generativelanguage.googleapis.com/$discovery/rest?version=v1beta

use crate::errors;
use crate::openai::{Out, Target};
use crate::sse::SseEvent;
use domain::chat::{ChatRequest, Finish, Message, Part, ResponseFormat, Role, ToolChoice, Usage};
use domain::error::{ErrorKind, ProviderError};
use domain::event::ProviderEvent;
use serde_json::{Map, Value, json};

/// Google's documented value for calls in the history that another model made and that carry no signature.
const FOREIGN: &str = "skip_thought_signature_validator";

fn part(p: &Part) -> Value {
    match p {
        Part::Text { text } => json!({ "text": text }),
        Part::Image { mime, data } | Part::Audio { mime, data } | Part::File { mime, data, .. } => {
            json!({ "inlineData": { "mimeType": mime, "data": data } })
        }
    }
}

fn parts(m: &Message, to: &Target) -> Vec<Value> {
    if m.role == Role::Tool {
        let mut response = json!({ "name": m.tool_name, "response": { "result": m.text() } });
        if let Some(id) = &m.tool_call_id {
            response["id"] = id.as_str().into();
        }
        return vec![json!({ "functionResponse": response })];
    }
    let mut out: Vec<Value> =
        m.parts.iter().filter(|p| !matches!(p, Part::Text { text } if text.is_empty())).map(part).collect();
    let mine = m.continuation.as_ref().filter(|c| c.provider == to.provider && c.model == to.model);
    for (i, call) in m.tool_calls.iter().enumerate() {
        let arguments =
            serde_json::from_str::<Value>(&call.arguments).ok().filter(Value::is_object).unwrap_or_else(|| json!({}));
        let mut item = json!({ "functionCall": { "id": call.id, "name": call.name, "args": arguments } });
        let signature = match mine {
            Some(c) => c.data.get("signatures").and_then(|s| s.get(&call.id)).and_then(Value::as_str),
            // Only the first call of a step needs one.
            None => (i == 0).then_some(FOREIGN),
        };
        if let Some(signature) = signature {
            item["thoughtSignature"] = signature.into();
        }
        out.push(item);
    }
    out
}

pub fn body(request: &ChatRequest, to: &Target, extra: &Value) -> Value {
    let mut contents: Vec<Value> = Vec::new();
    let mut system: Vec<String> = Vec::new();
    for m in &request.messages {
        if m.role == Role::System {
            system.push(m.text());
            continue;
        }
        let role = if m.role == Role::Assistant { "model" } else { "user" };
        let new = parts(m, to);
        if new.is_empty() {
            continue;
        }
        // The results of parallel calls belong in one turn, and two turns of the same role in a row are refused.
        match contents.last_mut().filter(|c| c["role"] == role).and_then(|c| c["parts"].as_array_mut()) {
            Some(list) => list.extend(new),
            None => contents.push(json!({ "role": role, "parts": new })),
        }
    }
    let mut out = Map::new();
    out.insert("contents".into(), contents.into());
    if !system.is_empty() {
        out.insert("systemInstruction".into(), json!({ "parts": [{ "text": system.join("\n\n") }] }));
    }
    if !request.tools.is_empty() {
        let list: Vec<Value> = request
            .tools
            .iter()
            .map(|t| json!({ "name": t.name, "description": t.description, "parametersJsonSchema": t.parameters }))
            .collect();
        out.insert("tools".into(), json!([{ "functionDeclarations": list }]));
        let config = match &request.tool_choice {
            ToolChoice::Auto => None,
            ToolChoice::None => Some(json!({ "mode": "NONE" })),
            ToolChoice::Required => Some(json!({ "mode": "ANY" })),
            ToolChoice::Tool(name) => Some(json!({ "mode": "ANY", "allowedFunctionNames": [name] })),
        };
        if let Some(config) = config {
            out.insert("toolConfig".into(), json!({ "functionCallingConfig": config }));
        }
    }
    let mut config = Map::new();
    if let Some(n) = request.max_output_tokens {
        config.insert("maxOutputTokens".into(), n.into());
    }
    if let Some(t) = request.temperature {
        config.insert("temperature".into(), t.into());
    }
    if let Some(p) = request.top_p {
        config.insert("topP".into(), p.into());
    }
    if let Some(seed) = request.seed {
        config.insert("seed".into(), seed.into());
    }
    if !request.stop.is_empty() {
        config.insert("stopSequences".into(), request.stop.iter().take(5).cloned().collect());
    }
    match &request.response_format {
        None => {}
        Some(format) => {
            config.insert("responseMimeType".into(), "application/json".into());
            if let ResponseFormat::Schema { schema, .. } = format {
                config.insert("responseJsonSchema".into(), schema.clone());
            }
        }
    }
    if let Some(level) = &request.reasoning_effort {
        let level = match level.as_str() {
            "none" => "MINIMAL".to_string(),
            "max" => "XHIGH".to_string(),
            other => other.to_uppercase(),
        };
        config.insert("thinkingConfig".into(), json!({ "thinkingLevel": level }));
    }
    if !config.is_empty() {
        out.insert("generationConfig".into(), config.into());
    }
    if let Some(fields) = extra.as_object() {
        out.extend(fields.clone());
    }
    Value::Object(out)
}

#[derive(Default)]
pub struct Decoder {
    now: i64,
    usage: Usage,
    finish: Option<Finish>,
    calls: usize,
    signatures: Map<String, Value>,
    model_seen: bool,
    closed: bool,
}

impl Decoder {
    pub fn new(now: i64) -> Self {
        Self { now, ..Default::default() }
    }
    pub fn is_winding_down(&self) -> bool {
        self.finish.is_some()
    }
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn event(&mut self, event: SseEvent, out: &mut Out) {
        if self.closed || event.data.trim().is_empty() {
            return;
        }
        match serde_json::from_str::<Value>(&event.data) {
            Ok(chunk) => self.chunk(&chunk, out),
            Err(_) => self.fail(
                ProviderError::new(ErrorKind::UnknownProviderError, "The provider sent something that cannot be read."),
                out,
            ),
        }
    }

    pub fn chunk(&mut self, chunk: &Value, out: &mut Out) {
        if let Value::Array(list) = chunk {
            return list.iter().for_each(|c| self.chunk(c, out));
        }
        if self.closed {
            return;
        }
        if let Some(error) = chunk.get("error").filter(|e| !e.is_null()) {
            return self.fail(errors::from_event(error, self.now), out);
        }
        if !self.model_seen
            && let Some(model) = chunk.get("modelVersion").and_then(Value::as_str)
        {
            self.model_seen = true;
            out.push(Ok(ProviderEvent::Model(model.to_string())));
        }
        if let Some(u) = chunk.get("usageMetadata") {
            let n = |key: &str| u.get(key).and_then(Value::as_u64);
            let thoughts = n("thoughtsTokenCount");
            self.usage.merge(Usage {
                input_tokens: n("promptTokenCount").map(|p| p + n("toolUsePromptTokenCount").unwrap_or(0)),
                // Google counts thinking apart from the answer; here "output" is everything the model wrote.
                output_tokens: match (n("candidatesTokenCount"), thoughts) {
                    (None, None) => None,
                    (answer, thoughts) => Some(answer.unwrap_or(0) + thoughts.unwrap_or(0)),
                },
                reasoning_tokens: thoughts,
                cached_tokens: n("cachedContentTokenCount"),
                ..Default::default()
            });
        }
        if let Some(reason) = chunk.pointer("/promptFeedback/blockReason").and_then(Value::as_str) {
            return self.fail(
                ProviderError::new(
                    ErrorKind::Refused,
                    format!("Google blocked the request ({}).", reason.to_lowercase()),
                ),
                out,
            );
        }
        for part in chunk.pointer("/candidates/0/content/parts").and_then(Value::as_array).into_iter().flatten() {
            if let Some(call) = part.get("functionCall") {
                let name = call.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
                if name.is_empty() {
                    continue;
                }
                let id = call
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|i| !i.is_empty())
                    .map_or_else(|| domain::ids::new_id("call"), str::to_string);
                if let Some(signature) = part.get("thoughtSignature").and_then(Value::as_str) {
                    self.signatures.insert(id.clone(), signature.into());
                }
                let index = self.calls;
                self.calls += 1;
                out.push(Ok(ProviderEvent::ToolStart { index, id, name }));
                let arguments =
                    call.get("args").filter(|a| a.is_object()).map_or_else(|| "{}".to_string(), Value::to_string);
                out.push(Ok(ProviderEvent::ToolArguments { index, delta: arguments }));
            } else if let Some(text) = part.get("text").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                out.push(Ok(if part.get("thought") == Some(&Value::Bool(true)) {
                    ProviderEvent::Thinking { chars: text.chars().count() }
                } else {
                    ProviderEvent::Text(text.to_string())
                }));
            }
        }
        let Some(reason) = chunk.pointer("/candidates/0/finishReason").and_then(Value::as_str) else { return };
        let detail = chunk.pointer("/candidates/0/finishMessage").and_then(Value::as_str).unwrap_or("");
        match reason {
            "FINISH_REASON_UNSPECIFIED" => {}
            "STOP" => self.finish = Some(Finish::Stop),
            "MAX_TOKENS" | "CONTINUATION" => self.finish = Some(Finish::Length),
            "SAFETY"
            | "RECITATION"
            | "BLOCKLIST"
            | "PROHIBITED_CONTENT"
            | "SPII"
            | "LANGUAGE"
            | "IMAGE_SAFETY"
            | "IMAGE_PROHIBITED_CONTENT"
            | "IMAGE_RECITATION" => self.finish = Some(Finish::Refused),
            "MALFORMED_FUNCTION_CALL" | "UNEXPECTED_TOOL_CALL" | "TOO_MANY_TOOL_CALLS" | "MALFORMED_RESPONSE" => self
                .fail(
                    ProviderError::new(
                        ErrorKind::InvalidToolCall,
                        format!("The model wrote a tool call that cannot be read. {detail}").trim(),
                    ),
                    out,
                ),
            "MISSING_THOUGHT_SIGNATURE" => self.fail(
                ProviderError::new(
                    ErrorKind::UnsupportedCapability,
                    "Google wants a thought signature that this conversation does not have.",
                ),
                out,
            ),
            _ => self.finish = Some(Finish::Unknown),
        }
    }

    fn fail(&mut self, error: ProviderError, out: &mut Out) {
        self.closed = true;
        if self.usage != Usage::default() {
            out.push(Ok(ProviderEvent::Usage(self.usage)));
        }
        out.push(Err(error));
    }

    pub fn end(&mut self, out: &mut Out) {
        if self.closed {
            return;
        }
        let Some(finish) = self.finish else {
            return self.fail(
                ProviderError::new(
                    ErrorKind::StreamInterrupted,
                    "The connection closed before the answer was complete.",
                ),
                out,
            );
        };
        self.closed = true;
        if !self.signatures.is_empty() {
            out.push(Ok(ProviderEvent::Continuation(json!({ "signatures": self.signatures }))));
        }
        if self.usage != Usage::default() {
            out.push(Ok(ProviderEvent::Usage(self.usage)));
        }
        let finish =
            if self.calls > 0 && matches!(finish, Finish::Stop | Finish::Unknown) { Finish::ToolCalls } else { finish };
        out.push(Ok(ProviderEvent::Finish(finish)));
    }
}
