//! The door for the user's other programs, in the formats most of them speak: OpenAI's Chat Completions and Responses, and
//! Anthropic's Messages. The rules about money hold here as everywhere, and there is no way to switch them off from outside.

mod anthropic;
mod named;
mod once;
mod openai;
mod reply;
mod responses;
mod work;

use crate::app::{App, held};
use crate::events::Lines;
use crate::keys::{self, Key};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::header::{CONTENT_TYPE, HOST, RETRY_AFTER};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use base64::Engine as _;
use domain::chat::{ChatRequest, Message, Role};
use domain::clock::{MINUTE, SECOND};
use domain::cost::PriceVerdict;
use domain::error::{ErrorKind, ProviderError};
use domain::event::RunEvent;
use domain::names::model_name;
use domain::task::Mode;
use domain::tokens::estimate_request;
use engine::gateway::{Answer, Order};
use engine::projects::Project;
use engine::registry::Which;
use engine::router::Job;
use engine::websites::{self, Website};
use named::Tell;
use once::Once;
use reply::{Done, Keep, Reply, Shape};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use work::Work;

pub use once::Answered;
pub use work::{last_words, place, settle_all};

/// Names that stand for a way of working, not for a model.
pub const VIRTUAL: &str = "orchestrator/";
/// Names of websites. Only the user can take a question there.
const WEB: &str = "web/";
/// So large may a request be.
const MOST: usize = 64 * 1024 * 1024;
/// Libraries wait so long before they ask again by themselves, and no longer.
const PATIENCE: i64 = MINUTE;
/// What to do when the model of a key is gone.
const CHOSEN: &str = "It was chosen for this key in the app under Settings > Other programs. Choose another one there.";
/// What only a single model can follow. The app's own work asks many, and a website goes by the settings the user has there.
const OF_A_MODEL: &[&str] = &[
    "max_completion_tokens",
    "max_output_tokens",
    "max_tokens",
    "seed",
    "stop",
    "stop_sequences",
    "temperature",
    "top_p",
];

struct Inside {
    app: Arc<App>,
    /// Other computers may call, under whatever name this one has in their network.
    network: bool,
}

pub fn routes(app: Arc<App>, network: bool) -> Router {
    let inside = Arc::new(Inside { app: app.clone(), network });
    // Without a key, so they say nothing about the user, the models or the accounts.
    let signs = Router::new()
        .route("/health", get(async || Json(json!({ "status": "ok" }))))
        .route("/ready", get(ready))
        .with_state(app.clone())
        .layer(from_fn_with_state(inside.clone(), only_here));
    let questions = Router::new()
        .route("/v1/chat/completions", post(chat))
        .route("/v1/messages", post(messages))
        .route("/v1/messages/count_tokens", post(count))
        .route("/v1/responses", post(responses::respond))
        .route_layer(from_fn_with_state(app.clone(), once::once));
    Router::new()
        .route("/v1/models", get(models))
        .route("/v1/models/{*id}", get(model))
        .merge(questions)
        .route("/v1/responses/{id}", get(responses::show).delete(responses::delete))
        .route("/v1/responses/{id}/cancel", post(responses::cancel))
        .fallback(async |request: Request| {
            let what = "This address has /v1/models, /v1/chat/completions, /v1/responses and /v1/messages.";
            Format::of(&request).no(No::new(StatusCode::NOT_FOUND, "not_found", what))
        })
        .with_state(app)
        .layer(DefaultBodyLimit::max(MOST))
        .layer(from_fn_with_state(inside.clone(), guard))
        .layer(from_fn_with_state(inside, only_here))
        .merge(signs)
}

/// Why a request is refused.
#[derive(Debug)]
struct No {
    status: StatusCode,
    code: &'static str,
    /// The field that is to blame.
    param: Option<String>,
    /// After so many seconds the same request may go through.
    wait: Option<i64>,
    message: String,
}

