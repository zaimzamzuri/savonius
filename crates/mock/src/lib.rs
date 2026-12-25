//! A provider that runs on this computer and speaks the real protocol. The tests use it to act out every kind of trouble,
//! and the app offers it as a practice mode that works without any account. It is not a language model:
//! its answers are written by the rules in `brain.rs`, and the app labels them as practice.

pub mod brain;
pub mod folder;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::Response;
use axum::routing::{get, post};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// One prepared answer.
#[derive(Debug, Clone)]
pub enum Reply {
    Text(String),
    Thinking {
        thought: String,
        text: String,
    },
    /// Tool name and arguments. The arguments are text, so that a test can send broken ones.
    Tools(Vec<(String, String)>),
    /// Exactly this, whatever it is.
    Raw {
        status: u16,
        headers: Vec<(String, String)>,
        body: String,
    },
    /// Starts to answer, then the connection breaks.
    Cut(String),
    /// Says something, starts to use a tool, and then the connection breaks in the middle of its arguments.
    CutCall(String, String, String),
    /// Starts to answer, then says nothing more.
    Hang(String),
    /// Waits before it answers.
    Late(Duration, Box<Reply>),
}

impl Reply {
    pub fn error(status: u16, message: &str) -> Self {
        Self::Raw {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            body: json!({ "error": { "message": message, "code": status } }).to_string(),
        }
    }
    pub fn sse(body: &str) -> Self {
        Self::Raw {
            status: 200,
            headers: vec![("content-type".into(), "text/event-stream".into())],
            body: body.to_string(),
        }
    }
    /// Too many requests, come back in so many seconds.
    pub fn limited(message: &str, seconds: u64) -> Self {
        Self::Raw {
            status: 429,
            headers: vec![
                ("content-type".into(), "application/json".into()),
                ("retry-after".into(), seconds.to_string()),
            ],
            body: json!({ "error": { "message": message, "type": "rate_limit_exceeded" } }).to_string(),
        }
    }
}

/// A request as it arrived.
#[derive(Debug, Clone)]
pub struct Seen {
    pub path: String,
    pub key: Option<String>,
    pub headers: HeaderMap,
    pub body: Value,
}

impl Seen {
    pub fn model(&self) -> &str {
        self.body["model"].as_str().unwrap_or("")
    }
}

/// Chooses an answer by what is asked, for tests in which several agents ask at the same time.
pub type Think = Box<dyn FnMut(&Value) -> Option<Reply> + Send>;

#[derive(Default)]
pub struct Stage {
    /// Prepared answers by model. "" is for any model. When a list is empty the practice brain answers.
    pub script: HashMap<String, VecDeque<Reply>>,
    /// Asked when no answer is prepared.
    pub think: Option<Think>,
    pub seen: Vec<Seen>,
    /// How many more answers a model gives before it says that its allowance is used up.
    pub left: HashMap<String, u32>,
    /// Headers added to every good answer.
    pub headers: Vec<(String, String)>,
    pub cost: Option<f64>,
    pub models: Option<Value>,
    pub account: Option<Value>,
    /// What else can be read, by its path, for providers that keep their lists elsewhere.
    pub pages: HashMap<String, Value>,
    pub running: usize,
    pub most_running: usize,
}

#[derive(Clone)]
struct Shared {
    stage: Arc<Mutex<Stage>>,
    pace: Duration,
}

pub struct Mock {
    pub addr: SocketAddr,
    stage: Arc<Mutex<Stage>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Mock {
    /// `pace` is the pause between two pieces of an answer.
    pub async fn start(pace: Duration) -> io::Result<Self> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let addr = listener.local_addr()?;
        let stage = Arc::new(Mutex::new(Stage::default()));
        let shared = Shared { stage: stage.clone(), pace };
        let app = Router::new()
            .route("/v1/models", get(models))
            .route("/v1/key", get(account))
            .route("/v1/chat/completions", post(chat))
            .route("/v1/messages", post(anthropic))
            .route("/v1/models/{call}", post(gemini))
            .fallback(elsewhere)
            .with_state(shared);
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok(Self { addr, stage, task })
    }

    pub fn base_url(&self) -> String {
        format!("http://{}/v1", self.addr)
    }
    pub fn stage(&self) -> MutexGuard<'_, Stage> {
        self.stage.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn will(&self, model: &str, replies: impl IntoIterator<Item = Reply>) {
        self.stage().script.entry(model.to_string()).or_default().extend(replies);
    }
    pub fn thinks(&self, think: impl FnMut(&Value) -> Option<Reply> + Send + 'static) {
        self.stage().think = Some(Box::new(think));
    }
    pub fn seen(&self) -> Vec<Seen> {
        self.stage().seen.clone()
    }
    pub fn calls_to(&self, model: &str) -> usize {
        self.stage().seen.iter().filter(|s| s.model() == model).count()
    }
}

