//! The door for the user's other programs, in the language most of them speak: OpenAI's Chat Completions.
//! The rules about money hold here as everywhere, and there is no way to switch them off from outside.

use crate::app::{App, held};
use crate::door::bearer;
use crate::events::Lines;
use crate::keys::Key;
use crate::oops::{Oops, kind_name, status_of};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::header::{CONTENT_TYPE, HOST, RETRY_AFTER};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use base64::Engine as _;
use domain::chat::{ChatRequest, Finish, Message, Part, ResponseFormat, Role, ToolCall, ToolChoice, ToolSpec, Usage};
use domain::clock::SECOND;
use domain::cost::PriceVerdict;
use domain::error::{ErrorKind, ProviderError};
use domain::event::RunEvent;
use domain::ids::new_id;
use domain::names::model_name;
use domain::task::{Mode, RunStatus};
use engine::chats::{ConversationInput, Origin};
use engine::gateway::{Answer, Order};
use engine::registry::Which;
use engine::router::Job;
use engine::runs::{Ask, Options};
use engine::shelf::Owner;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

/// Names that stand for a way of working, not for a model.
const VIRTUAL: &str = "orchestrator/";

struct Inside {
    app: Arc<App>,
    /// Other computers may call, under whatever name this one has in their network.
    network: bool,
}

pub fn routes(app: Arc<App>, network: bool) -> Router {
    let inside = Arc::new(Inside { app: app.clone(), network });
    Router::new()
        .route("/v1/models", get(models))
        .route("/v1/models/{*id}", get(model))
        .route("/v1/chat/completions", post(chat))
        .fallback(async || {
            fault(StatusCode::NOT_FOUND, "not_found", "This address has /v1/models and /v1/chat/completions.")
        })
        .with_state(app)
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .layer(from_fn_with_state(inside, guard))
}

/// An error in the shape these programs expect.
fn fault(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    let kind = if status.is_client_error() { "invalid_request_error" } else { "api_error" };
    (status, Json(json!({ "error": { "message": message.into(), "type": kind, "code": code, "param": null } })))
        .into_response()
}

fn refuse(e: &ProviderError, now: i64) -> Response {
    let code = if e.kind == ErrorKind::ContextTooLong { "context_length_exceeded".into() } else { kind_name(e.kind) };
    let mut response = fault(status_of(e.kind), &code, e.message.clone());
    if let Some(at) = e.retry_at {
        let seconds = ((at - now) / SECOND).max(1).to_string();
        if let Ok(value) = HeaderValue::from_str(&seconds) {
            response.headers_mut().insert(RETRY_AFTER, value);
        }
    }
    response
}

