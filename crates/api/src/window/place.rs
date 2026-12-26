//! The app itself: how it stands, its settings, its texts, its log, and the folders on this computer.

use super::{Input, Words};
use crate::app::{App, held};
use crate::door::{Far, not_from_there, only_here};
use crate::keys::KeyInput;
use crate::log;
use crate::oops::{Answer, Oops};
use crate::{jobs, v1};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, patch, post, put};
use axum::{Extension, Json, Router};
use domain::brand::{VERSION, brand};
use engine::registry::{PRACTICE, Which};
use engine::settings::Settings;
use engine::{kits, suite, texts, usage};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

type Here = State<Arc<App>>;
/// The device that asks, if it is not this one.
type From = Option<Extension<Far>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/state", get(state))
        .route("/settings", get(settings).patch(change_settings))
        .route("/ui", patch(change_ui))
        .route("/words", get(words))
        .route("/words/{name}", put(save_words))
        .route("/usage", get(usage_page))
        .route("/requests", get(requests))
        .route("/keys", get(keys).post(make_key))
        .route("/keys/{id}", patch(change_key).delete(revoke_key))
        .route("/keys/{id}/answers", delete(empty_key))
        .route("/log", get(read_log))
        .route("/system/open", post(open))
        .route("/system/folder", post(pick_folder))
        .route("/system/files", post(pick_files))
        .route("/system/folders", get(folders))
        .route("/system/show", post(bring))
        .route("/system/leave", post(leave))
        .route("/forget", get(would_forget).post(forget))
}

async fn state(State(app): Here, far: From) -> Answer<Json<Value>> {
    let desk = &app.desk;
    // Read first: practice ends as soon as there is a real model. The other way round, a model that comes in between would
    // leave the window with neither.
    let practice = desk.registry.profile(PRACTICE).is_ok();
    let views = desk.registry.routes(Which::NotPaid)?;
    let accounts = desk.registry.accounts()?;
    let public = app.public.lock().await;
    let settings = desk.settings.get();
    Ok(Json(json!({
        "brand": brand(), "version": VERSION, "now": desk.clock.now(), "started_at": app.started_at,
        "settings": &*settings, "defaults": Settings::default(), "ui": desk.db.setting::<Value>("ui")?.unwrap_or(json!({})),
        // Another device shows the window in a browser, whatever this computer does.
        "desktop": app.shell.is_desktop() && far.is_none(), "system": std::env::consts::OS, "far": far.is_some(), "reached": app.is_reached(), "data": desk.data,
        "practice": practice,
        // The models on this computer are there as long as one is in the folder.
        "accounts": accounts.iter().filter(|a| a.id != PRACTICE && desk.registry.profile(&a.provider_id).is_ok()).count(),
        "ready": views.iter().filter(|v| !v.route.simulated && v.verdict_ok()).count(),
        "approvals": desk.approvals.pending()?, "notes_waiting": desk.brain.waiting()?, "by_hand": desk.errands.open()?.len(), "admin": desk.admin.view(), "at_work": app.runs.at_work(), "unfinished": app.unfinished(), "planned": app.planned.on(), "live": app.live.chats(), "problems": app.problems(),
        "brought_back": app.back.as_ref().and_then(|b| b.as_ref().ok()),
        "api": { "address": public.address(), "problem": public.problem() },
    })))
}

async fn settings(State(app): Here) -> Json<Value> {
    Json(json!(&*app.desk.settings.get()))
}

/// Only what is given changes. A null brings the default back.
fn merge(into: &mut Value, change: &Value, usual: &Value) {
    match (into, change) {
        (Value::Object(into), Value::Object(change)) => {
            for (key, value) in change {
                let usual = usual.get(key).unwrap_or(&Value::Null);
                match value {
                    Value::Null if usual.is_null() => {
                        into.remove(key);
                    }
                    Value::Null => {
                        into.insert(key.clone(), usual.clone());
                    }
                    _ => merge(into.entry(key.clone()).or_insert(Value::Null), value, usual),
                }
            }
        }
        (into, change) => *into = change.clone(),
    }
}