impl No {
    fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self { status, code, param: None, wait: None, message: message.into() }
    }
    fn wrong(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", message)
    }
    /// Nobody here can do that. Leaving it out quietly would give a program something else than it asked for.
    fn unsupported(param: &str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "unsupported_feature", message).at(param)
    }
    fn at(self, param: impl Into<String>) -> Self {
        Self { param: Some(param.into()), ..self }
    }
    fn broken(e: impl ToString) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
    }
    /// What went wrong behind this door. Libraries decide by the status whether they ask again.
    fn of(e: &ProviderError) -> Self {
        use ErrorKind::*;
        let (status, code) = match e.kind {
            InvalidRequest => (StatusCode::BAD_REQUEST, "invalid_request"),
            ContextTooLong => (StatusCode::BAD_REQUEST, "context_length_exceeded"),
            UnsupportedCapability => (StatusCode::BAD_REQUEST, "unsupported_feature"),
            Refused => (StatusCode::BAD_REQUEST, "content_filter"),
            PaidRouteBlocked => (StatusCode::PAYMENT_REQUIRED, "paid_route_blocked"),
            ModelNotFound => (StatusCode::NOT_FOUND, "model_not_found"),
            Cancelled => (StatusCode::CONFLICT, "cancelled"),
            InterventionRequired => (StatusCode::CONFLICT, "intervention_required"),
            RateLimited => (StatusCode::TOO_MANY_REQUESTS, "rate_limit_exceeded"),
            QuotaExhausted => (StatusCode::TOO_MANY_REQUESTS, "free_entitlement_unavailable"),
            PaymentRequired => (StatusCode::SERVICE_UNAVAILABLE, "free_entitlement_unavailable"),
            AccountNotEligible => (StatusCode::SERVICE_UNAVAILABLE, "no_eligible_provider"),
            NetworkTimeout => (StatusCode::GATEWAY_TIMEOUT, "provider_timeout"),
            AuthenticationFailed | ProviderUnavailable | StreamInterrupted | InvalidToolCall | EmptyAnswer
            | LocalModelFailed | UnknownProviderError => (StatusCode::SERVICE_UNAVAILABLE, "provider_unavailable"),
        };
        Self::new(status, code, e.message.clone())
    }
}

impl From<&str> for No {
    fn from(message: &str) -> Self {
        Self::wrong(message)
    }
}

impl From<String> for No {
    fn from(message: String) -> Self {
        Self::wrong(message)
    }
}

impl From<store::Error> for No {
    fn from(e: store::Error) -> Self {
        match e {
            store::Error::Other(why) => Self::wrong(why),
            store::Error::Conflict(why) => Self::new(StatusCode::CONFLICT, "conversation_conflict", why),
            e => Self::broken(e),
        }
    }
}

/// Whether the same request can go through in a moment, without anybody doing anything.
fn passes(e: &ProviderError, now: i64) -> bool {
    use ErrorKind::*;
    match e.kind {
        PaymentRequired | AccountNotEligible | AuthenticationFailed | Cancelled | InterventionRequired => false,
        _ => e.retry_at.is_none_or(|at| at - now <= PATIENCE),
    }
}

/// Tells a library that asking again by itself is of no use. Without it, some of them do that also after a conflict.
fn for_good(mut response: Response) -> Response {
    response.headers_mut().insert(HeaderName::from_static("x-should-retry"), HeaderValue::from_static("false"));
    response
}

/// The format of a request and of its answer. The address decides, and not what was chosen for the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    OpenAi,
    Anthropic,
}

impl Format {
    /// The format a program expects, also for its errors.
    fn of(request: &Request) -> Self {
        let anthropic =
            request.uri().path().starts_with("/v1/messages") || request.headers().contains_key("anthropic-version");
        if anthropic { Self::Anthropic } else { Self::OpenAi }
    }

    fn no(self, no: No) -> Response {
        let body = match self {
            Self::OpenAi => openai::fault(&no),
            Self::Anthropic => anthropic::fault(no.status, &no.message),
        };
        let mut response = (no.status, Json(body)).into_response();
        if let Some(seconds) = no.wait {
            response.headers_mut().insert(RETRY_AFTER, seconds.into());
        }
        // The first of these stays as it is, nobody else comes for the second, and the third may have changed something.
        let last = no.status == StatusCode::CONFLICT || matches!(no.code, "no_eligible_provider" | "run_failed");
        if last && no.wait.is_none() { for_good(response) } else { response }
    }

    /// The error with the words by which programs notice that they have to shorten the conversation. Many look for nothing
    /// else, not even for the code.
    fn explained(self, e: &ProviderError) -> No {
        let no = No::of(e);
        let start = match self {
            _ if e.kind != ErrorKind::ContextTooLong => return no,
            Self::OpenAi => "This exceeds the context window of the model",
            Self::Anthropic => "prompt is too long",
        };
        No { message: format!("{start}: {}", no.message), ..no }
    }

    fn refuse(self, e: &ProviderError, now: i64) -> Response {
        let wait = e.retry_at.map(|at| ((at - now) / SECOND).max(1));
        let response = self.no(No { wait, ..self.explained(e) });
        if passes(e, now) { response } else { for_good(response) }
    }