async fn guard(State(inside): State<Arc<Inside>>, mut request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host = headers.get(HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    if !inside.network && !matches!(name, "127.0.0.1" | "localhost" | "[::1]") {
        return fault(StatusCode::FORBIDDEN, "forbidden", "This address answers only to programs on this computer.");
    }
    let app = &inside.app;
    let key = match bearer(headers).map(|k| app.keys.find(k)) {
        Some(Ok(Some(key))) => key,
        Some(Err(e)) => return fault(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()),
        _ => {
            return fault(
                StatusCode::UNAUTHORIZED,
                "invalid_api_key",
                "Send a key as \"Authorization: Bearer …\". You make one in the app under Settings > Other programs.",
            );
        }
    };
    if let Err(at) = app.keys.enter(&key.id, app.desk.settings.get().api.requests_per_minute) {
        let e = ProviderError {
            retry_at: Some(at),
            ..ProviderError::not_sent(
                ErrorKind::RateLimited,
                "This key has made too many requests in the last minute. The limit is in the app under Settings > Other programs.",
            )
        };
        return refuse(&e, app.desk.clock.now());
    }
    request.extensions_mut().insert(key);
    next.run(request).await
}

// The list ---------------------------------------------------------------------------------------

fn list(app: &App) -> store::Result<Vec<Value>> {
    let started = app.started_at / 1_000;
    let mut out: Vec<Value> = Mode::ALL
        .iter()
        .map(|m| json!({ "id": format!("{VIRTUAL}{}", m.as_str()), "object": "model", "created": started, "owned_by": "orchestrator" }))
        .collect();
    let views = app.desk.registry.routes(Which::NotPaid)?;
    let real = views.iter().any(|v| !v.route.simulated);
    let mut seen = std::collections::HashSet::new();
    for v in views {
        let r = &v.route;
        let usable = v.verdict_ok() && (!r.simulated || !real);
        let id = format!("{}/{}", r.provider_id, r.upstream_id);
        if usable && seen.insert(id.clone()) {
            out.push(json!({
                "id": id, "object": "model", "created": v.first_seen_at / 1_000, "owned_by": r.provider_id, "name": r.name,
                "context_window": r.caps.context_window, "max_output_tokens": r.caps.max_output, "simulated": r.simulated,
            }));
        }
    }
    Ok(out)
}

async fn models(State(app): State<Arc<App>>) -> Response {
    match list(&app) {
        Ok(data) => Json(json!({ "object": "list", "data": data })).into_response(),
        Err(e) => fault(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()),
    }
}

async fn model(State(app): State<Arc<App>>, axum::extract::Path(id): axum::extract::Path<String>) -> Response {
    match list(&app).map(|l| l.into_iter().find(|m| m["id"] == id.as_str())) {
        Ok(Some(found)) => Json(found).into_response(),
        Ok(None) => {
            fault(StatusCode::NOT_FOUND, "model_not_found", format!("There is no free model \"{id}\" right now."))
        }
        Err(e) => fault(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()),
    }
}

// Reading a request ------------------------------------------------------------------------------

type Read<T> = Result<T, String>;

/// "data:image/png;base64,…" as kind and data. A link is refused: it would make a provider open something in the user's name.
fn data_url(url: &str) -> Read<(String, String)> {
    let inside = url.strip_prefix("data:").and_then(|u| u.split_once(','));
    let Some((kind, data)) = inside.filter(|(kind, _)| kind.ends_with(";base64")) else {
        return Err("Send pictures and files as data (\"data:image/png;base64,…\"), not as a link.".into());
    };
    checked(data)?;
    Ok((kind.trim_end_matches(";base64").to_string(), data.to_string()))
}

fn checked(data: &str) -> Read<()> {
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map(|_| ())
        .map_err(|e| format!("The base64 data of a file is damaged: {e}"))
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

fn request(body: &Value) -> Read<ChatRequest> {
    let mut messages: Vec<Message> =
        body["messages"].as_array().ok_or("\"messages\" is missing.")?.iter().map(message).collect::<Read<_>>()?;
    if messages.is_empty() {
        return Err("\"messages\" is empty.".into());
    }
    // Some protocols want the tool's name next to its result, and only the call before it has that.
    let names: std::collections::HashMap<String, String> =
        messages.iter().flat_map(|m| &m.tool_calls).map(|c| (c.id.clone(), c.name.clone())).collect();
    for m in messages.iter_mut().filter(|m| m.role == Role::Tool) {
        m.tool_name = m.tool_call_id.as_ref().and_then(|id| names.get(id).cloned());
    }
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
        seed: body["seed"].as_i64(),
    })
}

/// What the name of a model means here.
enum Wanted {
    Mode(Mode),
    Routes(Vec<String>),
}

fn wanted(app: &App, name: &str) -> Result<Wanted, Response> {
    if let Some(mode) = name.strip_prefix(VIRTUAL) {
        return mode.parse().map(Wanted::Mode).map_err(|_| {
            let all: Vec<&str> = Mode::ALL.iter().map(|m| m.as_str()).collect();
            fault(
                StatusCode::NOT_FOUND,
                "model_not_found",
                format!("After \"{VIRTUAL}\" comes one of: {}.", all.join(", ")),
            )
        });
    }
    let views = app.desk.registry.routes(Which::All).map_err(|e| Oops::from(e).into_response())?;
    let known = model_name(name).canonical;
    let fits = |v: &&engine::registry::RouteView| {
        let r = &v.route;
        name == r.id || name == r.upstream_id || name == format!("{}/{}", r.provider_id, r.upstream_id)
    };
    let mut found: Vec<_> = views.iter().filter(fits).collect();
    if found.is_empty() {
        // The same model has other names elsewhere.
        found = views.iter().filter(|v| v.route.canonical_id == known).collect();
    }
    if found.is_empty() {
        let text = format!(
            "There is no model \"{name}\". GET /v1/models lists what is there. \"{VIRTUAL}smart\" lets the app choose."
        );
        return Err(fault(StatusCode::NOT_FOUND, "model_not_found", text));
    }
    if found.iter().all(|v| matches!(v.route.price.verdict(), PriceVerdict::Costs(_))) {
        let text = format!("\"{name}\" costs money. This address only uses models that are free.");
        return Err(fault(StatusCode::PAYMENT_REQUIRED, "paid_route_blocked", text));
    }
    Ok(Wanted::Routes(found.iter().map(|v| v.route.id.clone()).collect()))
}