fn key_of(headers: &HeaderMap) -> Option<String> {
    let bearer = headers.get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
    let named = ["x-goog-api-key", "x-api-key"].iter().find_map(|name| headers.get(*name)?.to_str().ok());
    bearer.or(named).map(str::to_string)
}

fn reply(status: u16, headers: &[(String, String)], body: Body) -> Response {
    let mut out = Response::new(body);
    *out.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    for (name, value) in headers {
        if let (Ok(name), Ok(value)) = (HeaderName::try_from(name.as_str()), HeaderValue::from_str(value)) {
            out.headers_mut().insert(name, value);
        }
    }
    out
}

fn json_reply(status: u16, value: &Value) -> Response {
    reply(status, &[("content-type".into(), "application/json".into())], Body::from(value.to_string()))
}

async fn models(State(s): State<Shared>, headers: HeaderMap) -> Response {
    if key_of(&headers).is_some_and(|k| k == "bad") {
        return json_reply(401, &json!({ "error": { "message": "Invalid API key", "code": 401 } }));
    }
    let stage = s.stage.lock().unwrap_or_else(|e| e.into_inner());
    let list = stage.models.clone().or_else(|| stage.pages.get("/v1/models").cloned());
    json_reply(200, &list.unwrap_or_else(brain::models))
}

async fn account(State(s): State<Shared>, headers: HeaderMap) -> Response {
    if key_of(&headers).is_none_or(|k| k == "bad") {
        return json_reply(401, &json!({ "error": { "message": "Invalid API key", "code": 401 } }));
    }
    let state = s.stage.lock().unwrap_or_else(|e| e.into_inner()).account.clone();
    json_reply(200, &state.unwrap_or_else(|| json!({ "data": { "plan": "practice" } })))
}

/// The same under other paths, as every provider has its own.
async fn elsewhere(state: State<Shared>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let path = uri.path();
    if method == Method::POST && path.ends_with("/chat/completions") {
        return chat(state, headers, body).await;
    }
    if method == Method::POST
        && let Some((_, call)) = path.rsplit_once("/models/")
    {
        return gemini(state, Path(call.to_string()), headers, body).await;
    }
    let page = state.0.stage.lock().unwrap_or_else(|e| e.into_inner()).pages.get(path).cloned();
    match page {
        Some(page) if method == Method::GET => json_reply(200, &page),
        _ => json_reply(404, &json!({ "error": { "message": "There is nothing here.", "code": 404 } })),
    }
}

/// Counts how many answers are being written at the same time, also when the reader walks away.
struct Running(Arc<Mutex<Stage>>);

impl Running {
    fn new(stage: &Arc<Mutex<Stage>>) -> Self {
        let mut s = stage.lock().unwrap_or_else(|e| e.into_inner());
        s.running += 1;
        s.most_running = s.most_running.max(s.running);
        drop(s);
        Self(stage.clone())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).running -= 1;
    }
}

/// Decides what to answer, before anything is sent.
fn choose(s: &Shared, path: &str, headers: &HeaderMap, body: &Value, model: &str) -> Result<Reply, Response> {
    let mut stage = s.stage.lock().unwrap_or_else(|e| e.into_inner());
    let mut seen_body = body.clone();
    seen_body["model"] = model.into();
    let key = key_of(headers);
    stage.seen.push(Seen { path: path.to_string(), key: key.clone(), headers: headers.clone(), body: seen_body });
    if key.is_some_and(|k| k == "bad") {
        return Err(json_reply(401, &json!({ "error": { "message": "Invalid API key: bad", "code": 401 } })));
    }
    if let Some(left) = stage.left.get_mut(model) {
        if *left == 0 {
            return Err(json_reply(
                429,
                &json!({ "error": { "message": "Rate limit exceeded: free requests per day", "code": 429 } }),
            ));
        }
        *left -= 1;
    }
    for name in [model, ""] {
        if let Some(next) = stage.script.get_mut(name).and_then(VecDeque::pop_front) {
            return Ok(next);
        }
    }
    let thought = stage.think.as_mut().and_then(|think| think(body));
    Ok(thought.unwrap_or_else(|| brain::answer(body)))
}

