//! Conversations, their messages, and the files that go with them.

use super::{Input, Words, by_hand};
use crate::app::App;
use crate::oops::{Answer, Oops};
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use engine::chats::ConversationInput;
use engine::runs::{Ask, Run, RunFilter, Went, Wish};
use engine::shelf::{Owner, kind_of};
use engine::toolbox::back::Back;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

type Here = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/conversations", get(list).post(create))
        .route("/conversations/{id}", get(open).patch(change).delete(remove))
        .route("/conversations/{id}/again", post(again))
        .route("/conversations/{id}/back", get(would_go_back).post(go_back))
        .route("/conversations/{id}/branch", post(branch))
        .route("/conversations/{id}/export", get(export))
        .route("/search", get(search))
        .route("/ask", post(ask))
        .route("/files", post(upload))
        .route("/files/{id}", get(file).delete(drop_file))
        .route("/files/{id}/info", get(file_info))
}

#[derive(Deserialize)]
struct Filter {
    /// Left out: all. Empty: those without a project.
    project: Option<String>,
    #[serde(default)]
    archived: bool,
    before: Option<i64>,
    limit: Option<usize>,
}

async fn list(State(app): Here, Words(q): Words<Filter>) -> Answer<Json<Value>> {
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let list = app.desk.chats.list(q.project.as_deref(), q.archived, q.before, limit)?;
    // A dot in the list for every conversation in which something is going on.
    let open = app.runs.list(&RunFilter { open: true, limit: Some(200), ..Default::default() })?;
    let state = |id: &str| open.iter().find(|r| r.conversation_id.as_deref() == Some(id)).map(|r| r.status);
    let out: Vec<Value> = list
        .iter()
        .map(|c| {
            let mut v = json!(c);
            v["run_status"] = json!(state(&c.id));
            if let Some(v) = v.as_object_mut() {
                v.remove("summary");
            }
            v
        })
        .collect();
    Ok(Json(json!(out)))
}

async fn create(State(app): Here, Input(input): Input<ConversationInput>) -> Answer<Json<Value>> {
    let made = app.desk.chats.create(&input)?;
    app.desk.hub.changed("conversations");
    Ok(Json(json!(made)))
}

#[derive(Deserialize)]
struct Page {
    before: Option<i64>,
    limit: Option<usize>,
}

async fn open(State(app): Here, Path(id): Path<String>, Words(q): Words<Page>) -> Answer<Json<Value>> {
    let conversation = app.desk.chats.get(&id)?;
    // Before the messages: when a run is over here, all that it has written is among them. So is an answer from a website.
    let runs =
        app.runs.list(&RunFilter { conversation_id: Some(id.clone()), limit: Some(200), ..Default::default() })?;
    let waiting = app.desk.errands.open()?.into_iter().find(|e| e.conversation_id == id);
    let errand = waiting.map(|e| by_hand::view(&app, &e)).transpose()?;
    let limit = q.limit.unwrap_or(200).clamp(1, 1_000);
    let mut messages = app.desk.chats.messages(&id, q.before, limit)?;
    for m in &mut messages {
        // Only the provider that wrote it has a use for this.
        m.message.continuation = None;
    }
    let steps = app.desk.toolbox.steps(&id)?;
    let pictures = app.desk.shelf.pictures(&id)?;
    let made = app.desk.media.of_conversation(&id)?;
    let learned = app.desk.brain.learned_in(&id)?;
    let web_chats = app.desk.errands.chats(&id)?;
    let film = app.desk.films.of_conversation(&id)?.map(|f| f.id);
    let more = messages.len() == limit;
    Ok(Json(json!({
        "conversation": conversation, "messages": messages, "runs": runs, "steps": steps, "pictures": pictures, "made": made, "learned": learned,
        "errand": errand, "web_chats": web_chats, "film": film, "more": more
    })))
}

async fn change(
    State(app): Here,
    Path(id): Path<String>,
    Input(input): Input<ConversationInput>,
) -> Answer<Json<Value>> {
    let changed = app.desk.chats.change(&id, &input)?;
    app.desk.hub.changed("conversations");
    Ok(Json(json!(changed)))
}

#[derive(Deserialize)]
struct Forget {
    /// Also what was learned in it.
    #[serde(default)]
    notes: bool,
}