// Answering --------------------------------------------------------------------------------------

/// The same conversation has the same beginning, whoever carries it on.
fn beginning(request: &ChatRequest) -> String {
    let mut text = String::new();
    for m in &request.messages {
        text.push_str(&m.text());
        text.push('\0');
        if m.role == Role::User {
            break;
        }
    }
    tools::hash(text.as_bytes())
}

struct Shape {
    id: String,
    created: i64,
    model: String,
    stream: bool,
    with_usage: bool,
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
fn usage_json(u: &Usage) -> Option<Value> {
    let (input, output) = (u.input_tokens?, u.output_tokens?);
    Some(json!({
        "prompt_tokens": input, "completion_tokens": output, "total_tokens": input + output,
        "prompt_tokens_details": { "cached_tokens": u.cached_tokens }, "completion_tokens_details": { "reasoning_tokens": u.reasoning_tokens },
    }))
}

impl Shape {
    fn chunk(&self, delta: Value, finish: Option<&str>) -> String {
        let body = json!({ "id": self.id, "object": "chat.completion.chunk", "created": self.created, "model": self.model,
            "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }] });
        format!("data: {body}\n\n")
    }
    fn usage(&self, usage: Option<Value>) -> String {
        let body = json!({ "id": self.id, "object": "chat.completion.chunk", "created": self.created, "model": self.model, "choices": [], "usage": usage });
        format!("data: {body}\n\n")
    }
    fn error(&self, code: &str, message: &str) -> String {
        format!(
            "data: {}\n\ndata: [DONE]\n\n",
            json!({ "error": { "message": message, "type": "api_error", "code": code } })
        )
    }
    fn whole(&self, text: &str, calls: &[ToolCall], finish: &str, usage: Option<Value>, routing: Value) -> Response {
        let mut message = json!({ "role": "assistant", "content": if text.is_empty() && !calls.is_empty() { Value::Null } else { text.into() } });
        if !calls.is_empty() {
            message["tool_calls"] = calls.iter().map(call_json).collect();
        }
        let mut body = json!({ "id": self.id, "object": "chat.completion", "created": self.created, "model": self.model,
            "choices": [{ "index": 0, "message": message, "finish_reason": finish }], "routing": routing });
        if let Some(usage) = usage {
            body["usage"] = usage;
        }
        Json(body).into_response()
    }
}

fn call_json(c: &ToolCall) -> Value {
    json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": c.arguments } })
}

fn routing(a: &Answer) -> Value {
    json!({ "provider": a.route.provider_id, "model": a.route.upstream_id, "why": a.why["why"], "attempts": a.attempts, "simulated": a.route.simulated })
}

async fn chat(
    State(app): State<Arc<App>>,
    Extension(key): Extension<Key>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if headers.get(CONTENT_TYPE).is_some_and(|t| !t.to_str().unwrap_or("").contains("json")) {
        return fault(StatusCode::UNSUPPORTED_MEDIA_TYPE, "invalid_request", "Send JSON.");
    }
    let body: Value = match serde_json::from_slice(&body) {
        Ok(body) => body,
        Err(e) => {
            return fault(StatusCode::BAD_REQUEST, "invalid_request", format!("The request is not valid JSON: {e}"));
        }
    };
    let name = body["model"].as_str().unwrap_or("orchestrator/smart").to_string();
    let request = match request(&body) {
        Ok(request) => request,
        Err(why) => return fault(StatusCode::BAD_REQUEST, "invalid_request", why),
    };
    let wanted = match wanted(&app, &name) {
        Ok(wanted) => wanted,
        Err(no) => return no,
    };
    let shape = Shape {
        id: new_id("chatcmpl"),
        created: app.desk.clock.now() / 1_000,
        model: name,
        stream: body["stream"].as_bool().unwrap_or(false),
        with_usage: body["stream_options"]["include_usage"].as_bool().unwrap_or(false),
    };
    match wanted {
        Wanted::Mode(mode @ (Mode::DeepWork | Mode::Consensus)) => run(app, key, request, mode, shape).await,
        // Work in a project needs the app's own tools. A program that brings tools of its own wants to use those.
        Wanted::Mode(mode) if key.scopes.project_id.is_some() && request.tools.is_empty() => {
            run(app, key, request, mode, shape).await
        }
        Wanted::Mode(mode) => plain(app, request, mode, vec![], shape).await,
        Wanted::Routes(only) => plain(app, request, Mode::Smart, only, shape).await,
    }
}

/// One request to one model.
async fn plain(app: Arc<App>, request: ChatRequest, mode: Mode, only: Vec<String>, shape: Shape) -> Response {
    let beginning = beginning(&request);
    let stay = held(&app.habits).get(&beginning).cloned();
    let job = Job { only, stay, ..Job::of(&request, mode) };
    let wait = app.desk.settings.get().routing.max_wait_seconds as i64 * SECOND;
    let order = Order { wait, ..Order::new(request, job, "api") };
    let remember = move |app: &App, a: &Answer| {
        let mut habits = held(&app.habits);
        if habits.len() > 500 {
            habits.clear();
        }
        habits.insert(beginning.clone(), a.route.id.clone());
    };
    if !shape.stream {
        return match app.ask(order).await {
            Ok(a) => {
                remember(&app, &a);
                if let Some(cut) = &a.cut {
                    return refuse(cut, app.desk.clock.now());
                }
                let r = &a.response;
                let mut response = shape.whole(
                    &r.message.text(),
                    &r.message.tool_calls,
                    finish_word(r.finish),
                    usage_json(&r.usage),
                    routing(&a),
                );
                for (name, value) in
                    [("x-route-provider", &a.route.provider_id), ("x-route-model", &a.route.upstream_id)]
                {
                    if let Ok(value) = HeaderValue::from_str(value) {
                        response.headers_mut().insert(HeaderName::from_static(name), value);
                    }
                }
                response
            }
            Err(e) => refuse(&e, app.desk.clock.now()),
        };
    }
    let (out, mut events) = mpsc::unbounded_channel::<RunEvent>();
    let cancel = order.cancel.clone();
    let desk = app.desk.clone();
    let mut work = tokio::spawn(async move {
        desk.gateway
            .ask(order, &move |event| {
                let _ = out.send(event);
            })
            .await
    });
    let leaves = cancel.clone().drop_guard();
    // A refusal before the first word is an ordinary error, with a status other programs understand.
    let mut early = Vec::new();
    while let Some(event) = events.recv().await {
        match event {
            RunEvent::TextDelta { text } => {
                early.push(text);
                break;
            }
            // A long wait looks like a dead connection, so the stream begins and signs of life go out.
            RunEvent::Waiting { .. } | RunEvent::Thinking { .. } => break,
            _ => {}
        }
    }
    if early.is_empty() && events.is_closed() && events.is_empty() {
        match (&mut work).await {
            Ok(Ok(a)) => {
                remember(&app, &a);
                let (lines, response) = Lines::new();
                tokio::spawn(async move { end(&lines, &shape, &a, true).await });
                return response;
            }
            Ok(Err(e)) => return refuse(&e, app.desk.clock.now()),
            Err(e) => return fault(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()),
        }
    }
    let (lines, response) = Lines::new();
    leaves.disarm();
    tokio::spawn(async move {
        lines.send(shape.chunk(json!({ "role": "assistant", "content": "" }), None)).await;
        for text in early {
            lines.send(shape.chunk(json!({ "content": text }), None)).await;
        }
        loop {
            tokio::select! {
                biased;
                _ = lines.closed() => {
                    cancel.cancel();
                    return;
                }
                Some(event) = events.recv() => {
                    if let RunEvent::TextDelta { text } = event {
                        lines.send(shape.chunk(json!({ "content": text }), None)).await;
                    }
                }
                result = &mut work => {
                    while let Ok(event) = events.try_recv() {
                        if let RunEvent::TextDelta { text } = event {
                            lines.send(shape.chunk(json!({ "content": text }), None)).await;
                        }
                    }
                    match result {
                        Ok(Ok(a)) => {
                            remember(&app, &a);
                            end(&lines, &shape, &a, false).await;
                        }
                        Ok(Err(e)) => { lines.send(shape.error(&kind_name(e.kind), &e.message)).await; }
                        Err(e) => { lines.send(shape.error("internal", &e.to_string())).await; }
                    }
                    return;
                }
                _ = tokio::time::sleep(Duration::from_secs(10)) => { lines.alive().await; }
            }
        }
    });
    response
}

/// The last pieces of a stream. Calls of tools go out only here, when they are whole: another route may have begun one and failed.
async fn end(lines: &Lines, shape: &Shape, a: &Answer, whole: bool) {
    let r = &a.response;
    let mut text = String::new();
    if whole {
        text.push_str(&shape.chunk(json!({ "role": "assistant", "content": r.message.text() }), None));
    }
    if let Some(cut) = &a.cut {
        text.push_str(&shape.error(&kind_name(cut.kind), &cut.message));
        lines.send(text).await;
        return;
    }
    for (i, c) in r.message.tool_calls.iter().enumerate() {
        let mut call = call_json(c);
        call["index"] = i.into();
        text.push_str(&shape.chunk(json!({ "tool_calls": [call] }), None));
    }
    text.push_str(&shape.chunk(json!({}), Some(finish_word(r.finish))));
    if shape.with_usage {
        text.push_str(&shape.usage(usage_json(&r.usage)));
    }
    text.push_str("data: [DONE]\n\n");
    lines.send(text).await;
}

/// Work for a team, several opinions, or one agent with tools. It is a run like any other, and can be seen in the app.
async fn run(app: Arc<App>, key: Key, request: ChatRequest, mode: Mode, shape: Shape) -> Response {
    let desk = &app.desk;
    let fail = |e: store::Error| fault(StatusCode::BAD_REQUEST, "invalid_request", e.to_string());
    if !request.tools.is_empty() {
        return fault(
            StatusCode::BAD_REQUEST,
            "unsupported_capability",
            format!(
                "\"{VIRTUAL}{}\" does the work itself and cannot hand calls of your own tools back. Use \"{VIRTUAL}smart\" or \"{VIRTUAL}coding\" for that.",
                mode.as_str()
            ),
        );
    }
    let Some(at) = request.messages.iter().rposition(|m| m.role == Role::User) else {
        return fault(StatusCode::BAD_REQUEST, "invalid_request", "There is no question from the user.");
    };
    let start = || -> store::Result<engine::runs::Run> {
        let input = ConversationInput {
            title: Some(format!("{}: {}", key.name, engine::chats::title_of(&request.messages[at].text()))),
            mode: Some(mode),
            project_id: key.scopes.project_id.clone(),
            // Out of the way of the user's own conversations.
            archived: Some(true),
            ..Default::default()
        };
        let id = desk.chats.create(&input)?.id;
        desk.chats.change(&id, &input)?;
        let mut rules = String::new();
        for m in &request.messages[..at] {
            match m.role {
                Role::System => rules.push_str(&format!("{}\n", m.text())),
                Role::User | Role::Assistant if !m.text().is_empty() => {
                    desk.chats.add(&id, &Message { tool_calls: vec![], ..m.clone() }, &Origin::default())?;
                }
                _ => {}
            }
        }
        let mut files = Vec::new();
        for p in &request.messages[at].parts {
            let (name, mime, data) = match p {
                Part::Text { .. } => continue,
                Part::Image { mime, data } => ("picture", mime, data),
                Part::Audio { mime, data } => ("recording", mime, data),
                Part::File { name, mime, data } => (name.as_str(), mime, data),
            };
            let bytes = base64::engine::general_purpose::STANDARD.decode(data).unwrap_or_default();
            files.push(desk.shelf.add(&Owner::default(), name, mime, &bytes)?.id);
        }
        let mut text = request.messages[at].text();
        if !rules.trim().is_empty() {
            text = format!("{text}\n\nKeep to this:\n{}", rules.trim());
        }
        app.runs.ask(&Ask {
            conversation_id: Some(id),
            project_id: None,
            text,
            files,
            mode: Some(mode),
            options: Options {
                alone: true,
                // A key without a project is for answers.
                no_tools: key.scopes.project_id.is_none(),
                effort: request.reasoning_effort.clone(),
                ..Default::default()
            },
        })
    };
    // Watching starts first, so that nothing the run does is missed.
    let mut watch = desk.hub.watch(None);
    let run = match start() {
        Ok(run) => run,
        Err(e) => return fail(e),
    };
    let (lines, response) = Lines::new();
    let (tell, told) = tokio::sync::oneshot::channel::<Response>();
    let stream = shape.stream;
    tokio::spawn(async move {
        let mut lines = stream.then_some(lines);
        if let Some(l) = &lines {
            l.send(shape.chunk(json!({ "role": "assistant", "content": "" }), None)).await;
        }
        let mut tell = Some(tell);
        loop {
            let gone = async {
                match (&lines, &mut tell) {
                    (Some(l), _) => l.closed().await,
                    (None, Some(t)) => t.closed().await,
                    _ => std::future::pending().await,
                }
            };
            let next = tokio::select! {
                _ = gone => {
                    // Whoever asked has gone. A team may have done a lot by then, so it can still be resumed in the app.
                    let _ = app.runs.stop(&run.id);
                    return;
                }
                next = tokio::time::timeout(Duration::from_secs(10), watch.next.recv()) => next,
            };
            match next {
                Err(_) => {
                    if let Some(l) = &lines {
                        l.alive().await;
                    }
                }
                Ok(Ok(item)) if item.envelope.run_id == run.id && item.envelope.task_id.is_none() => {
                    if let (Some(l), RunEvent::TextDelta { text }) = (&lines, &item.envelope.event) {
                        l.send(shape.chunk(json!({ "content": text }), None)).await;
                    }
                }
                _ => {}
            }
            let Ok(now) = app.runs.get(&run.id) else { return };
            if now.status.is_active() || (!now.status.is_final() && now.status != RunStatus::WaitingForQuota) {
                continue;
            }
            if app.runs.detail(&run.id).is_ok_and(|d| d["at_work"] == true) {
                continue;
            }
            let last = desk_answer(&app, &now.conversation_id.unwrap_or_default(), &run.id);
            let good = matches!(now.status, RunStatus::Completed | RunStatus::PartiallyCompleted);
            let why = now.error.unwrap_or_else(|| {
                "The free allowances are used up. The work goes on in the app when they are back.".into()
            });
            let info = json!({ "run_id": run.id, "status": now.status, "result": now.result });
            match lines.take() {
                Some(l) if good => {
                    let mut text = shape.chunk(json!({}), Some("stop"));
                    if shape.with_usage {
                        text.push_str(&shape.usage(None));
                    }
                    text.push_str("data: [DONE]\n\n");
                    l.send(text).await;
                }
                Some(l) => {
                    l.send(shape.error("run_failed", &why)).await;
                }
                None => {
                    let answer = if good {
                        shape.whole(&last, &[], "stop", None, info)
                    } else {
                        fault(StatusCode::SERVICE_UNAVAILABLE, "run_failed", why)
                    };
                    if let Some(tell) = tell.take() {
                        let _ = tell.send(answer);
                    }
                }
            }
            return;
        }
    });
    if stream {
        return response;
    }
    told.await
        .unwrap_or_else(|_| fault(StatusCode::INTERNAL_SERVER_ERROR, "internal", "The run ended without an answer."))
}

/// The answer as it was written into the conversation.
fn desk_answer(app: &App, conversation: &str, run_id: &str) -> String {
    let all = app.desk.chats.messages(conversation, None, 200).unwrap_or_default();
    let mine = all.iter().rev().find(|m| {
        m.run_id.as_deref() == Some(run_id) && m.message.role == Role::Assistant && !m.message.text().is_empty()
    });
    mine.map(|m| m.message.text()).unwrap_or_default()
}