async fn change_settings(State(app): Here, far: From, Input(change): Input<Value>) -> Answer<Json<Value>> {
    self::change(&app, &change, far.is_some()).await?;
    Ok(settings(State(app)).await)
}

/// Changes what is given. `far`: somebody who does not sit in front of this computer asks for it.
pub async fn change(app: &Arc<App>, change: &Value, far: bool) -> Answer<()> {
    let before = app.desk.settings.get();
    let mut value = json!(&*before);
    merge(&mut value, change, &json!(Settings::default()));
    let new: Settings =
        serde_json::from_value(value).map_err(|e| Oops::bad(format!("This setting cannot be used: {e}")))?;
    if far && (new.away.remote, new.away.port) != (before.away.remote, before.away.port) {
        return Err(not_from_there("Change this at the computer itself. From here you would lock yourself out."));
    }
    if far && (new.pcs.help, new.pcs.port) != (before.pcs.help, before.pcs.port) {
        return Err(not_from_there("Change this at the computer itself. The system may ask something there."));
    }
    let browser = &new.tools.browser;
    if *browser != app.desk.settings.get().tools.browser
        && !browser.is_empty()
        && tools::browser::find(browser).is_none()
    {
        let like =
            if cfg!(target_os = "macos") { "/Applications/Chromium.app" } else { r"C:\Program Files\…\chrome.exe" };
        return Err(Oops::bad(format!(
            "There is no such program. Write the whole place, like {like}, or leave it empty."
        )));
    }
    let moves = new.local.folder != app.desk.settings.get().local.folder;
    if moves {
        app.desk.local.may_move(&new.local.folder)?;
    }
    let forget = before.tools.watch_files && !new.tools.watch_files;
    app.desk.settings.set(new)?;
    app.follow_settings().await;
    if forget {
        let toolbox = app.desk.toolbox.clone();
        tokio::task::spawn_blocking(move || toolbox.forget_files());
    }
    if moves {
        // Answers that are being written are finished first.
        let local = app.desk.local.clone();
        tokio::spawn(async move { local.moved().await });
    }
    app.desk.hub.changed("settings");
    app.desk.hub.changed("state");
    Ok(())
}

/// What the window remembers about itself, such as which panels are open. The engine has no use for it.
async fn change_ui(State(app): Here, Input(change): Input<Value>) -> Answer<Json<Value>> {
    let mut ui = app.desk.db.setting::<Value>("ui")?.filter(Value::is_object).unwrap_or(json!({}));
    merge(&mut ui, &change, &Value::Null);
    if ui.to_string().len() > 64 * 1024 {
        return Err(Oops::bad("That is too much for the window to remember."));
    }
    app.desk.db.set_setting("ui", &ui)?;
    Ok(Json(ui))
}

/// The files with which the user replaces what the app says to models, its roles, its groups of tools, its tests, and what
/// counts as an "um".
const FILES: [(&str, &str); 5] = [
    ("prompts", texts::OWN),
    ("roles", kits::OWN_ROLES),
    ("kits", kits::OWN_KITS),
    ("benchmarks", suite::OWN),
    ("ums", texts::OWN_UMS),
];

async fn words(State(app): Here) -> Json<Value> {
    let files: serde_json::Map<String, Value> = FILES
        .iter()
        .map(|(name, own)| {
            let path = app.desk.data.join(format!("{name}.toml"));
            let text = std::fs::read_to_string(&path).ok();
            (name.to_string(), json!({ "path": path, "text": text, "default": own }))
        })
        .collect();
    let words = app.desk.words();
    Json(json!({ "files": files, "roles": words.kits.roles, "kits": words.kits.kits, "problems": words.problems }))
}

#[derive(Deserialize)]
struct Text {
    text: String,
}

