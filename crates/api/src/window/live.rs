//! The page beside the chat: its picture on the way to the window, and what the user does with it on the way back.

use super::Input;
use crate::app::App;
use crate::oops::{Answer, Oops};
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::Response;
use axum::routing::{patch, post};
use axum::{Json, Router};
use engine::live::{Change, Pane, Piece, Wish};
use engine::shelf::Artifact;
use futures_util::stream;
use serde::Deserialize;
use serde_json::{Value, json};
use std::convert::Infallible;
use std::sync::Arc;
use tokio::sync::mpsc;
use tools::browser::view::{Act, Done};

type Here = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/live", post(open))
        .route("/live/{id}", patch(change))
        .route("/live/{id}/go", post(go))
        .route("/live/{id}/use", post(act))
        .route("/live/{id}/pick", post(pick))
        .route("/live/{id}/answer", post(answer))
        .route("/live/{id}/at", post(at))
        .route("/live/{id}/point", post(point))
        .route("/live/{id}/marked", post(marked))
        .route("/live/{id}/dismiss", post(dismiss))
}

fn pane(app: &App, id: &str) -> Answer<Arc<Pane>> {
    app.live.get(id).ok_or_else(|| Oops::missing("This page is no longer open here."))
}

/// How long the words are, how long the picture is, the words, the picture.
fn piece(head: &Value, picture: &[u8]) -> Bytes {
    let head = head.to_string();
    let mut out = Vec::with_capacity(8 + head.len() + picture.len());
    out.extend_from_slice(&(head.len() as u32).to_le_bytes());
    out.extend_from_slice(&(picture.len() as u32).to_le_bytes());
    out.extend_from_slice(head.as_bytes());
    out.extend_from_slice(picture);
    out.into()
}

/// The answer goes on for as long as the page is shown: every picture, and in between how things stand.
async fn open(State(app): Here, Input(wish): Input<Wish>) -> Answer<Response> {
    let mut reader = app.live.open(wish)?;
    // One piece at a time. Whoever is slow gets fewer pictures, and never old ones.
    let (out, mut pieces) = mpsc::channel::<Bytes>(1);
    let stop = app.stop.clone();
    tokio::spawn(async move {
        loop {
            let next = tokio::select! {
                _ = stop.cancelled() => return,
                _ = out.closed() => return,
                next = reader.next() => next,
            };
            let over = next.is_none();
            let bytes = match next {
                Some(Piece::Picture(p)) => piece(&json!({ "kind": "picture", "mime": p.mime }), &p.bytes),
                Some(Piece::State(state)) => piece(&json!({ "kind": "state", "state": state }), &[]),
                Some(Piece::Alive) => piece(&json!({ "kind": "alive" }), &[]),
                None => piece(&json!({ "kind": "end" }), &[]),
            };
            if out.send(bytes).await.is_err() || over {
                return;
            }
        }
    });
    let body = Body::from_stream(stream::poll_fn(move |cx| pieces.poll_recv(cx).map(|b| b.map(Ok::<_, Infallible>))));
    let response = Response::builder()
        .header(CONTENT_TYPE, "application/octet-stream")
        .header(CACHE_CONTROL, "no-store")
        .body(body);
    Ok(response.expect("the headers above are valid"))
}

async fn change(State(app): Here, Path(id): Path<String>, Input(c): Input<Change>) -> Answer<StatusCode> {
    pane(&app, &id)?.change(c).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// { "address": "localhost:3000" }, { "step": -1 }, "again" or "stop".
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Where {
    Address(String),
    /// -1 for the page before, 1 for the one after.
    Step(i64),
    Again,
    Stop,
}

async fn go(State(app): Here, Path(id): Path<String>, Input(to): Input<Where>) -> Answer<StatusCode> {
    let pane = pane(&app, &id)?;
    match to {
        Where::Address(text) => pane.go(&text).await?,
        Where::Step(by) => pane.step(by.signum()).await?,
        Where::Again => pane.reload().await?,
        Where::Stop => pane.stop()?,
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Acts {
    acts: Vec<Act>,
}

async fn act(State(app): Here, Path(id): Path<String>, Input(a): Input<Acts>) -> Answer<Json<Done>> {
    Ok(Json(pane(&app, &id)?.act(&a.acts).await?))
}

#[derive(Deserialize)]
struct Entry {
    entry: usize,
}

async fn pick(State(app): Here, Path(id): Path<String>, Input(e): Input<Entry>) -> Answer<StatusCode> {
    pane(&app, &id)?.pick(e.entry).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Said {
    yes: bool,
    #[serde(default)]
    text: String,
}

async fn answer(State(app): Here, Path(id): Path<String>, Input(a): Input<Said>) -> Answer<StatusCode> {
    pane(&app, &id)?.answer(a.yes, &a.text)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Spot {
    x: f64,
    y: f64,
}

async fn at(State(app): Here, Path(id): Path<String>, Input(p): Input<Spot>) -> Answer<Json<Value>> {
    Ok(Json(json!(pane(&app, &id)?.at(p.x, p.y).await?)))
}

async fn point(State(app): Here, Path(id): Path<String>, Input(p): Input<Spot>) -> Answer<Json<Artifact>> {
    Ok(Json(pane(&app, &id)?.point(p.x, p.y).await?))
}

#[derive(Deserialize)]
struct Take {
    /// It is cut out of the page.
    #[serde(default)]
    take: bool,
}

async fn marked(State(app): Here, Path(id): Path<String>, Input(t): Input<Take>) -> Answer<Json<Value>> {
    let text = pane(&app, &id)?.marked(t.take).await?;
    Ok(Json(json!({ "text": text })))
}

async fn dismiss(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    pane(&app, &id)?.dismiss()?;
    Ok(StatusCode::NO_CONTENT)
}
