//! The door for the user's other programs, in the two formats most of them speak: OpenAI's Chat Completions and
//! Anthropic's Messages. The rules about money hold here as everywhere, and there is no way to switch them off from outside.

mod anthropic;
mod openai;

use crate::app::{App, held};
use crate::door::bearer;
use crate::events::{ALIVE, Lines};
use crate::keys::{Format, Key};
use crate::oops::{kind_name, status_of};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::header::{CONTENT_TYPE, HOST, RETRY_AFTER};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use base64::Engine as _;
use domain::chat::{ChatRequest, Finish, Message, Part, Role, ToolCall, Usage};
use domain::clock::SECOND;
use domain::cost::PriceVerdict;
use domain::error::{ErrorKind, ProviderError};
use domain::event::RunEvent;
use domain::ids::new_id;
use domain::names::model_name;
use domain::task::{Mode, RunStatus};
use domain::tokens::estimate_request;
use engine::chats::{ConversationInput, Origin};
use engine::gateway::{Answer, Order};
use engine::hub::{Item, Listener};
use engine::projects::Project;
use engine::registry::Which;
use engine::router::Job;
use engine::runs::{Ask, Options};
use engine::shelf::Owner;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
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
        .route("/v1/messages", post(messages))
        .route("/v1/messages/count_tokens", post(count))
        .fallback(async |request: Request| {
            let what = "This address has /v1/models, /v1/chat/completions and /v1/messages.";
            Format::of(&request).fault(StatusCode::NOT_FOUND, "not_found", what)
        })
        .with_state(app)
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .layer(from_fn_with_state(inside, guard))
}

impl Format {
    /// The format a program expects, also for its errors.
    fn of(request: &Request) -> Self {
        let anthropic =
            request.uri().path().starts_with("/v1/messages") || request.headers().contains_key("anthropic-version");
        if anthropic { Self::Anthropic } else { Self::OpenAi }
    }

    fn fault(self, status: StatusCode, code: &str, message: impl Into<String>) -> Response {
        let message = message.into();
        let body = match self {
            Self::OpenAi => openai::fault(status, code, &message),
            Self::Anthropic => anthropic::fault(status, &message),
        };
        (status, Json(body)).into_response()
    }

    fn refuse(self, e: &ProviderError, now: i64) -> Response {
        let long = e.kind == ErrorKind::ContextTooLong;
        let code = if long { "context_length_exceeded".into() } else { kind_name(e.kind) };
        // Programs look for these words to know that they have to shorten the conversation.
        let start = if long && self == Self::Anthropic { "prompt is too long: " } else { "" };
        let mut response = self.fault(status_of(e.kind), &code, format!("{start}{}", e.message));
        if let Some(at) = e.retry_at {
            let seconds = ((at - now) / SECOND).max(1).to_string();
            if let Ok(value) = HeaderValue::from_str(&seconds) {
                response.headers_mut().insert(RETRY_AFTER, value);
            }
        }
        response
    }

