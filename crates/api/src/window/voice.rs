//! Speaking and listening. What the microphone heard comes in as a recording and goes back as words, and what is read aloud
//! goes the other way. Neither is kept anywhere. The user can give both to another PC of theirs. The small model that finds by
//! meaning is shown and brought in the same way.

use super::Input;
use crate::app::App;
use crate::oops::Answer;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use engine::local_models::Does;
use engine::settings::Pcs;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

type Here = State<Arc<App>>;
/// What a small model does, and the name under which the page reads which one it is.
type Kinds = [(Does, &'static str)];

const SPEECH: [(Does, &str); 2] = [(Does::Listen, "listens"), (Does::Read, "reads")];
pub(super) const MEANING: [(Does, &str); 1] = [(Does::Find, "finds")];

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/voice", get(view))
        .route("/voice/setup", post(set_up))
        .route("/voice/wake", post(wake))
        .route("/voice/hear", post(hear))
        .route("/voice/say", post(say))
}

/// The other PC that does it, if the user has chosen one and it is there.
fn elsewhere(app: &App, does: Does) -> Option<String> {
    app.desk.pcs.chosen(work(does))
}

fn work(does: Does) -> &'static str {
    match does {
        Does::Listen => Pcs::LISTEN,
        Does::Read => Pcs::READ,
        Does::Find => Pcs::FIND,
    }
}

/// The models for it, and which of them are where they are used. Every change is told as an event "local".
async fn view(State(app): Here) -> Json<Value> {
    Json(models_for(&app, &SPEECH).await)
}

pub(super) async fn models_for(app: &App, kinds: &Kinds) -> Value {
    let how = app.desk.settings.get().voice.clone();
    let here = app.desk.local.small_view(&how).await;
    let mut out = json!({ "models": [], "engine": here["engine"], "places": {} });
    for &(does, used) in kinds {
        let there = match elsewhere(app, does) {
            Some(pc) => app.desk.pcs.voice(&pc, "view", &json!({ "how": how })).await.ok().map(|v| (pc, v)),
            None => None,
        };
        let view = there.as_ref().map_or(&here, |t| &t.1);
        let ready = view["engine"]["state"] == "ready";
        for model in view["models"].as_array().into_iter().flatten().filter(|m| m["does"] == json!(does)) {
            let mut model = model.clone();
            model["ready"] = json!(ready && model["here"] == true);
            out["models"].as_array_mut().expect("it was made above").push(model);
        }
        out[used] = view[used].clone();
        if let Some((pc, view)) = there {
            let name = app.desk.pcs.name_of(&pc);
            out["places"][work(does)] = json!({ "id": pc, "name": name, "engine": view["engine"] });
        }
    }
    out
}

#[derive(Deserialize)]
struct Wanted {
    models: Vec<String>,
}

async fn set_up(State(app): Here, Input(w): Input<Wanted>) -> Answer<StatusCode> {
    bring(&app, &SPEECH, &w.models).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Brings what is missing to the PC that does it, llama.cpp as well.
pub(super) async fn bring(app: &App, kinds: &Kinds, wanted: &[String]) -> Answer<()> {
    let view = models_for(app, kinds).await;
    for (n, &(does, _)) in kinds.iter().enumerate() {
        let of_kind = |id: &&String| {
            let model = view["models"].as_array().into_iter().flatten().find(|m| m["id"] == id.as_str());
            // One that nobody knows gets its answer from here.
            model.map_or(n == 0, |m| m["does"] == json!(does))
        };
        let models: Vec<String> = wanted.iter().filter(of_kind).cloned().collect();
        if models.is_empty() && !wanted.is_empty() {
            continue;
        }
        match elsewhere(app, does) {
            Some(pc) => drop(app.desk.pcs.voice(&pc, "setup", &json!({ "models": models })).await?),
            None => app.desk.local.set_up_small(&models).await?,
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct Wake {
    does: Does,
}

/// Comes back when it is ready.
async fn wake(State(app): Here, Input(w): Input<Wake>) -> Answer<StatusCode> {
    let how = app.desk.settings.get().voice.clone();
    match elsewhere(&app, w.does) {
        Some(pc) => drop(app.desk.pcs.voice(&pc, "wake", &json!({ "does": w.does, "how": how })).await?),
        None => app.desk.local.wake_small(w.does, &how).await?,
    }
    Ok(StatusCode::NO_CONTENT)
}

/// A recording as WAV: 16 bits, one channel, 16,000 Hz.
async fn hear(State(app): Here, sound: Bytes) -> Answer<Json<Value>> {
    let how = app.desk.settings.get().voice.clone();
    let text = match elsewhere(&app, Does::Listen) {
        Some(pc) => app.desk.pcs.hear(&pc, sound.to_vec(), &how).await?,
        None => app.desk.local.hear(&sound, &how).await?,
    };
    Ok(Json(json!({ "text": text })))
}

#[derive(Deserialize)]
struct Say {
    text: String,
    /// Left out: as it is set.
    speaker: Option<String>,
    speed: Option<f64>,
}

async fn say(State(app): Here, Input(s): Input<Say>) -> Answer<Response> {
    let mut how = app.desk.settings.get().voice.clone();
    how.speaker = s.speaker.unwrap_or(how.speaker);
    how.speed = s.speed.unwrap_or(how.speed);
    let sound = match elsewhere(&app, Does::Read) {
        Some(pc) => app.desk.pcs.say(&pc, &s.text, &how).await?,
        None => app.desk.local.say(&s.text, &how).await?,
    };
    Ok(([(CONTENT_TYPE, "audio/wav")], sound).into_response())
}