    fn broken(self, e: impl ToString) -> Response {
        self.no(No::broken(e))
    }
}

/// Whether a name, with or without a port, means this computer.
pub fn is_here(host: &str) -> bool {
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    matches!(name, "127.0.0.1" | "localhost" | "[::1]")
}

/// Other sites in a browser reach this address too, under a name of their own.
async fn only_here(State(inside): State<Arc<Inside>>, request: Request, next: Next) -> Response {
    let host = request.headers().get(HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !inside.network && !is_here(host) {
        let why = "This address answers only to programs on this computer.";
        return Format::of(&request).no(No::new(StatusCode::FORBIDDEN, "forbidden", why));
    }
    next.run(request).await
}

/// Whether a small question would be answered now.
async fn ready(State(app): State<Arc<App>>) -> Response {
    let desk = &app.desk;
    let hello = ChatRequest { messages: vec![Message::user("Hello")], ..Default::default() };
    let decision = match desk.router.decide(&hello, &Job::of(&hello, Mode::Smart)) {
        Ok(decision) => decision,
        Err(e) => {
            tracing::error!("{e}");
            return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "status": "not_ready" }))).into_response();
        }
    };
    match decision.candidates.first() {
        Some(c) => Json(json!({ "status": "ready", "simulated": c.view.route.simulated })).into_response(),
        None => (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "status": "not_ready" }))).into_response(),
    }
}

async fn guard(State(inside): State<Arc<Inside>>, mut request: Request, next: Next) -> Response {
    let format = Format::of(&request);
    let app = &inside.app;
    let key = match app.keys.of(request.headers()) {
        Ok(Some(key)) => key,
        Ok(None) => {
            let why = "Send a key as \"Authorization: Bearer …\" or \"x-api-key: …\". You make one in the app under Settings > Other programs.";
            return format.no(No::new(StatusCode::UNAUTHORIZED, "invalid_api_key", why));
        }
        Err(e) => return format.broken(e),
    };
    if key.scopes.format == keys::Format::Mcp {
        let why = "This key is for jobs over MCP, at the address that ends with /mcp. Make another one for asking models, in the app under Settings > Other programs.";
        return format.no(No::new(StatusCode::FORBIDDEN, "forbidden", why));
    }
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
    /// A website where only the user can take a question.
    by_hand: bool,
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
        by_hand: false,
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
                by_hand: false,
            });
        }
    }
    if key.scopes.by_hand {
        let off = &app.desk.settings.get().by_hand.off;
        out.extend(websites::all().iter().filter(|w| !off.contains(&w.id)).map(|w| Entry {
            owner: "by-hand".into(),
            by_hand: true,
            ..plain(format!("{WEB}{}", w.id), format!("{} (website, by hand)", w.name))
        }));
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
            format.no(No::new(StatusCode::NOT_FOUND, "model_not_found", why).at("model"))
        }
        Err(e) => format.broken(e),
    }
}

// Reading a request ------------------------------------------------------------------------------

type Read<T> = Result<T, No>;

fn checked(data: &str) -> Read<()> {
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map(|_| ())
        .map_err(|e| format!("The base64 data of a file is damaged: {e}").into())
}

/// Something that is there. What a program sends as "null" is not.
fn given<'a>(body: &'a Value, name: &str) -> Option<&'a Value> {
    body.get(name).filter(|v| !v.is_null())
}

/// Something that changes nothing: 0, no, or an empty text or list.
fn neutral(v: &Value) -> bool {
    match v {
        Value::Null | Value::Bool(false) => true,
        Value::Bool(true) => false,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(s) => s.is_empty(),
        Value::Array(list) => list.is_empty(),
        Value::Object(o) => o.is_empty(),
    }
}

/// A number from the request. One that cannot be read is refused, and not left out as if nobody had sent it.
fn number(body: &Value, name: &str) -> Read<Option<f64>> {
    let read = |v: &Value| v.as_f64().ok_or_else(|| No::wrong(format!("\"{name}\" has to be a number.")).at(name));
    given(body, name).map(read).transpose()
}

/// A number of tokens.
fn tokens(body: &Value, name: &str) -> Read<Option<u32>> {
    let read = |v: &Value| {
        let n = v.as_u64().filter(|n| *n > 0);
        n.map(|n| n.min(u32::MAX.into()) as u32)
            .ok_or_else(|| No::wrong(format!("\"{name}\" has to be a whole number above 0.")).at(name))
    };
    given(body, name).map(read).transpose()
}

