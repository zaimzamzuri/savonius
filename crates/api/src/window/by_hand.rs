//! Chat websites that the user works with by hand: what waits for them, and what is known about each website.

use super::Input;
use crate::app::App;
use crate::oops::Answer;
use axum::extract::{Path, State};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use engine::errands::{Brought, Errand};
use engine::registry::Which;
use engine::runs::Run;
use engine::websites::{self, SIGN};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

type Here = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/by-hand", get(page))
        .route("/by-hand/{website}/chats", delete(forget))
        .route("/errands/{id}", get(one))
        .route("/errands/{id}/answer", post(answer))
        .route("/errands/{id}/fresh", post(fresh))
}

/// A text with everything that is needed to take it there.
pub(super) fn view(app: &App, e: &Errand) -> Answer<Value> {
    let desk = &app.desk;
    let mut v = json!(e);
    if let Some(about) = v["about"].as_object_mut() {
        // Only the engine has a use for these.
        about.remove("things");
    }
    let chats = desk.errands.chats(&e.conversation_id)?;
    v["goes_on"] = json!(chats.iter().find(|w| Some(&w.id) == e.web_chat_id.as_ref()));
    v["title"] = json!(desk.chats.get(&e.conversation_id)?.title);
    v["site"] = json!(websites::find(&e.website));
    Ok(v)
}

async fn page(State(app): Here) -> Answer<Json<Value>> {
    let desk = &app.desk;
    let off = desk.settings.get().by_hand.off.clone();
    let models = desk.registry.routes(Which::NotPaid)?;
    let chats: HashMap<String, u32> = desk.errands.known_chats()?.into_iter().collect();
    let sites = websites::all().iter().map(|w| {
        // Models of the same line that the app can ask by itself, and for nothing.
        let ways = models.iter().filter(|m| m.verdict_ok() && !m.route.simulated && w.lines.contains(&m.route.lineage));
        let ways = ways.map(|m| json!({ "id": m.route.id, "name": m.route.name, "provider": m.route.provider_name }));
        let mut v = json!(w);
        v["route_id"] = json!(format!("{SIGN}{}", w.id));
        v["off"] = json!(off.contains(&w.id));
        v["usual_holds"] = json!(w.holds);
        v["holds"] = json!(desk.holds(w));
        v["ways"] = json!(ways.take(6).collect::<Vec<_>>());
        v["chats"] = json!(chats.get(&w.id).copied().unwrap_or(0));
        v["last"] = json!(desk.errands.past(Some(&w.id), 1)?.first());
        Ok(v)
    });
    let sites = sites.collect::<Answer<Vec<Value>>>()?;
    let waiting = desk.errands.open()?.iter().map(|e| view(&app, e)).collect::<Answer<Vec<_>>>()?;
    let past = desk.errands.past(None, 20)?;
    Ok(Json(json!({ "checked": websites::checked(), "websites": sites, "errands": waiting, "past": past })))
}

/// The app forgets which chats there belong to its conversations. The chats themselves stay where they are.
async fn forget(State(app): Here, Path(website): Path<String>) -> Answer<Json<Value>> {
    let n = app.desk.errands.forget_chats(&website)?;
    app.desk.hub.changed("conversations");
    Ok(Json(json!({ "forgotten": n })))
}

async fn one(State(app): Here, Path(id): Path<String>) -> Answer<Json<Value>> {
    Ok(Json(view(&app, &app.desk.errands.get(&id)?)?))
}

async fn answer(State(app): Here, Path(id): Path<String>, Input(b): Input<Brought>) -> Answer<Json<Run>> {
    Ok(Json(app.runs.bring(&id, &b)?))
}

/// A new chat there, with everything that matters from here.
async fn fresh(State(app): Here, Path(id): Path<String>) -> Answer<Json<Run>> {
    Ok(Json(app.runs.begin_anew(&id)?))
}