async fn save_words(State(app): Here, Path(name): Path<String>, Input(new): Input<Text>) -> Answer<Json<Value>> {
    if !FILES.iter().any(|f| f.0 == name) {
        return Err(Oops::missing("There is no such file of texts."));
    }
    let path = app.desk.data.join(format!("{name}.toml"));
    let before = std::fs::read_to_string(&path).ok();
    let put = |text: Option<&str>| match text.filter(|t| !t.trim().is_empty()) {
        Some(text) => std::fs::write(&path, text),
        None if path.exists() => std::fs::remove_file(&path),
        None => Ok(()),
    };
    put(Some(&new.text)).map_err(store::Error::Io)?;
    app.desk.reload_words();
    if let Some(problem) = app.desk.words().problems.iter().find(|p| p.contains(&format!("{name}.toml"))) {
        // A file that cannot be read would quietly bring the defaults back. The old one stays instead.
        put(before.as_deref()).map_err(store::Error::Io)?;
        app.desk.reload_words();
        return Err(Oops::bad(problem.clone()));
    }
    app.desk.hub.changed("words");
    Ok(words(State(app)).await)
}

#[derive(Deserialize)]
struct Period {
    #[serde(default)]
    days: Option<u32>,
    /// Minutes east of UTC.
    #[serde(default)]
    offset: Option<i32>,
    #[serde(default)]
    practice: Option<bool>,
}

async fn usage_page(State(app): Here, Words(q): Words<Period>) -> Answer<Json<Value>> {
    let desk = &app.desk;
    let (days, offset) = (q.days.unwrap_or(7), q.offset.unwrap_or(0).clamp(-840, 840));
    Ok(Json(usage::overview(&desk.db, desk.clock.now(), days, offset, q.practice.unwrap_or(false))?))
}

#[derive(Deserialize)]
struct Which2 {
    route_id: Option<String>,
    before: Option<i64>,
    limit: Option<usize>,
}

async fn requests(State(app): Here, Words(q): Words<Which2>) -> Answer<Json<Value>> {
    Ok(Json(json!(usage::requests(&app.desk.db, q.route_id.as_deref(), q.before, q.limit.unwrap_or(100))?)))
}

/// The keys, and how much is kept for each of them.
async fn keys(State(app): Here) -> Answer<Json<Value>> {
    let (mut all, kept) = (json!(app.keys.list()?), app.answers.sizes()?);
    for key in all.as_array_mut().into_iter().flatten() {
        let (answers, bytes) = key["id"].as_str().and_then(|id| kept.get(id)).copied().unwrap_or_default();
        key["kept"] = json!({ "answers": answers, "bytes": bytes });
    }
    Ok(Json(all))
}

/// A key is not tied to something that is not there.
fn fits(app: &App, input: &KeyInput) -> Answer<()> {
    for project in input.scopes.project_id.iter().chain(&input.scopes.projects) {
        app.desk.projects.get(project)?;
    }
    input.scopes.model.as_deref().map_or(Ok(()), |model| v1::check_model(app, model)).map_err(Oops::bad)
}

async fn make_key(State(app): Here, Input(input): Input<KeyInput>) -> Answer<Json<Value>> {
    fits(&app, &input)?;
    Ok(Json(app.keys.create(&input)?))
}