    fn broken(self, e: impl ToString) -> Response {
        self.fault(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
    }
}

async fn guard(State(inside): State<Arc<Inside>>, mut request: Request, next: Next) -> Response {
    let format = Format::of(&request);
    let headers = request.headers();
    let host = headers.get(HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    if !inside.network && !matches!(name, "127.0.0.1" | "localhost" | "[::1]") {
        let why = "This address answers only to programs on this computer.";
        return format.fault(StatusCode::FORBIDDEN, "forbidden", why);
    }
    let app = &inside.app;
    let mut key = None;
    for secret in [bearer(headers), headers.get("x-api-key").and_then(|v| v.to_str().ok())].into_iter().flatten() {
        match app.keys.find(secret.trim()) {
            Ok(Some(found)) => {
                key = Some(found);
                break;
            }
            Ok(None) => {}
            Err(e) => return format.broken(e),
        }
    }
    let Some(key) = key else {
        return format.fault(
            StatusCode::UNAUTHORIZED,
            "invalid_api_key",
            "Send a key as \"Authorization: Bearer …\" or \"x-api-key: …\". You make one in the app under Settings > Other programs.",
        );
    };
    if let Err(at) = app.keys.enter(&key.id, app.desk.settings.get().api.requests_per_minute) {
        let e = ProviderError {
            retry_at: Some(at),
            ..ProviderError::not_sent(
                ErrorKind::RateLimited,
                "This key has made too many requests in the last minute. The limit is in the app under Settings > Other programs.",
            )
        };
        return format.refuse(&e, app.desk.clock.now());
    }
    request.extensions_mut().insert(key);
    request.extensions_mut().insert(format);
    next.run(request).await
}

// The list ---------------------------------------------------------------------------------------

/// A model as the lists of both formats show it.
struct Entry {
    id: String,
    name: String,
    owner: String,
    since: i64,
    context: Option<u32>,
    output: Option<u32>,
    simulated: Option<bool>,
}

fn list(app: &App, key: &Key) -> store::Result<Vec<Entry>> {
    let plain = |id: String, name: String| Entry {
        id,
        name,
        owner: "orchestrator".into(),
        since: app.started_at,
        context: None,
        output: None,
        simulated: None,
    };
    let way = |m: &Mode| plain(format!("{VIRTUAL}{}", m.as_str()), format!("Automatic ({})", m.as_str()));
    let mut out: Vec<Entry> = Mode::ALL.iter().map(way).collect();
    let views = app.desk.registry.routes(Which::NotPaid)?;
    let real = views.iter().any(|v| !v.route.simulated);
    let mut seen = HashSet::new();
    for v in views {
        let r = &v.route;
        let usable = v.verdict_ok() && (!r.simulated || !real);
        let id = format!("{}/{}", r.provider_id, r.upstream_id);
        if usable && seen.insert(id.clone()) {
            out.push(Entry {
                id,
                name: r.name.clone(),
                owner: r.provider_id.clone(),
                since: v.first_seen_at,
                context: r.caps.context_window,
                output: r.caps.max_output,
                simulated: Some(r.simulated),
            });
        }
    }
    // A key with a model of its own has only that one. It is named even while it cannot answer.
    if let Some(only) = &key.scopes.model {
        let found = out.into_iter().find(|e| e.id == *only);
        return Ok(vec![found.unwrap_or_else(|| plain(only.clone(), only.clone()))]);
    }
    Ok(out)
}

async fn models(
    State(app): State<Arc<App>>,
    Extension(key): Extension<Key>,
    Extension(format): Extension<Format>,
) -> Response {
    match list(&app, &key) {
        Ok(all) => Json(match format {
            Format::OpenAi => json!({ "object": "list", "data": all.iter().map(openai::entry).collect::<Vec<_>>() }),
            Format::Anthropic => anthropic::list(&all),
        })
        .into_response(),
        Err(e) => format.broken(e),
    }
}

async fn model(
    State(app): State<Arc<App>>,
    Extension(key): Extension<Key>,
    Extension(format): Extension<Format>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    // Whatever name a program asks for, a key with a model of its own answers with that.
    match list(&app, &key).map(|l| l.into_iter().find(|e| e.id == id || key.scopes.model.is_some())) {
        Ok(Some(found)) => Json(match format {
            Format::OpenAi => openai::entry(&found),
            Format::Anthropic => anthropic::entry(&found),
        })
        .into_response(),
        Ok(None) => {
            let why = format!("There is no free model \"{id}\" right now.");
            format.fault(StatusCode::NOT_FOUND, "model_not_found", why)
        }
        Err(e) => format.broken(e),
    }
}

// Reading a request ------------------------------------------------------------------------------

type Read<T> = Result<T, String>;

fn checked(data: &str) -> Read<()> {
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map(|_| ())
        .map_err(|e| format!("The base64 data of a file is damaged: {e}"))
}

/// The question, whichever format it came in.
fn read(format: Format, headers: &HeaderMap, body: &[u8]) -> Result<(Value, ChatRequest), Response> {
    let bad = |why: String| format.fault(StatusCode::BAD_REQUEST, "invalid_request", why);
    if headers.get(CONTENT_TYPE).is_some_and(|t| !t.to_str().unwrap_or("").contains("json")) {
        return Err(format.fault(StatusCode::UNSUPPORTED_MEDIA_TYPE, "invalid_request", "Send JSON."));
    }
    let body: Value = serde_json::from_slice(body).map_err(|e| bad(format!("The request is not valid JSON: {e}")))?;
    let mut request = match format {
        Format::OpenAi => openai::request(&body),
        Format::Anthropic => anthropic::request(&body),
    }
    .map_err(bad)?;
    if request.messages.is_empty() {
        return Err(bad("\"messages\" is empty.".into()));
    }
    // Some protocols want the tool's name next to its result, and only the call before it has that.
    let names: HashMap<String, String> =
        request.messages.iter().flat_map(|m| &m.tool_calls).map(|c| (c.id.clone(), c.name.clone())).collect();
    for m in request.messages.iter_mut().filter(|m| m.role == Role::Tool) {
        m.tool_name = m.tool_call_id.as_ref().and_then(|id| names.get(id).cloned());
    }
    Ok((body, request))
}

/// What the name of a model means here.
enum Wanted {
    Mode(Mode),
    Routes(Vec<String>),
}

struct No {
    status: StatusCode,
    code: &'static str,
    message: String,
}

fn wanted(app: &App, name: &str) -> Result<Wanted, No> {
    let missing = |message: String| No { status: StatusCode::NOT_FOUND, code: "model_not_found", message };
    if let Some(mode) = name.strip_prefix(VIRTUAL) {
        return mode.parse().map(Wanted::Mode).map_err(|_| {
            let all: Vec<&str> = Mode::ALL.iter().map(|m| m.as_str()).collect();
            missing(format!("After \"{VIRTUAL}\" comes one of: {}.", all.join(", ")))
        });
    }
    let views = app.desk.registry.routes(Which::All).map_err(|e| No {
        status: StatusCode::INTERNAL_SERVER_ERROR,
        code: "internal",
        message: e.to_string(),
    })?;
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
        return Err(missing(format!(
            "There is no model \"{name}\". GET /v1/models lists what is there. \"{VIRTUAL}smart\" lets the app choose."
        )));
    }
    if found.iter().all(|v| matches!(v.route.price.verdict(), PriceVerdict::Costs(_))) {
        return Err(No {
            status: StatusCode::PAYMENT_REQUIRED,
            code: "paid_route_blocked",
            message: format!("\"{name}\" costs money. This address only uses models that are free."),
        });
    }
    Ok(Wanted::Routes(found.iter().map(|v| v.route.id.clone()).collect()))
}

/// Whether a key can be given this model.
pub fn check_model(app: &App, name: &str) -> Result<(), String> {
    wanted(app, name).map(|_| ()).map_err(|no| no.message)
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

/// One answer on its way out, in the format it was asked for.
struct Reply {
    format: Format,
    id: String,
    created: i64,
    model: String,
    stream: bool,
    /// OpenAI's format tells the count of a stream only to those who want it.
    with_usage: bool,
    /// Our own count of the question.
    asked: u32,
    /// Anthropic's format numbers the blocks of an answer: which one it is at, and whether that is open.
    block: usize,
    open: bool,
}

impl Reply {
    fn begin(&self) -> String {
        match self.format {
            Format::OpenAi => openai::begin(self),
            Format::Anthropic => anthropic::begin(self),
        }
    }
    fn text(&mut self, text: &str) -> String {
        match self.format {
            Format::OpenAi => openai::text(self, text),
            Format::Anthropic => anthropic::text(self, text),
        }
    }
    fn alive(&self) -> String {
        match self.format {
            Format::OpenAi => ALIVE.into(),
            Format::Anthropic => anthropic::alive(),
        }
    }
    fn error(&self, status: StatusCode, code: &str, message: &str) -> String {
        match self.format {
            Format::OpenAi => openai::error(code, message),
            Format::Anthropic => anthropic::error(status, message),
        }
    }
    fn end(&mut self, text: &str, calls: &[ToolCall], finish: Finish, usage: &Usage) -> String {
        match self.format {
            Format::OpenAi => openai::end(self, calls, finish, usage),
            Format::Anthropic => anthropic::end(self, text, calls, finish, usage),
        }
    }
    fn whole(&self, text: &str, calls: &[ToolCall], finish: Finish, usage: &Usage, routing: Value) -> Response {
        let mut body = match self.format {
            Format::OpenAi => openai::whole(self, text, calls, finish, usage),
            Format::Anthropic => anthropic::whole(self, text, calls, finish, usage),
        };
        body["routing"] = routing;
        Json(body).into_response()
    }

    /// The last pieces of a stream. Calls of tools go out only here, when they are whole: another route may have begun
    /// one and failed. `all`: nothing was sent before.
    fn last(&mut self, a: &Answer, all: bool) -> String {
        let r = &a.response;
        let text = r.message.text();
        let mut out = String::new();
        if all {
            out.push_str(&self.begin());
            if !text.is_empty() {
                out.push_str(&self.text(&text));
            }
        }
        out.push_str(&match &a.cut {
            Some(cut) => self.error(status_of(cut.kind), &kind_name(cut.kind), &cut.message),
            None => self.end(&text, &r.message.tool_calls, r.finish, &r.usage),
        });
        out
    }

    #[cfg(test)]
    fn test() -> Self {
        Self {
            format: Format::Anthropic,
            id: "msg_1".into(),
            created: 0,
            model: "x".into(),
            stream: true,
            with_usage: false,
            asked: 5,
            block: 0,
            open: false,
        }
    }
}

fn routing(a: &Answer) -> Value {
    json!({ "provider": a.route.provider_id, "model": a.route.upstream_id, "why": a.why["why"], "attempts": a.attempts, "simulated": a.route.simulated })
}

async fn chat(State(app): State<Arc<App>>, key: Extension<Key>, headers: HeaderMap, body: Bytes) -> Response {
    ask(app, key.0, Format::OpenAi, &headers, &body).await
}

async fn messages(State(app): State<Arc<App>>, key: Extension<Key>, headers: HeaderMap, body: Bytes) -> Response {
    ask(app, key.0, Format::Anthropic, &headers, &body).await
}

/// How long a question is, by our own careful guess. No model is asked for it.
async fn count(headers: HeaderMap, body: Bytes) -> Response {
    match read(Format::Anthropic, &headers, &body) {
        Ok((_, request)) => Json(json!({ "input_tokens": estimate_request(&request) })).into_response(),
        Err(no) => no,
    }
}

async fn ask(app: Arc<App>, key: Key, format: Format, headers: &HeaderMap, body: &[u8]) -> Response {
    let (body, request) = match read(format, headers, body) {
        Ok(both) => both,
        Err(no) => return no,
    };
    // The model that was chosen for the key counts, whatever the program calls the one it wants.
    let named = body["model"].as_str().filter(|n| !n.is_empty());
    let name = key.scopes.model.as_deref().or(named).unwrap_or("orchestrator/smart").to_string();
    let wanted = match wanted(&app, &name) {
        Ok(wanted) => wanted,
        Err(no) => {
            let more = match &key.scopes.model {
                Some(_) => {
                    " It was chosen for this key in the app under Settings > Other programs. Choose another one there."
                }
                None => "",
            };
            return format.fault(no.status, no.code, format!("{}{more}", no.message));
        }
    };
    let reply = Reply {
        format,
        id: match format {
            Format::OpenAi => new_id("chatcmpl"),
            Format::Anthropic => new_id("msg"),
        },
        created: app.desk.clock.now() / 1_000,
        model: name,
        stream: body["stream"].as_bool().unwrap_or(false),
        with_usage: body["stream_options"]["include_usage"].as_bool().unwrap_or(false),
        asked: estimate_request(&request),
        block: 0,
        open: false,
    };
    // Also when a program brings its own tools or names the model, its questions are about the project of its key.
    let project = match key.scopes.project_id.as_deref().map(|p| app.desk.projects.get(p)).transpose() {
        Ok(project) => project,
        Err(e) => {
            let why = format!("{e} Choose another one for this key in the app under Settings > Other programs.");
            return format.fault(StatusCode::BAD_REQUEST, "invalid_request", why);
        }
    };
    match wanted {
        Wanted::Mode(mode @ (Mode::DeepWork | Mode::Consensus)) => run(app, key, request, mode, reply).await,
        // Work in a project needs the app's own tools. A program that brings tools of its own wants to use those.
        Wanted::Mode(mode) if key.scopes.project_id.is_some() && request.tools.is_empty() => {
            run(app, key, request, mode, reply).await
        }
        Wanted::Mode(mode) => plain(app, project, request, mode, vec![], reply).await,
        Wanted::Routes(only) => plain(app, project, request, Mode::Smart, only, reply).await,
    }
}

/// One request to one model.
async fn plain(
    app: Arc<App>,
    project: Option<Project>,
    request: ChatRequest,
    mode: Mode,
    only: Vec<String>,
    mut reply: Reply,
) -> Response {
    let format = reply.format;
    let beginning = beginning(&request);
    let stay = held(&app.habits).get(&beginning).cloned();
    let mut job = Job { only, stay, ..Job::of(&request, mode) };
    if let Some(p) = project {
        (job.sensitivity, job.prefer, job.avoid) = (p.sensitivity, p.settings.prefer, p.settings.avoid);
    }
    let wait = app.desk.settings.get().routing.max_wait_seconds as i64 * SECOND;
    let order = Order { wait, ..Order::new(request, job, "api") };
    let remember = move |app: &App, a: &Answer| {
        let mut habits = held(&app.habits);
        if habits.len() > 500 {
            habits.clear();
        }
        habits.insert(beginning.clone(), a.route.id.clone());
    };
    if !reply.stream {
        return match app.ask(order).await {
            Ok(a) => {
                remember(&app, &a);
                if let Some(cut) = &a.cut {
                    return format.refuse(cut, app.desk.clock.now());
                }
                let r = &a.response;
                let mut response =
                    reply.whole(&r.message.text(), &r.message.tool_calls, r.finish, &r.usage, routing(&a));
                for (name, value) in
                    [("x-route-provider", &a.route.provider_id), ("x-route-model", &a.route.upstream_id)]
                {
                    if let Ok(value) = HeaderValue::from_str(value) {
                        response.headers_mut().insert(HeaderName::from_static(name), value);
                    }
                }
                response
            }
            Err(e) => format.refuse(&e, app.desk.clock.now()),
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
            RunEvent::Waiting { .. } | RunEvent::Loading { .. } | RunEvent::Thinking { .. } => break,
            _ => {}
        }
    }
    if early.is_empty() && events.is_closed() && events.is_empty() {
        match (&mut work).await {
            Ok(Ok(a)) => {
                remember(&app, &a);
                let (lines, response) = Lines::new();
                lines.send(reply.last(&a, true)).await;
                return response;
            }
            Ok(Err(e)) => return format.refuse(&e, app.desk.clock.now()),
            Err(e) => return format.broken(e),
        }
    }
    let (lines, response) = Lines::new();
    leaves.disarm();
    tokio::spawn(async move {
        lines.send(reply.begin()).await;
        for text in early {
            lines.send(reply.text(&text)).await;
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
                        lines.send(reply.text(&text)).await;
                    }
                }
                result = &mut work => {
                    while let Ok(event) = events.try_recv() {
                        if let RunEvent::TextDelta { text } = event {
                            lines.send(reply.text(&text)).await;
                        }
                    }
                    let last = match result {
                        Ok(Ok(a)) => {
                            remember(&app, &a);
                            reply.last(&a, false)
                        }
                        Ok(Err(e)) => reply.error(status_of(e.kind), &kind_name(e.kind), &e.message),
                        Err(e) => reply.error(StatusCode::INTERNAL_SERVER_ERROR, "internal", &e.to_string()),
                    };
                    lines.send(last).await;
                    return;
                }
                _ = tokio::time::sleep(Duration::from_secs(10)) => { lines.send(reply.alive()).await; }
            }
        }
    });
    response
}

