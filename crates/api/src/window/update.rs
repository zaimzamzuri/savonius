//! New versions of the app.

use crate::app::App;
use crate::oops::{Answer, Oops};
use crate::update::Updates;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;
use std::sync::Arc;

type Here = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/update", get(view).post(install).delete(stop))
        .route("/update/look", post(look))
        .route("/update/seen", post(seen))
}

async fn view(State(app): Here) -> Json<Value> {
    Json(app.updates.view(app.shell.cannot_update(), &app.at_work()))
}

async fn look(State(app): Here) -> Answer<Json<Value>> {
    let work = tokio::spawn({
        let app = app.clone();
        // On its own, so that it comes to an end even if the window is gone before.
        async move { app.updates.look(&app).await }
    });
    let failed = |e: String| Oops::new(StatusCode::SERVICE_UNAVAILABLE, "failed", e);
    work.await.map_err(|e| failed(e.to_string()))?.map_err(failed)?;
    Ok(view(State(app)).await)
}

async fn install(State(app): Here) -> Answer<StatusCode> {
    Updates::install(&app).map_err(|e| Oops::new(StatusCode::CONFLICT, "refused", e))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn stop(State(app): Here) -> StatusCode {
    app.updates.stop();
    StatusCode::NO_CONTENT
}

async fn seen(State(app): Here) -> StatusCode {
    app.updates.seen();
    app.desk.hub.changed("update");
    StatusCode::NO_CONTENT
}