async fn change_key(State(app): Here, Path(id): Path<String>, Input(input): Input<KeyInput>) -> Answer<StatusCode> {
    fits(&app, &input)?;
    app.keys.change(&id, &input)?;
    jobs::settle(&app, &id, Some(&input.scopes))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn revoke_key(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.keys.revoke(&id)?;
    jobs::settle(&app, &id, None)?;
    held(&app.answered).forget(|key, _| key == id);
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes what the program could go on from. What is still being worked on stays.
async fn empty_key(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.answers.clear(&id)?;
    held(&app.answered).forget(|key, answer| key == id && answer.is_some());
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Lines {
    lines: Option<usize>,
}

async fn read_log(State(app): Here, Words(q): Words<Lines>) -> Json<Value> {
    Json(json!(log::tail(&app.desk.data.join("logs"), q.lines.unwrap_or(300).clamp(1, 5_000))))
}

// Folders ----------------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Open {
    /// "data", "logs", "backups", "models", "skills", "skill", "project", "copy" or "url".
    what: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    url: String,
}

/// Opens a folder of the app or of a project, or a web page, with the system's own programs.
async fn open(State(app): Here, far: From, Input(o): Input<Open>) -> Answer<StatusCode> {
    only_here(far, "This opens at the computer itself, so it only works there.")?;
    let desk = &app.desk;
    let folder = match o.what.as_str() {
        "data" => desk.data.clone(),
        "logs" => desk.data.join("logs"),
        "backups" => app.backups(),
        "models" => {
            // Before the first model it is not there yet, and the user wants to put one in.
            let folder = desk.local.folder();
            std::fs::create_dir_all(&folder).map_err(store::Error::Io)?;
            folder
        }
        "skills" => {
            let folder = desk.skills.folder().to_path_buf();
            std::fs::create_dir_all(&folder).map_err(store::Error::Io)?;
            folder
        }
        "skill" => desk.skills.get(&o.id)?.folder,
        "project" => desk.projects.get(&o.id)?.workspace().map_err(Oops::bad)?.root().to_path_buf(),
        // Where the finished video lies.
        "film" => {
            let made = desk.films.get(&o.id)?.made.ok_or_else(|| Oops::missing("This video is not made yet."))?;
            PathBuf::from(made).parent().map(PathBuf::from).unwrap_or_default()
        }
        "copy" => engine::modes::copy_of(&desk.data, &app.runs.get(&o.id)?.id)
            .ok_or_else(|| Oops::missing("This run has no copy."))?,
        "url" => {
            // Only the web. "file:" or a program's own scheme could start something.
            if !(o.url.starts_with("https://") || o.url.starts_with("http://"))
                || o.url.contains(|c: char| c.is_control() || c == '"')
            {
                return Err(Oops::bad("Only web addresses can be opened."));
            }
            show(&o.url, true)?;
            return Ok(StatusCode::NO_CONTENT);
        }
        _ => return Err(Oops::bad("There is no such place.")),
    };
    if !folder.is_dir() {
        return Err(Oops::missing("This folder is not there."));
    }
    show(&folder.to_string_lossy(), false)?;
    Ok(StatusCode::NO_CONTENT)
}

fn show(what: &str, web: bool) -> Answer<()> {
    crate::outside::show(what, web).map_err(|e| Oops::bad(format!("It could not be opened: {e}")))
}

async fn pick_folder(State(app): Here, far: From) -> Answer<Json<Value>> {
    only_here(far, "The system's folder chooser would open at the computer itself.")?;
    match app.shell.pick_folder() {
        Some(asking) => Ok(Json(json!({ "path": asking.await }))),
        None => Err(Oops::new(
            StatusCode::NOT_IMPLEMENTED,
            "no_window",
            "This window cannot open the system's folder chooser.",
        )),
    }
}

/// The same for videos, pictures and sounds.
async fn pick_files(State(app): Here, far: From) -> Answer<Json<Value>> {
    only_here(far, "The system's file chooser would open at the computer itself.")?;
    match app.shell.pick_files(&film::ENDINGS) {
        Some(asking) => Ok(Json(json!({ "paths": asking.await }))),
        None => Err(Oops::new(
            StatusCode::NOT_IMPLEMENTED,
            "no_window",
            "This window cannot open the system's file chooser.",
        )),
    }
}

/// A second start of the app asks for this instead of opening everything twice.
async fn bring(State(app): Here) -> Json<Value> {
    Json(json!({ "shown": app.shell.show() }))
}

#[derive(Deserialize)]
struct Leave {
    #[serde(default)]
    stay: bool,
}

/// The answer to the question the window asks when it is closed while something is at work.
async fn leave(State(app): Here, far: From, Input(l): Input<Leave>) -> Answer<StatusCode> {
    only_here(far, "The app is closed at the computer itself.")?;
    app.shell.leave(l.stay);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Place {
    #[serde(default)]
    path: String,
    /// With the videos, pictures and sounds in it.
    #[serde(default)]
    media: bool,
}

/// The folders in a folder, for choosing one when the window is a page in the browser.
async fn folders(Words(q): Words<Place>) -> Answer<Json<Value>> {
    let home = std::env::home_dir().unwrap_or_default();
    let here = if q.path.is_empty() { home.clone() } else { PathBuf::from(&q.path) };
    if !here.is_absolute() || !here.is_dir() {
        return Err(Oops::missing("This folder is not there."));
    }
    let inside: Vec<_> = std::fs::read_dir(&here)
        .map_err(|e| Oops::bad(format!("This folder cannot be read: {e}")))?
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with(['.', '$']))
        .collect();
    let named = |which: &dyn Fn(&std::fs::DirEntry) -> bool| {
        let mut names: Vec<String> =
            inside.iter().filter(|e| which(e)).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort_by_key(|n| n.to_lowercase());
        names
    };
    let names = named(&|e| e.file_type().is_ok_and(|t| t.is_dir()));
    let ends = |e: &std::fs::DirEntry| {
        e.path().extension().is_some_and(|x| film::ENDINGS.iter().any(|known| x.eq_ignore_ascii_case(known)))
    };
    let files = if q.media { named(&|e| ends(e) && e.file_type().is_ok_and(|t| t.is_file())) } else { vec![] };
    let drives: Vec<String> = if cfg!(windows) {
        ('A'..='Z').map(|c| format!("{c}:\\")).filter(|d| std::path::Path::new(d).is_dir()).collect()
    } else {
        // Where a Mac puts its other drives. The one inside is a link there, which leads to "/".
        let others = std::fs::read_dir("/Volumes").into_iter().flatten().flatten();
        let others = others
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().starts_with('.'));
        std::iter::once("/".into()).chain(others.map(|e| e.path().to_string_lossy().into_owned())).collect()
    };
    Ok(Json(
        json!({ "path": here, "parent": here.parent(), "folders": names, "files": files, "home": home, "drives": drives }),
    ))
}

// Forgetting -------------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Forget {
    /// "conversations", "usage" or "log".
    what: String,
}

