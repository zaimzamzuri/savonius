//! Tool servers the user adds. The engine keeps the rules: nothing of a server runs before a yes to exactly what it is.

use super::Input;
use crate::app::App;
use crate::oops::{Answer, Oops};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use engine::paste;
use engine::servers::{Server, ServerInput, Servers};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

type Here = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/servers", get(list).post(add))
        .route("/servers/read", post(read))
        .route("/servers/{id}", patch(change).delete(remove))
        .route("/servers/{id}/approve", post(approve))
        .route("/servers/{id}/refresh", post(refresh))
        .route("/servers/{id}/accept", post(accept))
        .route("/servers/{id}/stop", post(stop))
        .route("/servers/{id}/log", get(log))
}

/// The first start of a server may take minutes, because it downloads itself. A window that is closed in the meantime
/// must not cut that off in the middle.
async fn at_ease<F, Fut>(app: &Arc<App>, work: F) -> Answer<Json<Value>>
where
    F: FnOnce(Arc<Servers>) -> Fut,
    Fut: Future<Output = store::Result<Server>> + Send + 'static,
{
    let servers = app.desk.servers.clone();
    let done = tokio::spawn(work(servers.clone())).await;
    let server = done.map_err(|e| Oops::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))??;
    Ok(Json(servers.look(&server)))
}

async fn list(State(app): Here) -> Json<Value> {
    Json(json!(app.desk.servers.looks()))
}

async fn add(State(app): Here, Input(input): Input<ServerInput>) -> Answer<Json<Value>> {
    let server = app.desk.servers.add(input)?;
    Ok(Json(app.desk.servers.look(&server)))
}

#[derive(Deserialize)]
struct Pasted {
    text: String,
}

/// Only reads the text. Nothing is stored or started.
async fn read(Input(p): Input<Pasted>) -> Answer<Json<Value>> {
    Ok(Json(json!(paste::read(&p.text).map_err(Oops::bad)?)))
}

async fn change(State(app): Here, Path(id): Path<String>, Input(input): Input<ServerInput>) -> Answer<Json<Value>> {
    at_ease(&app, |s| async move { s.change(&id, input).await }).await
}

async fn remove(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.servers.remove(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Yes {
    /// What the user looked at.
    hash: String,
}

async fn approve(State(app): Here, Path(id): Path<String>, Input(yes): Input<Yes>) -> Answer<Json<Value>> {
    at_ease(&app, |s| async move { s.approve(&id, &yes.hash).await }).await
}

async fn refresh(State(app): Here, Path(id): Path<String>) -> Answer<Json<Value>> {
    at_ease(&app, |s| async move { s.refresh(&id).await }).await
}

async fn accept(State(app): Here, Path(id): Path<String>) -> Answer<Json<Value>> {
    let server = app.desk.servers.accept(&id)?;
    Ok(Json(app.desk.servers.look(&server)))
}

async fn stop(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.servers.stop(&id).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn log(State(app): Here, Path(id): Path<String>) -> Json<Value> {
    Json(json!({ "text": app.desk.servers.log(&id) }))
}
