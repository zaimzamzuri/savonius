//! Videos that are cut here. Whatever changes is told as an event "films", and how far something is as "cutting".

use super::Input;
use crate::app::App;
use crate::door::Far;
use crate::oops::{Answer, Oops};
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::header::{ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use engine::chats::ConversationInput;
use engine::films::{Found, Lines, Task};
use film::Wish;
use futures_util::stream;
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::SeekFrom;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

type Here = State<Arc<App>>;
type From = Option<Extension<Far>>;
const DONE: StatusCode = StatusCode::NO_CONTENT;
/// A player gets a video in pieces of this size, however much it asks for at once.
const PIECE: u64 = 256 * 1024;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/films", get(list).post(begin))
        .route("/films/{id}", get(view).patch(rename).delete(remove))
        .route("/films/{id}/chat", post(chat))
        .route("/films/{id}/files", post(add))
        .route("/films/{id}/changes", post(change))
        .route("/films/{id}/step", post(step))
        .route("/films/{id}/work", post(work))
        .route("/films/{id}/work/{n}", delete(stop))
}

fn device(far: From) -> Option<String> {
    far.map(|Extension(Far(device))| device)
}

fn shown(app: &App, id: &str, far: From) -> Answer<Json<Value>> {
    let mut view = app.desk.films.view(id, device(far).as_deref())?;
    view["folder"] = json!(app.desk.folder_for_videos(id)?);
    Ok(Json(view))
}

