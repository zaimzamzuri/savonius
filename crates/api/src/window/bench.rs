//! The Benchmarks page. The engine keeps the rules: free routes only, and a budget of its own.

use super::{Input, Words};
use crate::app::App;
use crate::oops::Answer;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use engine::bench::{Plan, Wish};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

type Here = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/benchmarks", get(board))
        .route("/benchmarks/plan", post(plan))
        .route("/benchmarks/run", post(run))
        .route("/benchmarks/stop", post(stop))
        .route("/benchmarks/results", get(results).delete(forget))
}

async fn board(State(app): Here) -> Answer<Json<Value>> {
    Ok(Json(app.bench.board()?))
}

/// What a start would ask and leave out. Nothing is sent.
async fn plan(State(app): Here, Input(wish): Input<Wish>) -> Answer<Json<Plan>> {
    Ok(Json(app.bench.plan(&wish)?))
}

async fn run(State(app): Here, Input(wish): Input<Wish>) -> Answer<Json<Value>> {
    Ok(Json(json!({ "id": app.bench.start(&wish)? })))
}

async fn stop(State(app): Here) -> StatusCode {
    app.bench.stop();
    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
struct Which {
    route_id: String,
    test: String,
}

async fn results(State(app): Here, Words(w): Words<Which>) -> Answer<Json<Value>> {
    Ok(Json(app.bench.results(&w.route_id, &w.test)?))
}

#[derive(Deserialize)]
struct Whose {
    /// Without it, all results go.
    route_id: Option<String>,
}

async fn forget(State(app): Here, Words(w): Words<Whose>) -> Answer<StatusCode> {
    app.bench.forget(w.route_id.as_deref())?;
    Ok(StatusCode::NO_CONTENT)
}
