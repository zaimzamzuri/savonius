//! Copies of everything, the way back, and all chats as text.

use super::{Input, Words};
use crate::app::App;
use crate::oops::{Answer, Oops};
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use domain::ids::new_id;
use engine::backup::{self, Backup, Why};
use engine::export::Chats;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::AsyncWriteExt;

type Here = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/backups", get(list).delete(remove))
        .route("/backups/{name}", put(take_in))
        .route("/backups/restore", post(bring_back))
        .route("/backup", post(make))
        .route("/conversations/export", get(export))
}

/// Reads and copies files, which other answers must not wait for.
async fn apart<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Answer<T> {
    tokio::task::spawn_blocking(work).await.map_err(|e| Oops::bad(e.to_string()))
}

async fn all(app: &Arc<App>) -> Answer<Vec<Backup>> {
    let (data, folder) = (app.desk.data.clone(), app.backups());
    apart(move || backup::list(&data, &folder)).await
}

async fn list(State(app): Here) -> Answer<Json<Value>> {
    Ok(Json(json!({ "folder": app.backups(), "items": all(&app).await? })))
}

async fn make(State(app): Here) -> Answer<Json<Backup>> {
    Ok(Json(app.back_up(Why::You).await?))
}

#[derive(Deserialize)]
struct Which {
    path: PathBuf,
}

/// Only files from the list. This is not a way to delete anything else.
async fn remove(State(app): Here, Words(which): Words<Which>) -> Answer<StatusCode> {
    let known = all(&app).await?;
    let Some(found) = known.iter().find(|b| b.path == which.path) else {
        return Err(Oops::missing("This backup is no longer there."));
    };
    std::fs::remove_file(&found.path).map_err(|e| Oops::bad(format!("It could not be deleted: {e}")))?;
    app.desk.hub.changed("backups");
    Ok(StatusCode::NO_CONTENT)
}

/// Takes in a file from elsewhere, for example from another computer, and puts it beside the others.
async fn take_in(State(app): Here, Path(name): Path<String>, body: Body) -> Answer<Json<Backup>> {
    let folder = backup::usual_folder(&app.desk.data);
    let part = folder.join(format!("{}.part", new_id("backup")));
    let taken = async {
        let own = |e: std::io::Error| Oops::bad(format!("The file could not be kept: {e}"));
        tokio::fs::create_dir_all(&folder).await.map_err(own)?;
        let mut file = tokio::fs::File::create(&part).await.map_err(own)?;
        let mut pieces = body.into_data_stream();
        while let Some(piece) = pieces.next().await {
            let piece = piece.map_err(|e| Oops::bad(format!("The file did not arrive completely: {e}")))?;
            file.write_all(&piece).await.map_err(own)?;
        }
        file.sync_all().await.map_err(own)?;
        drop(file);
        let (data, part) = (app.desk.data.clone(), part.clone());
        Ok(apart(move || backup::take_in(&data, &part, &name)).await??)
    };
    let taken: Answer<Backup> = taken.await;
    if taken.is_err() {
        let _ = tokio::fs::remove_file(&part).await;
    }
    app.desk.hub.changed("backups");
    taken.map(Json)
}

/// The copy takes the place of what is here now, at the next start. The desktop app starts again by itself.
async fn bring_back(State(app): Here, Input(which): Input<Which>) -> Answer<Json<Value>> {
    if app.runs.at_work() > 0 || app.bench.at_work() {
        return Err(Oops::bad("Something is still at work. Stop it first."));
    }
    let data = app.desk.data.clone();
    let found = apart(move || backup::plan(&data, &which.path)).await??;
    tracing::info!("the backup {} will be brought back at the next start", found.name);
    Ok(Json(json!({ "restarts": app.shell.restart(), "backup": found })))
}

async fn export(State(app): Here) -> Answer<Response> {
    let pieces = Chats::new(app.desk.clone())?.map(|piece| piece.map_err(std::io::Error::other));
    let mut response = Body::from_stream(futures_util::stream::iter(pieces)).into_response();
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    headers.insert(CONTENT_DISPOSITION, HeaderValue::from_static("attachment; filename=\"chats.zip\""));
    Ok(response)
}
