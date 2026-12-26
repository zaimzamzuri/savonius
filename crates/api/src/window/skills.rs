//! Skills: the user's own ones, what comes in and goes out, and those that lie in projects.

use super::chat::download;
use super::{Input, Words};
use crate::app::App;
use crate::oops::{Answer, Oops};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use engine::desk::Desk;
use engine::skills::carry::{Found, Source};
use engine::skills::{self, Skill};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

type Here = State<Arc<App>>;

/// Every word can be the name of a skill, so none of the other addresses may look like one.
pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/skills", get(list).post(add))
        .route("/skills/own/{name}", get(open).patch(change).delete(remove))
        .route("/skills/usable", get(usable))
        .route("/skills/read", post(read))
        .route("/skills/bring", post(bring))
        .route("/skills/export", get(export))
        .route("/projects/{id}/skills", get(of_project))
        .route("/projects/{id}/skills/{name}", get(open_there).put(allow))
}

/// Each of these reads or writes whole folders.
async fn aside<T: Send + 'static>(app: &App, work: impl FnOnce(&Desk) -> Answer<T> + Send + 'static) -> Answer<T> {
    let desk = app.desk.clone();
    tokio::task::spawn_blocking(move || work(&desk)).await.map_err(|e| Oops::bad(e.to_string()))?
}

/// With its instructions, which a list leaves out.
#[derive(Serialize)]
struct Whole {
    #[serde(flatten)]
    skill: Skill,
    text: String,
    warnings: Vec<String>,
}

impl Whole {
    fn of(skill: Skill, warnings: Vec<String>) -> Json<Self> {
        Json(Self { text: skill.text.clone(), skill, warnings })
    }
}

async fn list(State(app): Here) -> Answer<Json<Value>> {
    aside(&app, |desk| Ok(Json(json!({ "skills": desk.skills.own(), "folder": desk.skills.folder() })))).await
}

async fn add(State(app): Here, Input(new): Input<skills::Input>) -> Answer<Json<Whole>> {
    let made = aside(&app, move |desk| Ok(desk.skills.save(None, &new)?)).await?;
    app.desk.hub.changed("skills");
    Ok(Whole::of(made, vec![]))
}

async fn open(State(app): Here, Path(name): Path<String>) -> Answer<Json<Whole>> {
    aside(&app, move |desk| Ok(Whole::of(desk.skills.get(&name)?, vec![]))).await
}

#[derive(Deserialize)]
struct Change {
    on: Option<bool>,
    #[serde(flatten)]
    input: skills::Input,
}

async fn change(State(app): Here, Path(name): Path<String>, Input(c): Input<Change>) -> Answer<Json<Whole>> {
    let changed = aside(&app, move |desk| {
        let new = c.input != skills::Input::default();
        let skill = if new { desk.skills.save(Some(&name), &c.input)? } else { desk.skills.get(&name)? };
        Ok(if let Some(on) = c.on { desk.skills.switch(&skill.name, on)? } else { skill })
    })
    .await?;
    app.desk.hub.changed("skills");
    Ok(Whole::of(changed, vec![]))
}

async fn remove(State(app): Here, Path(name): Path<String>) -> Answer<StatusCode> {
    aside(&app, move |desk| Ok(desk.skills.remove(&name)?)).await?;
    app.desk.hub.changed("skills");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Of {
    #[serde(default)]
    project_id: String,
}

/// Those that a question can call, for the list behind a "/". `waiting`: so many of the project have no yes yet.
async fn usable(State(app): Here, Words(q): Words<Of>) -> Answer<Json<Value>> {
    aside(&app, move |desk| {
        let id = Some(q.project_id).filter(|p| !p.is_empty());
        let project = id.map(|id| desk.projects.get(&id)).transpose()?;
        let there = project.as_ref().map(|p| desk.skills.of_project(p)).transpose()?.unwrap_or_default();
        let waiting = there.iter().filter(|s| !s.on && s.problem.is_none()).count();
        let all = desk.skills.usable(project.as_ref(), true)?;
        let all: Vec<Value> = all
            .iter()
            .map(|s| json!({ "name": s.name, "about": s.about, "by_hand": s.by_hand, "place": s.place }))
            .collect();
        Ok(Json(json!({ "skills": all, "waiting": waiting })))
    })
    .await
}

// What comes in, and what goes out ----------------------------------------------------------------

/// Where other programs keep the skills of somebody who works with them.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Program {
    Claude,
    Agents,
}

