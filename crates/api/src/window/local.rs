//! What the page My PCs asks about this computer: the program that runs models here, the models in the folder, and what is
//! still on its way. When this computer helps another one, that one asks the same.

use super::{Input, Words};
use crate::app::App;
use crate::oops::{Answer, Oops};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use engine::local_models::{Goal, Runs, Tuning, Wish};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

type Here = State<Arc<App>>;

const DONE: StatusCode = StatusCode::NO_CONTENT;

// The names of models hold signs that mean something in an address, so they stand in the body.
pub fn routes() -> Router<Arc<App>> {
    everywhere().route("/local/models", patch(change))
}

/// What works in the same way for the main PC, when this one helps another.
pub fn everywhere() -> Router<Arc<App>> {
    Router::new()
        .route("/local", get(view))
        .route("/local/look", post(look))
        .route("/local/engine", post(install).delete(uninstall))
        .route("/local/engine/stop", post(stop_installing))
        .route("/local/search", get(search))
        .route("/local/repo", get(repo))
        .route("/local/downloads", post(order))
        .route("/local/downloads/{id}", delete(give_up))
        .route("/local/downloads/{id}/stop", post(stop_download))
        .route("/local/downloads/{id}/resume", post(resume_download))
        .route("/local/models/start", post(start))
        .route("/local/models/stop", post(stop))
        .route("/local/models/delete", post(remove))
        .route("/local/optimize", post(optimize).delete(stop_optimizing))
        .route("/local/log", get(log))
}

/// Everything the page shows. What takes longer goes on by itself, and every change is told as an event "local".
async fn view(State(app): Here) -> Json<Value> {
    Json(app.desk.local.view().await)
}

/// The user put files into the folder, or wants to know what is free now.
async fn look(State(app): Here) -> StatusCode {
    app.desk.local.machine(true).await;
    app.desk.local.look().await;
    DONE
}

#[derive(Deserialize)]
struct Engine {
    /// "auto", or the id of a build of llama.cpp. Left out: as it is set.
    build: Option<String>,
}

/// Which of the two programs is meant. Left out: llama.cpp.
#[derive(Deserialize)]
struct Which {
    #[serde(default)]
    runs: Runs,
}

async fn install(State(app): Here, Words(w): Words<Which>, Input(wish): Input<Engine>) -> Answer<StatusCode> {
    let local = &app.desk.local;
    if let Some(build) = wish.build {
        if build != "auto" && !local.knows_build(&build) {
            return Err(Oops::bad("There is no such llama.cpp."));
        }
        app.desk.settings.change(|s| s.local.build = build)?;
        app.desk.hub.changed("settings");
    }
    local.install(w.runs)?;
    Ok(DONE)
}

async fn stop_installing(State(app): Here, Words(w): Words<Which>) -> StatusCode {
    app.desk.local.stop_installing(w.runs);
    DONE
}

async fn uninstall(State(app): Here, Words(w): Words<Which>) -> Answer<StatusCode> {
    app.desk.local.uninstall(w.runs).await?;
    Ok(DONE)
}

#[derive(Deserialize)]
struct Search {
    q: String,
    #[serde(default)]
    runs: Runs,
}

async fn search(State(app): Here, Words(s): Words<Search>) -> Answer<Json<Value>> {
    Ok(Json(json!(app.desk.local.search(&s.q, s.runs).await?)))
}

#[derive(Deserialize)]
struct Repo {
    name: String,
}

async fn repo(State(app): Here, Words(r): Words<Repo>) -> Answer<Json<Value>> {
    Ok(Json(app.desk.local.page_of(&r.name).await?))
}

async fn order(State(app): Here, Input(wish): Input<Wish>) -> Answer<Json<Value>> {
    Ok(Json(json!(app.desk.local.order(&wish).await?)))
}

async fn stop_download(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.local.stop_download(&id)?;
    Ok(DONE)
}

async fn resume_download(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.local.resume_download(&id)?;
    Ok(DONE)
}

async fn give_up(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.local.give_up_download(&id).await?;
    Ok(DONE)
}

#[derive(Deserialize)]
struct One {
    id: String,
}

#[derive(Deserialize)]
pub struct Change {
    pub id: String,
    pub tuning: Tuning,
}

async fn change(State(app): Here, Input(c): Input<Change>) -> Answer<StatusCode> {
    app.desk.local.change(&c.id, c.tuning)?;
    Ok(DONE)
}

#[derive(Deserialize)]
struct Begin {
    id: String,
    /// The user knows that it looks too large.
    #[serde(default)]
    anyway: bool,
}

async fn start(State(app): Here, Input(b): Input<Begin>) -> Answer<StatusCode> {
    app.desk.local.start(&b.id, b.anyway)?;
    Ok(DONE)
}

async fn stop(State(app): Here, Input(one): Input<One>) -> StatusCode {
    app.desk.local.stop(&one.id);
    DONE
}

async fn remove(State(app): Here, Input(one): Input<One>) -> Answer<StatusCode> {
    app.desk.local.delete(&one.id).await?;
    Ok(DONE)
}

#[derive(Deserialize)]
struct Optimize {
    id: String,
    #[serde(default)]
    goal: Goal,
}

async fn optimize(State(app): Here, Input(o): Input<Optimize>) -> Answer<StatusCode> {
    app.desk.local.optimize(&o.id, o.goal)?;
    Ok(DONE)
}

async fn stop_optimizing(State(app): Here) -> StatusCode {
    app.desk.local.stop_optimizing();
    DONE
}

async fn log(State(app): Here, Words(one): Words<One>) -> Answer<Json<Value>> {
    let text = app.desk.local.log(&one.id);
    Ok(Json(json!({ "text": text.ok_or_else(|| Oops::missing("This model is not in memory."))? })))
}