#[derive(Deserialize)]
struct Old {
    days: u32,
}

/// How many conversations nobody used for so many days, to say so before the user sets that number.
async fn would_forget(State(app): Here, Words(old): Words<Old>) -> Answer<Json<Value>> {
    Ok(Json(json!({ "conversations": app.desk.old_conversations(old.days)?.len() })))
}

async fn forget(State(app): Here, Input(f): Input<Forget>) -> Answer<StatusCode> {
    if app.runs.at_work() > 0 {
        return Err(Oops::bad("Something is still at work. Stop it first."));
    }
    let desk = app.desk.clone();
    let what = f.what.clone();
    let work = tokio::task::spawn_blocking(move || -> store::Result<bool> {
        match what.as_str() {
            "conversations" => desk.forget_all_conversations().map(|_| true),
            "usage" => desk.db.write(|tx| {
                // What is held against an allowance has to stay: forgetting it would make the app ask for too much.
                tx.execute("DELETE FROM model_requests WHERE status <> 'running'", [])?;
                Ok(true)
            }),
            "log" => {
                for file in std::fs::read_dir(desk.data.join("logs")).into_iter().flatten().flatten() {
                    // The file of today is open. It is emptied instead.
                    let _ = std::fs::remove_file(file.path()).or_else(|_| std::fs::write(file.path(), ""));
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    });
    if !work.await.map_err(|e| Oops::bad(e.to_string()))?? {
        return Err(Oops::bad("Say what to forget."));
    }
    if f.what == "conversations" {
        held(&app.answered).forget(|_, _| true);
    }
    for what in ["conversations", "runs", "usage", "keys"] {
        app.desk.hub.changed(what);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_touches_only_what_it_names_and_null_brings_the_default_back() {
        let usual = json!({ "a": { "x": 1, "y": 2 }, "b": 3, "map": {} });
        let mut now = json!({ "a": { "x": 5, "y": 2 }, "b": 4, "map": { "k": { "v": 1 } } });
        merge(&mut now, &json!({ "a": { "x": null }, "map": { "k": null, "n": { "v": 2 } } }), &usual);
        assert_eq!(now, json!({ "a": { "x": 1, "y": 2 }, "b": 4, "map": { "n": { "v": 2 } } }));
        merge(&mut now, &json!({ "b": null, "a": null }), &usual);
        assert_eq!(now, json!({ "a": { "x": 1, "y": 2 }, "b": 3, "map": { "n": { "v": 2 } } }));
    }
}