/// Where skills come from: a file that was sent here before, a folder of this computer, or the one of another program.
#[derive(Deserialize)]
struct From {
    file: Option<String>,
    folder: Option<PathBuf>,
    program: Option<Program>,
}

impl From {
    fn with<T>(&self, desk: &Desk, work: impl FnOnce(&Source) -> store::Result<T>) -> Answer<T> {
        if let Some(id) = &self.file {
            let (info, bytes) = (desk.shelf.get(id)?, desk.shelf.bytes(id)?);
            return Ok(work(&Source::File { name: &info.name, bytes: &bytes })?);
        }
        let home = std::env::home_dir().unwrap_or_default();
        let folder = match self.program {
            Some(Program::Claude) => home.join(".claude").join("skills"),
            Some(Program::Agents) => home.join(".agents").join("skills"),
            None => self.folder.clone().unwrap_or_default(),
        };
        if !folder.is_absolute() || !folder.is_dir() {
            return Err(Oops::missing(&format!("There is no folder \"{}\" on this computer.", folder.display())));
        }
        Ok(work(&Source::Folder(&folder))?)
    }
}

/// What would come in. Nothing is written yet.
async fn read(State(app): Here, Input(from): Input<From>) -> Answer<Json<Vec<Found>>> {
    aside(&app, move |desk| from.with(desk, |s| desk.skills.read(s)).map(Json)).await
}

#[derive(Deserialize)]
struct Bring {
    #[serde(flatten)]
    from: From,
    names: Vec<String>,
}

async fn bring(State(app): Here, Input(b): Input<Bring>) -> Answer<Json<Value>> {
    let done = aside(&app, move |desk| b.from.with(desk, |s| desk.skills.bring(s, &b.names))).await;
    // When something goes wrong in the middle, the ones before that are here all the same.
    app.desk.hub.changed("skills");
    Ok(Json(json!({ "names": done? })))
}

#[derive(Deserialize)]
struct Names {
    /// With commas between them. Empty: all of them.
    #[serde(default)]
    names: String,
}

async fn export(State(app): Here, Words(q): Words<Names>) -> Answer<Response> {
    let names: Vec<String> = q.names.split(',').filter(|n| !n.is_empty()).map(str::to_string).collect();
    let (name, bytes) = aside(&app, move |desk| Ok(desk.skills.pack(&names)?)).await?;
    Ok(download(bytes, "application/zip", &name))
}

// Those that lie in a project ---------------------------------------------------------------------

async fn of_project(State(app): Here, Path(id): Path<String>) -> Answer<Json<Vec<Skill>>> {
    aside(&app, move |desk| Ok(Json(desk.skills.of_project(&desk.projects.get(&id)?)?))).await
}

async fn open_there(State(app): Here, Path((id, name)): Path<(String, String)>) -> Answer<Json<Whole>> {
    aside(&app, move |desk| {
        let (skill, warnings) = desk.skills.shown(&desk.projects.get(&id)?, &name)?;
        Ok(Whole::of(skill, warnings))
    })
    .await
}

#[derive(Deserialize)]
struct Word {
    allow: bool,
    /// Of what the user has looked at.
    #[serde(default)]
    hash: String,
}

async fn allow(
    State(app): Here,
    Path((id, name)): Path<(String, String)>,
    Input(word): Input<Word>,
) -> Answer<StatusCode> {
    aside(&app, move |desk| {
        let seen = word.allow.then_some(word.hash.as_str());
        Ok(desk.skills.allow(&desk.projects.get(&id)?, &name, seen)?)
    })
    .await?;
    app.desk.hub.changed("skills");
    Ok(StatusCode::NO_CONTENT)
}