fn yes_or_no(body: &Value, name: &str, usual: bool) -> Read<bool> {
    let read = |v: &Value| v.as_bool().ok_or_else(|| No::wrong(format!("\"{name}\" is true or false.")).at(name));
    given(body, name).map_or(Ok(usual), read)
}

/// The names of the fields that have no effect here, so that nobody has to guess. `more`: such ones inside of others.
fn without_effect(body: &Value, known: &[&str], way: &Way, more: &[&str]) -> Option<HeaderValue> {
    let one_model = matches!(way, Way::Model { .. });
    let idle = |name: &str, value: &Value| match known.contains(&name) {
        true => !one_model && OF_A_MODEL.contains(&name) && (value.is_number() || !neutral(value)),
        false => !neutral(value),
    };
    let plain = |name: &str| name.len() <= 40 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b));
    let names: Vec<&str> = body
        .as_object()
        .into_iter()
        .flat_map(Map::iter)
        .filter(|(name, value)| idle(name, value) && plain(name))
        .map(|(name, _)| name.as_str())
        .chain(more.iter().copied())
        .take(20)
        .collect();
    if names.is_empty() { None } else { HeaderValue::from_str(&names.join(", ")).ok() }
}

fn tell_ignored(mut response: Response, names: Option<HeaderValue>) -> Response {
    if let Some(names) = names.filter(|_| response.status().is_success()) {
        response.headers_mut().insert(HeaderName::from_static("x-ignored-fields"), names);
    }
    response
}

fn parsed(headers: &HeaderMap, body: &[u8]) -> Read<Value> {
    if headers.get(CONTENT_TYPE).is_some_and(|t| !t.to_str().unwrap_or("").contains("json")) {
        return Err(No::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "invalid_request", "Send JSON."));
    }
    serde_json::from_slice(body).map_err(|e| No::wrong(format!("The request is not valid JSON: {e}")))
}

/// The question, whichever of the two formats it came in that carry the whole conversation.
fn read(format: Format, body: &Value) -> Read<ChatRequest> {
    let mut request = match format {
        Format::OpenAi => openai::request(body)?,
        Format::Anthropic => anthropic::request(body)?,
    };
    if request.messages.is_empty() {
        return Err(No::wrong("\"messages\" is empty.").at("messages"));
    }
    name_results(&mut request.messages);
    Ok(request)
}

/// Some protocols want the tool's name next to its result, and only the call before it has that.
fn name_results(messages: &mut [Message]) {
    let names: HashMap<String, String> =
        messages.iter().flat_map(|m| &m.tool_calls).map(|c| (c.id.clone(), c.name.clone())).collect();
    for m in messages.iter_mut().filter(|m| m.role == Role::Tool) {
        m.tool_name = m.tool_call_id.as_ref().and_then(|id| names.get(id).cloned());
    }
}

/// What the name of a model means here.
enum Wanted {
    Mode(Mode),
    Routes(Vec<String>),
    ByHand(&'static Website),
}

/// A website by its name for programs.
fn website(app: &App, id: &str) -> Read<&'static Website> {
    let Some(site) = websites::find(id) else {
        let all: Vec<String> = websites::all().iter().map(|w| format!("{WEB}{}", w.id)).collect();
        let all = all.join(", ");
        if id == "auto" {
            let why = format!(
                "No website can be asked automatically: their terms speak against it, or nobody has shown that they allow it. One of them by hand: {all}. \"{VIRTUAL}smart\" asks a free model."
            );
            return Err(No::new(StatusCode::SERVICE_UNAVAILABLE, "no_eligible_provider", why));
        }
        let why = format!("There is no website \"{id}\" on the list of the app. It has {all}.");
        return Err(No::new(StatusCode::NOT_FOUND, "model_not_found", why));
    };
    if app.desk.settings.get().by_hand.off.contains(&site.id) {
        let why = format!("{} is switched off in the app, on the page By hand.", site.name);
        return Err(No::new(StatusCode::FORBIDDEN, "provider_disabled", why));
    }
    Ok(site)
}

