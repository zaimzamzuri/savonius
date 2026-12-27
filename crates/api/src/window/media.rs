//! Pictures, videos, music, sounds and spoken texts: what can make them, making them, and the gallery. Whatever begins or ends
//! is told as an event "media", how far it is as "making", and what is on its way for a model as "local".

use super::{Input, Words};
use crate::app::App;
use crate::oops::{Answer, Oops};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use engine::media::{Filter, Keep, Side, Source, Wish, comfy_address};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

type Here = State<Arc<App>>;
const DONE: StatusCode = StatusCode::NO_CONTENT;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/media", get(view))
        .route("/media/pieces", get(list).post(make))
        .route("/media/pieces/{id}", get(one).delete(remove))
        .route("/media/pieces/{id}/stop", post(stop))
        .route("/media/pieces/{id}/preview", get(preview))
        .route("/media/models/{id}", post(set_up).delete(delete_model))
        .route("/media/engines/{side}", post(install).delete(uninstall))
        .route("/media/engines/{side}/stop", post(stop_installing))
        .route("/media/comfy", get(comfy).post(comfy_at))
        .route("/media/comfy/runs", get(comfy_runs))
        .route("/media/comfy/read", post(comfy_read))
        .route("/media/flows", post(keep_flow))
        .route("/media/flows/{id}", get(flow).delete(drop_flow))
}

async fn view(State(app): Here) -> Answer<Json<Value>> {
    Ok(Json(app.desk.media.view().await?))
}

async fn list(State(app): Here, Words(q): Words<Filter>) -> Answer<Json<Value>> {
    Ok(Json(json!(app.desk.media.list(&q)?)))
}

async fn make(State(app): Here, Input(wish): Input<Wish>) -> Answer<Json<Value>> {
    Ok(Json(json!(app.desk.media.make(&wish).await?)))
}

async fn one(State(app): Here, Path(id): Path<String>) -> Answer<Json<Value>> {
    Ok(Json(json!(app.desk.media.piece(&id)?)))
}

async fn remove(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.media.delete(&id)?;
    Ok(DONE)
}

async fn stop(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.media.stop(&id)?;
    Ok(DONE)
}

/// What there is of a picture so far.
async fn preview(State(app): Here, Path(id): Path<String>) -> Answer<Response> {
    let shown = app.desk.media.preview(&id).ok_or_else(|| Oops::missing("preview"))?;
    // ComfyUI paints in another format than our own program.
    let kind = match shown.as_slice() {
        [0xff, 0xd8, ..] => "image/jpeg",
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        _ => "image/webp",
    };
    Ok(([(CONTENT_TYPE, kind), (CACHE_CONTROL, "no-store")], shown).into_response())
}

/// Brings everything that this model needs.
async fn set_up(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.media.set_up(&id).await?;
    Ok(DONE)
}

async fn delete_model(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.media.delete_model(&id).await?;
    Ok(DONE)
}

#[derive(Deserialize)]
struct Engine {
    /// "auto", or the id of a build. Left out: as it is set.
    build: Option<String>,
}

async fn install(State(app): Here, Path(side): Path<Side>, Input(wish): Input<Engine>) -> Answer<StatusCode> {
    let media = &app.desk.media;
    if let Some(build) = wish.build {
        if build != "auto" && !media.knows_build(side, &build) {
            return Err(Oops::bad("There is no such version of this program."));
        }
        app.desk.settings.change(|s| s.media.choose(side, build))?;
        app.desk.hub.changed("settings");
    }
    media.install(side)?;
    Ok(DONE)
}

async fn uninstall(State(app): Here, Path(side): Path<Side>) -> Answer<StatusCode> {
    if side == Side::Films && app.desk.films.is_at_work() {
        return Err(Oops::new(
            StatusCode::CONFLICT,
            "refused",
            "Something is still being done for a video. Stop that first.",
        ));
    }
    app.desk.media.uninstall(side).await?;
    Ok(DONE)
}

async fn stop_installing(State(app): Here, Path(side): Path<Side>) -> StatusCode {
    app.desk.media.stop_installing(side);
    DONE
}

// The user's own ComfyUI ----------------------------------------------------------------------------

/// Whether it is there right now.
async fn comfy(State(app): Here) -> Json<Value> {
    Json(app.desk.media.comfy_view().await)
}

#[derive(Deserialize)]
struct Place {
    address: String,
}

async fn comfy_at(State(app): Here, Input(place): Input<Place>) -> Answer<Json<Value>> {
    let address = comfy_address(&place.address)?;
    app.desk.settings.change(|s| s.media.comfy = address)?;
    app.desk.hub.changed("settings");
    Ok(Json(app.desk.media.comfy_view().await))
}

/// What it has made since it was started.
async fn comfy_runs(State(app): Here) -> Answer<Json<Value>> {
    Ok(Json(json!(app.desk.media.comfy_runs().await?)))
}

/// What can be set in a workflow, before it is taken over.
async fn comfy_read(State(app): Here, Input(from): Input<Source>) -> Answer<Json<Value>> {
    Ok(Json(app.desk.media.read_flow(&from).await?))
}

async fn keep_flow(State(app): Here, Input(wish): Input<Keep>) -> Answer<Json<Value>> {
    Ok(Json(json!({ "id": app.desk.media.keep_flow(wish)? })))
}

async fn flow(State(app): Here, Path(id): Path<String>) -> Answer<Json<Value>> {
    Ok(Json(app.desk.media.flow_view(&id)?))
}

async fn drop_flow(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.media.drop_flow(&id)?;
    Ok(DONE)
}
