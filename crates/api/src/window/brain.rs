//! The Brain: the notes of the user, of models, and what the app has learned by itself.

use super::chat::download;
use super::voice::{MEANING, bring, models_for};
use super::{Input, Words};
use crate::app::App;
use crate::oops::{Answer, Oops};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use domain::brand::brand;
use engine::brain::carry::{self, Choice, Preview, Sum};
use engine::brain::{Filter, Note, NoteInput, YOU};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

type Here = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/brain", get(page))
        .route("/brain/export", get(export))
        .route("/brain/read", post(preview))
        .route("/brain/import", post(import))
        .route("/brain/meaning", get(meaning).post(bring_meaning))
        .route("/notes", get(notes).post(add))
        .route("/notes/many", post(many))
        .route("/notes/{id}", patch(change).delete(remove))
}

async fn page(State(app): Here, Words(q): Words<Filter>) -> Answer<Json<Value>> {
    Ok(Json(app.desk.brain.page(&q)?))
}

/// The small model that finds by meaning, where it is, and how many notes have their numbers already.
async fn meaning(State(app): Here) -> Answer<Json<Value>> {
    let mut out = models_for(&app, &MEANING).await;
    let (notes, ready) = app.desk.brain.understood()?;
    out["works"] = json!(app.desk.finds_by_meaning());
    out["notes"] = json!({ "all": notes, "ready": ready });
    Ok(Json(out))
}

/// One click brings it, with llama.cpp if that is missing.
async fn bring_meaning(State(app): Here) -> Answer<StatusCode> {
    let view = models_for(&app, &MEANING).await;
    let model = view["finds"].as_str().map(str::to_string);
    bring(&app, &MEANING, &Vec::from_iter(model)).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Export {
    /// Left out: everything. Empty: what holds everywhere.
    project_id: Option<String>,
    #[serde(default)]
    private: bool,
}

async fn export(State(app): Here, Words(q): Words<Export>) -> Answer<Response> {
    let file = app.desk.brain.export(q.project_id.as_deref(), q.private)?;
    let day = file.made_at.chars().take(10).collect::<String>();
    let name = format!("{}-brain-{day}.json", brand().name.to_lowercase());
    let text = serde_json::to_vec_pretty(&file).map_err(store::Error::Json)?;
    Ok(download(text, "application/json", &name))
}

/// What is in a file, before anything of it comes in.
async fn preview(State(app): Here, bytes: Bytes) -> Answer<Json<Preview>> {
    Ok(Json(app.desk.brain.preview(&carry::read(&bytes)?)?))
}

#[derive(Deserialize)]
struct Import {
    file: Value,
    #[serde(flatten)]
    choice: Choice,
}

async fn import(State(app): Here, Input(i): Input<Import>) -> Answer<Json<Sum>> {
    let sum = app.desk.brain.import(&carry::of(i.file)?, &i.choice)?;
    app.desk.hub.changed("notes");
    Ok(Json(sum))
}

#[derive(Deserialize)]
struct Of {
    /// Left out: notes for every conversation.
    project_id: Option<String>,
}

async fn notes(State(app): Here, Words(q): Words<Of>) -> Answer<Json<Vec<Note>>> {
    Ok(Json(app.desk.brain.notes(q.project_id.as_deref().filter(|p| !p.is_empty()))?))
}

/// What somebody writes on the page is their own word, so it counts at once.
async fn add(State(app): Here, Input(n): Input<NoteInput>) -> Answer<Json<Note>> {
    let new = Note {
        project_id: n.project_id.filter(|p| !p.is_empty()),
        kind: n.kind.unwrap_or_default(),
        text: n.text.unwrap_or_default(),
        source: YOU.into(),
        pinned: n.pinned.unwrap_or_default(),
        private: n.private.unwrap_or_default(),
        ..Default::default()
    };
    let note = app.desk.brain.add(new)?;
    app.desk.hub.changed("notes");
    Ok(Json(note))
}

async fn change(State(app): Here, Path(id): Path<String>, Input(n): Input<NoteInput>) -> Answer<Json<Note>> {
    let note = app.desk.brain.change(&id, &n)?;
    app.desk.hub.changed("notes");
    Ok(Json(note))
}

async fn remove(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.brain.remove(&id)?;
    app.desk.hub.changed("notes");
    Ok(StatusCode::NO_CONTENT)
}

/// The same change for several notes, or an end to all of them.
#[derive(Deserialize)]
struct Many {
    ids: Vec<String>,
    #[serde(default)]
    remove: bool,
    #[serde(default)]
    change: NoteInput,
}

async fn many(State(app): Here, Input(m): Input<Many>) -> Answer<Json<Value>> {
    if m.change.text.is_some() {
        return Err(Oops::bad("Several notes cannot get the same text."));
    }
    let mut n = 0;
    for id in &m.ids {
        // One that is gone in the meantime is no reason to leave the others as they are.
        if m.remove {
            app.desk.brain.remove(id)?;
            n += 1;
        } else if app.desk.brain.has(id)? {
            app.desk.brain.change(id, &m.change)?;
            n += 1;
        }
    }
    app.desk.hub.changed("notes");
    Ok(Json(json!({ "changed": n })))
}
