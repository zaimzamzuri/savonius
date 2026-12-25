//! Jobs that start by themselves, as the user has planned them.

use super::Input;
use crate::app::App;
use crate::oops::{Answer, Oops};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use domain::when::{When, here};
use engine::planned::{PlannedInput, Planner, Shown};
use engine::runs::Run;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

type Here = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/planned", get(list).post(add))
        .route("/planned/next", post(next))
        .route("/planned/{id}", patch(change).delete(remove))
        .route("/planned/{id}/run", post(run))
}

/// None of this happens while a job is starting, and that may take as long as a look through a large folder.
async fn aside<T: Send + 'static>(
    app: Arc<App>,
    work: impl FnOnce(&Planner) -> store::Result<T> + Send + 'static,
) -> Answer<T> {
    let done = tokio::task::spawn_blocking(move || work(&app.planned));
    Ok(done.await.map_err(|e| Oops::bad(e.to_string()))??)
}

/// All of them, with the time zone by whose clock they start. The window may be on a telephone in another one.
async fn list(State(app): Here) -> Answer<Json<Value>> {
    Ok(Json(json!({ "zone": here().iana_name(), "jobs": app.planned.list()? })))
}

async fn add(State(app): Here, Input(new): Input<PlannedInput>) -> Answer<Json<Shown>> {
    aside(app, move |p| p.save(None, &new)).await.map(Json)
}

async fn change(State(app): Here, Path(id): Path<String>, Input(new): Input<PlannedInput>) -> Answer<Json<Shown>> {
    aside(app, move |p| p.save(Some(&id), &new)).await.map(Json)
}

async fn remove(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    aside(app, move |p| p.remove(&id)).await.map(|()| StatusCode::NO_CONTENT)
}

/// Now, and at its time as well.
async fn run(State(app): Here, Path(id): Path<String>) -> Answer<Json<Run>> {
    aside(app, move |p| p.start_now(&id)).await.map(Json)
}

#[derive(Deserialize)]
struct Wish {
    when: When,
}

/// When it would start, while the user is still filling it in.
async fn next(State(app): Here, Input(wish): Input<Wish>) -> Json<Value> {
    let now = app.desk.clock.now();
    let problem = wish.when.check().err();
    let next = if problem.is_none() { wish.when.some(now, now, &here(), 3) } else { vec![] };
    Json(json!({ "next": next, "problem": problem }))
}