/// What a program that reads along has not got yet.
#[derive(Default)]
struct Waiting {
    out: String,
    /// Something was said before this step. It gets a paragraph of its own then.
    said: bool,
    gap: bool,
}

impl Waiting {
    /// Only what the run itself says counts, and not its helpers.
    fn hear(&mut self, item: &Item, run_id: &str, reply: &mut Reply) {
        if item.envelope.run_id != run_id || item.envelope.task_id.is_some() {
            return;
        }
        match &item.envelope.event {
            RunEvent::MessageStarted { .. } => self.gap = self.said,
            RunEvent::TextDelta { text } if reply.stream && !text.is_empty() => {
                let gap = if std::mem::take(&mut self.gap) { "\n\n" } else { "" };
                self.out.push_str(&reply.text(&format!("{gap}{text}")));
                self.said = true;
            }
            _ => {}
        }
    }
}

/// Work for a team, several opinions, or one agent with tools. It is a run like any other, and can be seen in the app.
async fn run(app: Arc<App>, key: Key, request: ChatRequest, mode: Mode, mut reply: Reply) -> Response {
    let (desk, format) = (&app.desk, reply.format);
    let fail = |e: store::Error| format.fault(StatusCode::BAD_REQUEST, "invalid_request", e.to_string());
    if !request.tools.is_empty() {
        return format.fault(
            StatusCode::BAD_REQUEST,
            "unsupported_capability",
            format!(
                "\"{VIRTUAL}{}\" does the work itself and cannot hand calls of your own tools back. Use \"{VIRTUAL}smart\" or \"{VIRTUAL}coding\" for that.",
                mode.as_str()
            ),
        );
    }
    let Some(at) = request.messages.iter().rposition(|m| m.role == Role::User) else {
        return format.fault(StatusCode::BAD_REQUEST, "invalid_request", "There is no question from the user.");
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
            put_back: false,
        })
    };
    // Listening starts first, so that nothing the run does is missed.
    let mut hub = Listener::new(&desk.hub);
    let run = match start() {
        Ok(run) => run,
        Err(e) => return fail(e),
    };
    let (lines, response) = Lines::new();
    let (tell, told) = tokio::sync::oneshot::channel::<Response>();
    let stream = reply.stream;
    tokio::spawn(async move {
        let mut tell = Some(tell);
        let mut waiting = Waiting::default();
        if stream {
            waiting.out.push_str(&reply.begin());
        }
        let now = loop {
            let gone = async {
                match &mut tell {
                    _ if stream => lines.closed().await,
                    Some(t) => t.closed().await,
                    None => std::future::pending().await,
                }
            };
            let heard = tokio::select! {
                _ = gone => {
                    // Nobody waits for it any more.
                    let _ = app.runs.stop(&run.id);
                    return;
                }
                _ = lines.flush(&mut waiting.out), if !waiting.out.is_empty() => continue,
                heard = tokio::time::timeout(Duration::from_secs(10), hub.next()) => heard,
            };
            match heard {
                Err(_) if stream => waiting.out.push_str(&reply.alive()),
                Err(_) => {}
                Ok(item) => {
                    waiting.hear(&item, &run.id, &mut reply);
                    use RunEvent::{TextDelta, Thinking, ToolArgumentDelta};
                    if matches!(item.envelope.event, TextDelta { .. } | Thinking { .. } | ToolArgumentDelta { .. }) {
                        continue;
                    }
                }
            }
            // Asked before the state, because a run leaves this list only after its last state is written.
            let at_work = app.runs.detail(&run.id).is_ok_and(|d| d["at_work"] == true);
            let Ok(now) = app.runs.get(&run.id) else { return };
            if !at_work && (now.status.is_final() || now.status == RunStatus::WaitingForQuota) {
                break now;
            }
        };
        // It has said everything by now, but not all of it may have been heard.
        while let Some(item) = hub.ready() {
            waiting.hear(&item, &run.id, &mut reply);
        }
        let last = desk_answer(&app, &now.conversation_id.unwrap_or_default(), &run.id);
        let good = matches!(now.status, RunStatus::Completed | RunStatus::PartiallyCompleted);
        let why = now.error.unwrap_or_else(|| {
            "The free allowances are used up. The work goes on in the app when they are back.".into()
        });
        let info = json!({ "run_id": run.id, "status": now.status, "result": now.result });
        // A run asks many models. What they used together is on the Usage page and not said here.
        let usage = Usage::default();
        let failed = |why: &str| (StatusCode::SERVICE_UNAVAILABLE, "run_failed", why.to_string());
        let bad = match () {
            _ if !good => Some(failed(&why)),
            _ if stream && hub.lost => Some(failed(
                "This computer was too busy, so a part of the answer is missing here. All of it is in the app.",
            )),
            _ => None,
        };
        if stream {
            let end = match &bad {
                None => reply.end(&last, &[], Finish::Stop, &usage),
                Some((status, code, why)) => reply.error(*status, code, why),
            };
            lines.send(waiting.out + &end).await;
        } else if let Some(tell) = tell {
            let _ = tell.send(match bad {
                None => reply.whole(&last, &[], Finish::Stop, &usage, info),
                Some((status, code, why)) => format.fault(status, code, why),
            });
        }
    });
    if stream {
        return response;
    }
    told.await.unwrap_or_else(|_| format.broken("The run ended without an answer."))
}

/// The answer as it was written into the conversation. A model that was asked to go on may have written two in a row.
fn desk_answer(app: &App, conversation: &str, run_id: &str) -> String {
    let all = app.desk.chats.messages(conversation, None, 200).unwrap_or_default();
    let mine = all.iter().filter(|m| m.run_id.as_deref() == Some(run_id) && m.message.role == Role::Assistant);
    let mine: Vec<&Message> = mine.map(|m| &m.message).collect();
    let end = mine.iter().rposition(|m| !m.text().is_empty()).map_or(0, |i| i + 1);
    let start = mine[..end.max(1) - 1].iter().rposition(|m| !m.tool_calls.is_empty()).map_or(0, |i| i + 1);
    mine[start..end].iter().map(|m| m.text()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n")
}