async fn remove(State(app): Here, Path(id): Path<String>, Words(q): Words<Forget>) -> Answer<StatusCode> {
    let open = app.runs.list(&RunFilter { conversation_id: Some(id.clone()), open: true, ..Default::default() })?;
    if open.iter().any(|r| r.status.is_active()) {
        return Err(Oops::bad("An answer is still being written here. Stop it first."));
    }
    if q.notes {
        app.desk.brain.forget(&id)?;
    }
    app.desk.forget_conversation(&id)?;
    app.desk.hub.changed("conversations");
    app.desk.hub.changed("notes");
    app.desk.hub.changed("runs");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Again {
    /// The number of the message.
    n: i64,
    #[serde(flatten)]
    ask: Ask,
}

async fn again(State(app): Here, Path(id): Path<String>, Input(a): Input<Again>) -> Answer<Json<Run>> {
    Ok(Json(app.runs.ask_again(&id, a.n, a.ask)?))
}

#[derive(Deserialize)]
struct Since {
    n: i64,
}

/// What going back to the time before this message would do.
async fn would_go_back(State(app): Here, Path(id): Path<String>, Words(q): Words<Since>) -> Answer<Json<Back>> {
    Ok(Json(app.runs.would_go_back(&id, q.n)?))
}

#[derive(Deserialize)]
struct GoBack {
    n: i64,
    #[serde(flatten)]
    wish: Wish,
}

async fn go_back(State(app): Here, Path(id): Path<String>, Input(b): Input<GoBack>) -> Answer<Json<Went>> {
    let (runs, wish) = (app.runs.clone(), b.wish);
    let went = tokio::task::spawn_blocking(move || runs.go_back(&id, b.n, &wish));
    Ok(Json(went.await.map_err(|e| Oops::bad(e.to_string()))??))
}

#[derive(Deserialize)]
struct Upto {
    upto: i64,
}

async fn branch(State(app): Here, Path(id): Path<String>, Input(b): Input<Upto>) -> Answer<Json<Value>> {
    let made = app.desk.chats.branch(&id, b.upto)?;
    app.desk.hub.changed("conversations");
    Ok(Json(json!(made)))
}

async fn export(State(app): Here, Path(id): Path<String>) -> Answer<Response> {
    let title = app.desk.chats.get(&id)?.title;
    let text = app.desk.chats.as_markdown(&id)?;
    Ok(download(text.into_bytes(), "text/markdown; charset=utf-8", &format!("{title}.md")))
}

#[derive(Deserialize)]
struct Search {
    q: String,
}

async fn search(State(app): Here, Words(s): Words<Search>) -> Answer<Json<Value>> {
    Ok(Json(json!(app.desk.chats.search(&s.q, 40)?)))
}

async fn ask(State(app): Here, Input(ask): Input<Ask>) -> Answer<Json<Run>> {
    Ok(Json(app.runs.ask(&ask)?))
}

// Files ------------------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Name {
    name: String,
}

/// Kinds a browser may show inside the window. Anything else is only ever downloaded.
fn may_show(mime: &str) -> bool {
    matches!(
        mime,
        "image/png"
            | "image/jpeg"
            | "image/gif"
            | "image/webp"
            | "image/avif"
            | "image/bmp"
            | "audio/mpeg"
            | "audio/wav"
            | "audio/ogg"
            | "audio/webm"
            | "application/pdf"
    )
}

async fn upload(
    State(app): Here,
    Words(q): Words<Name>,
    headers: axum::http::HeaderMap,
    bytes: Bytes,
) -> Answer<Json<Value>> {
    if bytes.is_empty() {
        return Err(Oops::bad("The file is empty."));
    }
    if bytes.len() > 20 * 1024 * 1024 {
        return Err(Oops::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "A file may have up to 20 MB."));
    }
    let said = headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    let name = q.name.rsplit(['/', '\\']).next().unwrap_or("file").to_string();
    let kept = app.desk.shelf.add(&Owner::default(), &name, &kind_of(&name, said), &bytes)?;
    Ok(Json(json!(kept)))
}

pub(super) fn download(bytes: Vec<u8>, mime: &str, name: &str) -> Response {
    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    let kind = HeaderValue::from_str(mime).unwrap_or(HeaderValue::from_static("application/octet-stream"));
    headers.insert(CONTENT_TYPE, kind);
    let show = if may_show(mime) { "inline" } else { "attachment" };
    let safe: String = name
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"._-".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }
        })
        .collect();
    if let Ok(value) = HeaderValue::from_str(&format!("{show}; filename*=UTF-8''{safe}")) {
        headers.insert(CONTENT_DISPOSITION, value);
    }
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"));
    response
}

async fn file(State(app): Here, Path(id): Path<String>) -> Answer<Response> {
    let info = app.desk.shelf.get(&id)?;
    Ok(download(app.desk.shelf.bytes(&id)?, &info.mime, &info.name))
}

async fn file_info(State(app): Here, Path(id): Path<String>) -> Answer<Json<Value>> {
    Ok(Json(json!(app.desk.shelf.get(&id)?)))
}

/// For a file the user takes off again before sending. One that belongs to a run or a project stays.
async fn drop_file(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    let info = app.desk.shelf.get(&id)?;
    if info.run_id.is_some() || info.project_id.is_some() || app.desk.is_file_in_use(&id)? {
        return Err(Oops::bad("This file belongs to a conversation."));
    }
    app.desk.shelf.remove(&id)?;
    Ok(StatusCode::NO_CONTENT)
}
