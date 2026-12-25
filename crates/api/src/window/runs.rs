//! Runs: what is at work, what it did, and the buttons to stop it, go on, or take something back.

use super::{Input, Words};
use crate::app::App;
use crate::oops::{Answer, Oops};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use domain::task::Mode;
use engine::runs::{Ask, Run, RunFilter};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

type Here = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/runs", get(list).post(start))
        .route("/runs/{id}", get(detail).delete(remove))
        .route("/runs/{id}/cancel", post(cancel))
        .route("/runs/{id}/pause", post(pause))
        .route("/runs/{id}/resume", post(resume))
        .route("/runs/{id}/model", post(change_model))
        .route("/runs/{id}/events", get(events))
        .route("/tasks/{id}/retry", post(retry))
        .route("/executions/{id}/undo", post(undo))
        .route("/executions/{id}/redo", post(redo))
}

async fn list(State(app): Here, Words(f): Words<RunFilter>) -> Answer<Json<Vec<Run>>> {
    Ok(Json(app.runs.list(&f)?))
}

/// The same as a question in a chat, for work that is given to a team from the page of runs.
async fn start(State(app): Here, Input(ask): Input<Ask>) -> Answer<Json<Run>> {
    let mode = Some(ask.mode.unwrap_or(Mode::DeepWork));
    Ok(Json(app.runs.ask(&Ask { mode, ..ask })?))
}

async fn detail(State(app): Here, Path(id): Path<String>) -> Answer<Json<Value>> {
    Ok(Json(app.runs.detail(&id)?))
}

async fn remove(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.runs.remove(&id)?;
    app.desk.hub.changed("runs");
    Ok(StatusCode::NO_CONTENT)
}

async fn cancel(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.runs.stop(&id)?;
    Ok(StatusCode::ACCEPTED)
}

async fn pause(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.runs.pause(&id)?;
    Ok(StatusCode::ACCEPTED)
}

async fn resume(State(app): Here, Path(id): Path<String>) -> Answer<Json<Run>> {
    Ok(Json(app.runs.resume(&id)?))
}

#[derive(Deserialize)]
struct Pick {
    /// None: the app chooses.
    route_id: Option<String>,
}

/// Another model carries on from the next step.
async fn change_model(State(app): Here, Path(id): Path<String>, Input(pick): Input<Pick>) -> Answer<Json<Run>> {
    let route = pick.route_id.as_deref().filter(|r| !r.is_empty());
    Ok(Json(app.runs.change_model(&id, route)?))
}

#[derive(Deserialize)]
struct After {
    #[serde(default)]
    after: i64,
}

async fn events(State(app): Here, Path(id): Path<String>, Words(q): Words<After>) -> Answer<Json<Value>> {
    app.runs.get(&id)?;
    Ok(Json(json!(app.desk.hub.history(&id, q.after)?)))
}

async fn retry(State(app): Here, Path(id): Path<String>) -> Answer<Json<Run>> {
    Ok(Json(app.runs.retry_task(&id)?))
}

/// Puts back what one tool call changed, if nothing else has touched the files since.
async fn undo(State(app): Here, Path(id): Path<String>) -> Answer<Json<Value>> {
    turn(&app, &id, true)
}

/// Does again what was taken back.
async fn redo(State(app): Here, Path(id): Path<String>) -> Answer<Json<Value>> {
    turn(&app, &id, false)
}

fn turn(app: &App, id: &str, back: bool) -> Answer<Json<Value>> {
    let desk = &app.desk;
    let project: Option<Option<String>> = desk.db.read(|c| {
        store::optional(c.query_row("SELECT coalesce(e.project_id, r.project_id) FROM tool_executions e LEFT JOIN runs r ON r.id = e.run_id WHERE e.id = ?1", [id], |r| r.get(0)))
    })?;
    let project = project.flatten().ok_or_else(|| Oops::missing("This change is no longer known."))?;
    let w = desk.projects.get(&project)?.workspace().map_err(Oops::bad)?;
    let files = if back { desk.toolbox.undo(id, &w)? } else { desk.toolbox.redo(id, &w)? };
    desk.hub.changed("runs");
    desk.hub.changed("conversations");
    Ok(Json(json!({ "files": files })))
}