fn wanted(app: &App, name: &str) -> Read<Wanted> {
    let missing = |message: String| No::new(StatusCode::NOT_FOUND, "model_not_found", message);
    if let Some(id) = name.strip_prefix(WEB) {
        return website(app, id).map(Wanted::ByHand);
    }
    if let Some(mode) = name.strip_prefix(VIRTUAL) {
        return mode.parse().map(Wanted::Mode).map_err(|_| {
            let all: Vec<&str> = Mode::ALL.iter().map(|m| m.as_str()).collect();
            missing(format!("After \"{VIRTUAL}\" comes one of: {}.", all.join(", ")))
        });
    }
    let views = app.desk.registry.routes(Which::All)?;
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
        let why = format!("\"{name}\" costs money. This address only uses models that are free.");
        return Err(No::new(StatusCode::PAYMENT_REQUIRED, "paid_route_blocked", why));
    }
    Ok(Wanted::Routes(found.iter().map(|v| v.route.id.clone()).collect()))
}

/// Whether a key can be given this model.
pub fn check_model(app: &App, name: &str) -> Result<(), String> {
    match wanted(app, name).map_err(|no| no.message)? {
        Wanted::ByHand(site) => Err(format!(
            "{} cannot be the model of an API, because you have to take each question there yourself. Let the program choose the model, and allow questions by hand.",
            site.name
        )),
        _ => Ok(()),
    }
}

/// Who works on a job when the key names a model: a way of the app itself, or these routes.
pub fn chosen(app: &App, name: &str) -> Result<(Option<Mode>, Vec<String>), String> {
    match wanted(app, name) {
        Ok(Wanted::Mode(mode)) => Ok((Some(mode), vec![])),
        Ok(Wanted::Routes(only)) => Ok((None, only)),
        Ok(Wanted::ByHand(site)) => Err(format!("Nobody can take a job to {}. {CHOSEN}", site.name)),
        Err(no) => Err(format!("{} {CHOSEN}", no.message)),
    }
}

/// Somebody has to carry the question, so no program can be answered while it waits.
fn by_hand(site: &Website) -> No {
    let why = format!(
        "The app never asks {} by itself: you take the question there and bring the answer back. No program can wait for that. POST /v1/responses with \"background\": true hands the question in, and the program can look for the answer later.",
        site.name
    );
    No::new(StatusCode::CONFLICT, "intervention_required", why).at("model")
}

// Answering --------------------------------------------------------------------------------------

