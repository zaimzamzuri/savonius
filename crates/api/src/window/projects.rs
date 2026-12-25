//! Projects: folders with rules, notes and a search index.

use super::{Input, Words};
use crate::app::App;
use crate::oops::{Answer, Oops};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use engine::library::NoteInput;
use engine::projects::ProjectInput;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

type Here = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/projects", get(list).post(create))
        .route("/projects/{id}", get(open).patch(change).delete(remove))
        .route("/projects/{id}/files", get(files))
        .route("/projects/{id}/file", get(file))
        .route("/projects/{id}/index", post(index))
        .route("/projects/{id}/find", get(find))
        .route("/notes", get(notes).post(add_note))
        .route("/notes/{id}", patch(change_note).delete(remove_note))
}

async fn list(State(app): Here) -> Answer<Json<Value>> {
    Ok(Json(json!(app.desk.projects.list()?)))
}

async fn create(State(app): Here, Input(input): Input<ProjectInput>) -> Answer<Json<Value>> {
    let made = app.desk.projects.create(&input)?;
    app.desk.hub.changed("projects");
    // The index is made at once, so that the first question already finds something.
    read_files(&app, &made.id, false);
    Ok(Json(json!(made)))
}

async fn open(State(app): Here, Path(id): Path<String>) -> Answer<Json<Value>> {
    let p = app.desk.projects.get(&id)?;
    let (indexed, pieces) = app.desk.library.size(&id)?;
    let folder = p.workspace();
    let detected: Value = match &folder {
        Ok(w) => ["run_tests", "lint_code", "compile_project"]
            .iter()
            .map(|what| (what.to_string(), json!(tools::process::detect(w.root(), what).ok())))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        Err(_) => json!({}),
    };
    let overview = folder.as_ref().map(engine::library::overview).unwrap_or_default();
    Ok(Json(
        json!({ "project": p, "problem": folder.err(), "indexed": indexed, "pieces": pieces, "detected": detected, "overview": overview }),
    ))
}

async fn change(State(app): Here, Path(id): Path<String>, Input(input): Input<ProjectInput>) -> Answer<Json<Value>> {
    let before = app.desk.projects.get(&id)?;
    let changed = app.desk.projects.change(&id, &input)?;
    app.desk.hub.changed("projects");
    if changed.settings.no_index != before.settings.no_index {
        read_files(&app, &id, false);
    }
    Ok(Json(json!(changed)))
}

async fn remove(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    let open =
        app.runs.list(&engine::runs::RunFilter { project_id: Some(id.clone()), open: true, ..Default::default() })?;
    if open.iter().any(|r| r.status.is_active()) {
        return Err(Oops::bad("Something is still at work in this project. Stop it first."));
    }
    app.desk.forget_project(&id)?;
    for what in ["projects", "conversations", "runs"] {
        app.desk.hub.changed(what);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Place {
    #[serde(default)]
    path: String,
}

/// One level of the project's folders, without what .gitignore leaves out.
async fn files(State(app): Here, Path(id): Path<String>, Words(q): Words<Place>) -> Answer<Json<Value>> {
    let w = app.desk.projects.get(&id)?.workspace().map_err(Oops::bad)?;
    let start = w.existing(&q.path).map_err(|e| Oops::bad(e.to_string()))?;
    let mut out: Vec<(bool, String, Value)> = tools::walk(&start, Some(1), &CancellationToken::new())
        .take(3_000)
        .map(|f| {
            let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            (
                !f.is_dir,
                name.to_lowercase(),
                json!({ "name": name, "path": w.show(&f.path), "folder": f.is_dir, "size": f.size }),
            )
        })
        .collect();
    out.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    Ok(Json(out.into_iter().map(|f| f.2).collect()))
}

async fn file(State(app): Here, Path(id): Path<String>, Words(q): Words<Place>) -> Answer<Json<Value>> {
    let w = app.desk.projects.get(&id)?.workspace().map_err(Oops::bad)?;
    let path = w.existing(&q.path).map_err(|e| Oops::bad(e.to_string()))?;
    let size = std::fs::metadata(&path).map_err(store::Error::Io)?.len();
    if size > 1024 * 1024 {
        return Err(Oops::bad(format!("The file is too large to show ({}).", tools::size(size))));
    }
    let bytes = std::fs::read(&path).map_err(store::Error::Io)?;
    Ok(Json(json!({ "path": w.show(&path), "size": size, "text": tools::decode(&bytes) })))
}

/// Brings the search index up to date in the background.
fn read_files(app: &Arc<App>, id: &str, from_scratch: bool) {
    let (app, id) = (app.clone(), id.to_string());
    tokio::task::spawn_blocking(move || {
        let work = || -> store::Result<()> {
            let p = app.desk.projects.get(&id)?;
            if from_scratch || p.settings.no_index {
                app.desk.library.clear(&id)?;
            }
            if p.settings.no_index {
                return Ok(());
            }
            let w = p.workspace().map_err(store::Error::Other)?;
            app.desk.library.refresh(&id, &w, &app.stop.child_token())?;
            Ok(())
        };
        if let Err(e) = work() {
            tracing::warn!("the files of a project could not be read: {e}");
        }
        app.desk.hub.changed("projects");
    });
}

async fn index(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.projects.get(&id)?;
    read_files(&app, &id, true);
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
struct Query {
    q: String,
}

async fn find(State(app): Here, Path(id): Path<String>, Words(q): Words<Query>) -> Answer<Json<Value>> {
    Ok(Json(json!(app.desk.library.search(&id, &q.q, 20)?)))
}

// Notes ------------------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Of {
    /// Left out: notes for every conversation.
    project_id: Option<String>,
}

async fn notes(State(app): Here, Words(q): Words<Of>) -> Answer<Json<Value>> {
    Ok(Json(json!(app.desk.library.notes(q.project_id.as_deref().filter(|p| !p.is_empty()))?)))
}

#[derive(Deserialize)]
struct NewNote {
    project_id: Option<String>,
    #[serde(flatten)]
    note: NoteInput,
}

async fn add_note(State(app): Here, Input(n): Input<NewNote>) -> Answer<Json<Value>> {
    let note = app.desk.library.add_note(n.project_id.as_deref().filter(|p| !p.is_empty()), &n.note, "you")?;
    app.desk.hub.changed("notes");
    Ok(Json(json!(note)))
}

async fn change_note(State(app): Here, Path(id): Path<String>, Input(n): Input<NoteInput>) -> Answer<Json<Value>> {
    let note = app.desk.library.change_note(&id, &n)?;
    app.desk.hub.changed("notes");
    Ok(Json(json!(note)))
}

async fn remove_note(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.library.remove_note(&id)?;
    app.desk.hub.changed("notes");
    Ok(StatusCode::NO_CONTENT)
}