/// Cuts text into pieces of a few words, as a model would send it.
fn pieces(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut piece = String::new();
    for word in text.split_inclusive([' ', '\n']) {
        piece.push_str(word);
        if piece.len() >= 12 {
            out.push(std::mem::take(&mut piece));
        }
    }
    if !piece.is_empty() {
        out.push(piece);
    }
    out
}

enum Step {
    Send(String),
    Break,
    Silence,
}

fn stream(s: &Shared, more: &[(String, String)], steps: Vec<Step>) -> Response {
    let running = Running::new(&s.stage);
    let pace = s.pace;
    let body = futures_util::stream::unfold(
        (steps.into_iter(), running, true),
        move |(mut steps, running, first)| async move {
            let step = steps.next()?;
            if !first && !pace.is_zero() {
                tokio::time::sleep(pace).await;
            }
            let item = match step {
                Step::Send(text) => Ok(Bytes::from(text)),
                Step::Break => {
                    // Let what was already written reach the reader first.
                    tokio::time::sleep(Duration::from_millis(30)).await;
                    Err(io::Error::other("cut"))
                }
                Step::Silence => {
                    tokio::time::sleep(Duration::from_secs(3600)).await;
                    return None;
                }
            };
            Some((item, (steps, running, false)))
        },
    );
    let mut headers = vec![("content-type".to_string(), "text/event-stream".to_string())];
    headers.extend_from_slice(more);
    reply(200, &headers, Body::from_stream(body))
}

/// About four letters a token, which is close enough for a practice bill.
fn tokens(text: &str) -> u64 {
    (text.chars().count() as u64).div_ceil(4)
}