async fn list(State(app): Here, far: From) -> Answer<Json<Value>> {
    let device = device(far);
    let mut all = app.desk.films.list()?;
    for one in &mut all {
        let id = one["film"]["id"].as_str().unwrap_or_default().to_string();
        one["play"] = json!(app.desk.films.ticket(&id, device.as_deref()));
    }
    Ok(Json(json!(all)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Begin {
    #[serde(default)]
    title: String,
    /// The chat beside it. Left out: a new one.
    #[serde(default)]
    conversation_id: Option<String>,
    #[serde(default)]
    files: Vec<Found>,
}

async fn begin(State(app): Here, far: From, Input(wish): Input<Begin>) -> Answer<Json<Value>> {
    let desk = &app.desk;
    // Without FFmpeg nothing could be done with it.
    if !desk.films.can_cut() {
        return Err(Oops::new(
            StatusCode::CONFLICT,
            "refused",
            "The program that cuts videos is not here yet. Get it first.",
        ));
    }
    let given = |t: &str| Some(t.trim().to_string()).filter(|t| !t.is_empty());
    let named = wish.files.first().and_then(|f| f.path.as_deref()).map(std::path::Path::new);
    let title = given(&wish.title).or_else(|| Some(named?.file_stem()?.to_string_lossy().into_owned()));
    let film = desk.films.begin(&title.unwrap_or_default(), wish.conversation_id.as_deref())?;
    for (n, file) in wish.files.iter().enumerate() {
        if let Err(e) = desk.add_to_film(&film.id, file, "you").await {
            // Nobody wants an empty one because the only file could not be read.
            if n == 0 {
                desk.films.delete(&film.id)?;
            }
            return Err(e.into());
        }
    }
    if film.conversation_id.is_none() {
        beside(&app, &film.id)?;
    }
    shown(&app, &film.id, far)
}

/// The chat beside a film. It gets a new one if it has none any more.
fn beside(app: &App, id: &str) -> Answer<String> {
    let film = app.desk.films.get(id)?;
    if let Some(chat) = film.conversation_id {
        return Ok(chat);
    }
    let chat = app.desk.chats.create(&ConversationInput { title: Some(film.title), ..Default::default() })?;
    app.desk.films.set_chat(id, &chat.id)?;
    app.desk.hub.changed("conversations");
    Ok(chat.id)
}

async fn chat(State(app): Here, Path(id): Path<String>) -> Answer<Json<Value>> {
    Ok(Json(json!({ "conversation_id": beside(&app, &id)? })))
}

async fn view(State(app): Here, far: From, Path(id): Path<String>) -> Answer<Json<Value>> {
    shown(&app, &id, far)
}

#[derive(Deserialize)]
struct Name {
    title: String,
}

async fn rename(State(app): Here, Path(id): Path<String>, Input(name): Input<Name>) -> Answer<StatusCode> {
    app.desk.films.rename(&id, &name.title)?;
    Ok(DONE)
}

async fn remove(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.films.delete(&id)?;
    Ok(DONE)
}

async fn add(State(app): Here, Path(id): Path<String>, Input(file): Input<Found>) -> Answer<Json<Value>> {
    let (letter, said) = app.desk.add_to_film(&id, &file, "you").await?;
    Ok(Json(json!({ "file": letter, "said": said })))
}

#[derive(Deserialize)]
struct Changes {
    changes: Vec<Wish>,
}

/// The same changes that a model may ask for. All of them are one step.
async fn change(State(app): Here, Path(id): Path<String>, Input(all): Input<Changes>) -> Answer<Json<Value>> {
    Ok(Json(json!({ "said": app.desk.films.apply(&id, &all.changes, &Lines::new(), "you")? })))
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Step {
    To { n: i64 },
    By { by: i64 },
}

async fn step(State(app): Here, Path(id): Path<String>, Input(step): Input<Step>) -> Answer<StatusCode> {
    match step {
        Step::To { n } => app.desk.films.go_to(&id, n)?,
        Step::By { by } => app.desk.films.go_by(&id, by.signum())?,
    }
    Ok(DONE)
}

/// Begins with something that takes a while. How it stands is part of the view.
async fn work(State(app): Here, Path(id): Path<String>, Input(task): Input<Task>) -> Answer<StatusCode> {
    let desk = &app.desk;
    let offered = desk.folder_for_videos(&id)?;
    desk.film_work(&id, task.clone())?;
    // What the user has chosen is offered the next time.
    let mut films = desk.settings.get().films.clone();
    match task {
        Task::Words { language, .. } => films.language = language,
        Task::Export(wish) => {
            films.quality = wish.quality;
            if std::path::Path::new(&wish.folder) != offered {
                films.folder = wish.folder;
            }
        }
        _ => {}
    }
    if films != desk.settings.get().films {
        desk.settings.change(|s| s.films = films)?;
        desk.hub.changed("settings");
    }
    Ok(StatusCode::ACCEPTED)
}

async fn stop(State(app): Here, Path((id, n)): Path<(String, u64)>) -> StatusCode {
    app.desk.films.stop(&id, n);
    DONE
}

// Playing ----------------------------------------------------------------------------------------

/// The part of a file that is asked for, as "bytes=0-" or "bytes=500-999". None: all of it.
fn part(range: &str, size: u64) -> Option<(u64, u64)> {
    let (from, to) = range.trim().strip_prefix("bytes=")?.split_once('-')?;
    let (from, end) = match (from.parse::<u64>().ok(), to.parse::<u64>().ok()) {
        (Some(from), to) => (from, to.map_or(size, |t| t.saturating_add(1).min(size))),
        (None, Some(last)) => (size.saturating_sub(last), size),
        _ => return None,
    };
    (from < end).then_some((from, end))
}

/// A small copy of a file for the player of the window, which cannot send the window's token along. The address is only
/// known to whoever has opened the film.
pub async fn play(
    State(app): Here,
    Path((ticket, letter, name)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Response {
    let missing = || {
        let mut out = Response::new(Body::empty());
        *out.status_mut() = StatusCode::NOT_FOUND;
        out
    };
    let Some((path, device)) = app.desk.films.behind(&ticket, &letter, &name) else { return missing() };
    if device.is_some_and(|d| !app.devices.is_let_in(&d)) {
        return missing();
    }
    let Ok(mut file) = tokio::fs::File::open(&path).await else { return missing() };
    let Ok(size) = file.metadata().await.map(|m| m.len()) else { return missing() };
    let kind = match name.rsplit('.').next() {
        Some("mp4") => "video/mp4",
        Some("m4a") => "audio/mp4",
        Some("jpg") => "image/jpeg",
        _ => "application/octet-stream",
    };
    let asked = part(headers.get(RANGE).and_then(|v| v.to_str().ok()).unwrap_or(""), size);
    let (from, end) = asked.unwrap_or((0, size));
    if from > 0 && file.seek(SeekFrom::Start(from)).await.is_err() {
        return missing();
    }
    let body = stream::unfold((file, end - from), |(mut file, left)| async move {
        if left == 0 {
            return None;
        }
        let mut piece = vec![0; left.min(PIECE) as usize];
        match file.read(&mut piece).await {
            Ok(0) => None,
            Ok(n) => {
                piece.truncate(n);
                Some((Ok::<_, std::io::Error>(Bytes::from(piece)), (file, left - n as u64)))
            }
            Err(e) => Some((Err(e), (file, 0))),
        }
    });
    let mut out = Response::builder()
        .status(if asked.is_some() { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK })
        .header(CONTENT_TYPE, kind)
        .header(ACCEPT_RANGES, "bytes")
        .header(CONTENT_LENGTH, end - from)
        // It is made anew when the file behind it has changed.
        .header(CACHE_CONTROL, "no-cache");
    if asked.is_some() {
        out = out.header(CONTENT_RANGE, format!("bytes {from}-{}/{size}", end - 1));
    }
    out.body(Body::from_stream(body)).unwrap_or_else(|_| missing())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_may_ask_for_any_part() {
        assert_eq!(part("bytes=0-", 10), Some((0, 10)));
        assert_eq!((part("bytes=0-1", 10), part("bytes=4-99", 10)), (Some((0, 2)), Some((4, 10))));
        assert_eq!((part("bytes=-3", 10), part("bytes=10-", 10), part("", 10)), (Some((7, 10)), None, None));
    }
}
