//! Speaking and listening. What the microphone heard comes in as a recording and goes back as words, and what is read aloud
//! goes the other way. Neither is kept anywhere.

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
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

type Here = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/voice", get(view))
        .route("/voice/setup", post(set_up))
        .route("/voice/wake", post(wake))
        .route("/voice/hear", post(hear))
        .route("/voice/say", post(say))
}

/// The models for it, and which of them are here. Every change is told as an event "local".
async fn view(State(app): Here) -> Json<Value> {
    Json(app.desk.local.voice_view().await)
}

#[derive(Deserialize)]
struct Wanted {
    models: Vec<String>,
}

async fn set_up(State(app): Here, Input(w): Input<Wanted>) -> Answer<StatusCode> {
    app.desk.local.set_up_voice(&w.models).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Wake {
    does: Does,
}

/// Comes back when it is ready.
async fn wake(State(app): Here, Input(w): Input<Wake>) -> Answer<StatusCode> {
    app.desk.local.wake_voice(w.does).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A recording as WAV: 16 bits, one channel, 16,000 Hz.
async fn hear(State(app): Here, sound: Bytes) -> Answer<Json<Value>> {
    let text = app.desk.local.hear(&sound).await?;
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
    let sound = app.desk.local.say(&s.text, s.speaker.as_deref(), s.speed).await?;
    Ok(([(CONTENT_TYPE, "audio/wav")], sound).into_response())
}