/// How a request is answered.
enum Way {
    /// One request to one model.
    Model {
        mode: Mode,
        only: Vec<String>,
    },
    /// A team, several opinions, or one agent with the tools of the app.
    App(Mode),
    ByHand(&'static Website),
}

/// As the answer calls the model. The one that was chosen for the key counts, whatever the program asks for.
fn model_of(key: &Key, body: &Value) -> String {
    let named = body["model"].as_str().filter(|n| !n.is_empty());
    key.scopes.model.as_deref().or(named).unwrap_or("orchestrator/smart").into()
}

struct Chosen {
    way: Way,
    project: Option<Project>,
}

fn choose(app: &App, key: &Key, name: &str, request: &ChatRequest) -> Read<Chosen> {
    let wanted = wanted(app, name).map_err(|no| {
        let message = match &key.scopes.model {
            Some(_) => format!("{} {CHOSEN}", no.message),
            None => no.message.clone(),
        };
        No { message, ..no.at("model") }
    })?;
    // Also when a program brings its own tools or names the model, its questions are about the project of its key.
    let project = key.scopes.project_id.as_deref().map(|p| app.desk.projects.get(p)).transpose();
    let project = project.map_err(|e| {
        No::wrong(format!("{e} Choose another one for this key in the app under Settings > Other programs."))
    })?;
    let way = match wanted {
        Wanted::ByHand(site) => Way::ByHand(site),
        Wanted::Mode(mode @ (Mode::DeepWork | Mode::Consensus)) => Way::App(mode),
        // Work in a project needs the app's own tools. A program that brings tools of its own wants to use those.
        Wanted::Mode(mode) if project.is_some() && request.tools.is_empty() => Way::App(mode),
        Wanted::Mode(mode) => Way::Model { mode, only: vec![] },
        Wanted::Routes(only) => Way::Model { mode: Mode::Smart, only },
    };
    Ok(Chosen { way, project })
}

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

/// Who asks: which app, with which key, and whether the same request may come again.
struct Asker {
    app: Arc<App>,
    key: Key,
    once: Option<Arc<Once>>,
}

async fn chat(
    State(app): State<Arc<App>>,
    Extension(key): Extension<Key>,
    Extension(once): Extension<Option<Arc<Once>>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let answer = ask(Asker { app, key, once }, Format::OpenAi, &headers, &body).await;
    answer.unwrap_or_else(|no| Format::OpenAi.no(no))
}

async fn messages(
    State(app): State<Arc<App>>,
    Extension(key): Extension<Key>,
    Extension(once): Extension<Option<Arc<Once>>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let answer = ask(Asker { app, key, once }, Format::Anthropic, &headers, &body).await;
    answer.unwrap_or_else(|no| Format::Anthropic.no(no))
}

/// How long a question is, by our own careful guess. No model is asked for it.
async fn count(headers: HeaderMap, body: Bytes) -> Response {
    match parsed(&headers, &body).and_then(|body| read(Format::Anthropic, &body)) {
        Ok(request) => Json(json!({ "input_tokens": estimate_request(&request) })).into_response(),
        Err(no) => Format::Anthropic.no(no),
    }
}

async fn ask(asker: Asker, format: Format, headers: &HeaderMap, body: &[u8]) -> Read<Response> {
    let Asker { app, key, once } = asker;
    let body = parsed(headers, body)?;
    let mut request = read(format, &body)?;
    let name = model_of(&key, &body);
    let chosen = choose(&app, &key, &name, &request);
    let (known, form, shape) = match format {
        Format::OpenAi => {
            let with_usage = body["stream_options"]["include_usage"] == true;
            (openai::KNOWN, "response_format", Shape::Chat { with_usage })
        }
        Format::Anthropic => (anthropic::KNOWN, "output_config", Shape::Messages(Default::default())),
    };
    let ignored = chosen.as_ref().ok().and_then(|c| without_effect(&body, known, &c.way, &[]));
    // The answer is there, so nothing has to be possible any more that was needed for it.
    if let Some(kept) = once.as_ref().and_then(|o| o.answer.clone()) {
        let tell = Tell::of(&app, &key, headers, &kept, &mut request)?;
        let reply = Reply::new(&app, &key, shape, &name, &request, &body);
        return Ok(finished(reply.again(kept).await, ignored, tell));
    }
    let Chosen { way, project } = chosen?;
    let goes_on = named::go_on(&app, &key, headers, &mut request)?;
    let mut reply = Reply::new(&app, &key, shape, &name, &request, &body);
    reply.once = once;
    let (mut tell, mut after) = (None, None);
    if let Some(on) = goes_on {
        let row = &mut reply.head.row;
        row.previous_id = on.after.as_ref().map(|(last, _)| last.id.clone());
        (row.asked, row.about) = (on.asked, on.about);
        (tell, after) = (Some(Tell::from(&on.named)), on.after);
        reply.keep = Keep::Step(on.named);
    }
    let response = match way {
        Way::Model { mode, only } => plain(project, request, mode, only, reply).await,
        Way::App(mode) => {
            let work = Work { mode, site: None, request, after };
            work.check("messages", form)?;
            work::run(work, reply).await?
        }
        Way::ByHand(site) => return Err(by_hand(site)),
    };
    Ok(finished(response, ignored, tell))
}

/// What the headers say about an answer.
fn finished(response: Response, ignored: Option<HeaderValue>, tell: Option<Tell>) -> Response {
    let mut response = tell_ignored(response, ignored);
    if let Some(tell) = tell {
        tell.to(&mut response);
    }
    response
}

/// One request to one model.
async fn plain(
    project: Option<Project>,
    request: ChatRequest,
    mode: Mode,
    only: Vec<String>,
    mut reply: Reply,
) -> Response {
    let (app, format) = (reply.app.clone(), reply.format());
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
        let result = app.ask(order).await;
        let now = app.desk.clock.now();
        return match result {
            Ok(a) => {
                remember(&app, &a);
                if let Some(cut) = &a.cut {
                    return format.refuse(cut, now);
                }
                reply.whole(a.into())
            }
            Err(e) => match Done::declined(&e) {
                Some(done) => reply.whole(done),
                None => format.refuse(&e, now),
            },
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
        let result = match (&mut work).await {
            Ok(result) => result,
            Err(e) => return format.no(No::broken(e)),
        };
        match &result {
            Ok(a) => remember(&app, a),
            Err(e) if Done::declined(e).is_none() => return format.refuse(e, app.desk.clock.now()),
            Err(_) => {}
        }
        let (lines, response) = Lines::new();
        lines.send(reply.begin()).await;
        lines.send(reply.last(result)).await;
        return response;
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
                    if let Ok(Ok(a)) = &result {
                        remember(&app, a);
                    }
                    let last = match result {
                        Ok(result) => reply.last(result),
                        Err(e) => reply.error(&No::broken(e)),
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