async fn chat(State(s): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let Ok(body) = serde_json::from_slice::<Value>(&body) else {
        return json_reply(400, &json!({ "error": { "message": "The request is not JSON.", "code": 400 } }));
    };
    let model = body["model"].as_str().unwrap_or("").to_string();
    let mut answer = match choose(&s, "/v1/chat/completions", &headers, &body, &model) {
        Ok(answer) => answer,
        Err(refusal) => return refusal,
    };
    while let Reply::Late(wait, next) = answer {
        tokio::time::sleep(wait).await;
        answer = *next;
    }
    let (more, cost) = {
        let stage = s.stage.lock().unwrap_or_else(|e| e.into_inner());
        (stage.headers.clone(), stage.cost)
    };
    let id = "practice-1";
    let line = |delta: Value, finish: Option<&str>| {
        Step::Send(format!(
            "data: {}\n\n",
            json!({ "id": id, "object": "chat.completion.chunk", "model": model, "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }] })
        ))
    };
    // Real ones count the tools as well.
    let prompt = tokens(&body["messages"].to_string()) + body.get("tools").map_or(0, |t| tokens(&t.to_string()));
    let usage = |output: u64, thinking: u64| {
        let mut usage = json!({ "prompt_tokens": prompt, "completion_tokens": output + thinking, "total_tokens": prompt + output + thinking,
            "completion_tokens_details": { "reasoning_tokens": thinking } });
        if let Some(cost) = cost {
            usage["cost"] = cost.into();
        }
        Step::Send(format!("data: {}\n\n", json!({ "id": id, "model": model, "choices": [], "usage": usage })))
    };
    let done = || Step::Send("data: [DONE]\n\n".into());
    let mut steps = vec![Step::Send(": hello\n\n".into()), line(json!({ "role": "assistant", "content": "" }), None)];
    match answer {
        Reply::Raw { status, headers, body } => {
            let mut all = more;
            all.extend(headers);
            return reply(status, &all, Body::from(body));
        }
        Reply::Late(..) => {}
        Reply::Text(text) => {
            steps.extend(pieces(&text).iter().map(|p| line(json!({ "content": p }), None)));
            steps.extend([line(json!({}), Some("stop")), usage(tokens(&text), 0), done()]);
        }
        Reply::Thinking { thought, text } => {
            steps.extend(pieces(&thought).iter().map(|p| line(json!({ "reasoning_content": p }), None)));
            steps.extend(pieces(&text).iter().map(|p| line(json!({ "content": p }), None)));
            steps.extend([line(json!({}), Some("stop")), usage(tokens(&text), tokens(&thought)), done()]);
        }
        Reply::Tools(calls) => {
            let mut size = 0;
            for (index, (name, arguments)) in calls.iter().enumerate() {
                let id = format!("call_{}_{index}", s.stage.lock().unwrap_or_else(|e| e.into_inner()).seen.len());
                steps.push(line(json!({ "tool_calls": [{ "index": index, "id": id, "type": "function", "function": { "name": name, "arguments": "" } }] }), None));
                let letters: Vec<char> = arguments.chars().collect();
                for piece in letters.chunks(9) {
                    let piece: String = piece.iter().collect();
                    steps.push(line(
                        json!({ "tool_calls": [{ "index": index, "function": { "arguments": piece } }] }),
                        None,
                    ));
                }
                size += tokens(arguments) + 8;
            }
            steps.extend([line(json!({}), Some("tool_calls")), usage(size, 0), done()]);
        }
        Reply::Cut(text) => {
            steps.extend(pieces(&text).iter().map(|p| line(json!({ "content": p }), None)));
            steps.push(Step::Break);
        }
        Reply::CutCall(text, name, arguments) => {
            steps.extend(pieces(&text).iter().map(|p| line(json!({ "content": p }), None)));
            let half: String = arguments.chars().take(arguments.chars().count() / 2).collect();
            let call = json!({ "index": 0, "id": "call_half", "type": "function", "function": { "name": name, "arguments": half } });
            steps.push(line(json!({ "tool_calls": [call] }), None));
            steps.push(Step::Break);
        }
        Reply::Hang(text) => {
            steps.extend(pieces(&text).iter().map(|p| line(json!({ "content": p }), None)));
            steps.push(Step::Silence);
        }
    }
    stream(&s, &more, steps)
}

/// Anthropic's protocol, as far as the tests need it: prepared raw answers, and text or tool calls in its own words.
async fn anthropic(State(s): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let body = serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null);
    let model = body["model"].as_str().unwrap_or("").to_string();
    let answer = match choose(&s, "/v1/messages", &headers, &body, &model) {
        Ok(answer) => answer,
        Err(refusal) => return refusal,
    };
    let say = |v: Value| Step::Send(format!("event: {}\ndata: {v}\n\n", v["type"].as_str().unwrap_or("message")));
    let input = tokens(&body["messages"].to_string());
    let message = json!({ "id": "msg_practice", "type": "message", "role": "assistant", "model": model, "content": [],
        "stop_reason": null, "stop_sequence": null, "usage": { "input_tokens": input, "output_tokens": 1 } });
    let mut steps = vec![say(json!({ "type": "message_start", "message": message }))];
    let mut block = |at: usize, block: Value, deltas: Vec<Value>| {
        steps.push(say(json!({ "type": "content_block_start", "index": at, "content_block": block })));
        for delta in deltas {
            steps.push(say(json!({ "type": "content_block_delta", "index": at, "delta": delta })));
        }
        steps.push(say(json!({ "type": "content_block_stop", "index": at })));
    };
    let (size, reason) = match answer {
        Reply::Raw { status, headers, body } => return reply(status, &headers, Body::from(body)),
        Reply::Text(text) => {
            let deltas = pieces(&text).into_iter().map(|p| json!({ "type": "text_delta", "text": p })).collect();
            block(0, json!({ "type": "text", "text": "" }), deltas);
            (tokens(&text), "end_turn")
        }
        Reply::Tools(calls) => {
            let mut size = 0;
            for (at, (name, arguments)) in calls.iter().enumerate() {
                let start = json!({ "type": "tool_use", "id": format!("toolu_{at}"), "name": name, "input": {} });
                block(at, start, vec![json!({ "type": "input_json_delta", "partial_json": arguments })]);
                size += tokens(arguments) + 8;
            }
            (size, "tool_use")
        }
        _ => {
            return json_reply(
                500,
                &json!({ "type": "error", "error": { "type": "api_error", "message": "No prepared answer." } }),
            );
        }
    };
    steps.push(say(json!({ "type": "message_delta", "delta": { "stop_reason": reason, "stop_sequence": null }, "usage": { "output_tokens": size } })));
    steps.push(say(json!({ "type": "message_stop" })));
    stream(&s, &[], steps)
}

/// Google's protocol, only as far as the tests need it: prepared raw answers.
async fn gemini(State(s): State<Shared>, Path(call): Path<String>, headers: HeaderMap, body: Bytes) -> Response {
    let body = serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null);
    let model = call.split(':').next().unwrap_or("").to_string();
    match choose(&s, &format!("/v1/models/{call}"), &headers, &body, &model) {
        Ok(Reply::Raw { status, headers, body }) => reply(status, &headers, Body::from(body)),
        Ok(_) => json_reply(500, &json!({ "error": { "message": "No prepared answer.", "code": 500 } })),
        Err(refusal) => refusal,
    }
}
