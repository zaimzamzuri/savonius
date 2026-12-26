//! The page My PCs: the computers that help this one, how a new one is paired, and this one as a helper. What the page shows
//! about the models of another computer comes from there.

use super::Input;
use crate::app::App;
use crate::door::{Far, only_here};
use crate::oops::{Answer, Oops};
use axum::body::Bytes;
use axum::extract::{OriginalUri, Path, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{any, delete, get, post};
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

type Here = State<Arc<App>>;
/// The device that asks, if it is not this one.
type From = Option<Extension<Far>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/pcs", get(view).post(add))
        .route("/pcs/look", post(look))
        .route("/pcs/code", post(invite).delete(forget_code))
        .route("/pcs/main", delete(forget_main))
        .route("/pcs/firewall", post(open_firewall))
        .route("/pcs/{id}", delete(remove))
        .route("/pcs/{id}/local", any(pass_on))
        .route("/pcs/{id}/local/{*rest}", any(pass_on))
}

async fn view(State(app): Here, far: From) -> Json<Value> {
    let (pcs, helping) = (&app.desk.pcs, &app.helping);
    // A code lets another computer in, so only this one shows it.
    let code = pcs.open_code().filter(|_| far.is_none()).map(|c| {
        let text = [&c.text[..4], &c.text[4..8], &c.text[8..]].join("-");
        json!({ "text": text, "until": c.until, "lost": c.is_lost() })
    });
    let main = pcs.main().map(|(pc, there)| {
        let mut out = json!(pc);
        out["there"] = there.into();
        out
    });
    Json(json!({
        "here": pcs.about().await,
        "usual_name": pcs.usual_name(),
        "helpers": pcs.helpers(),
        "helping": {
            "port": helping.port(), "problem": helping.problem(), "code": code, "main": main,
            "addresses": helping.port().map(|_| link::addresses()),
        },
    }))
}

/// Everybody in the network who helps, for the list from which one is chosen.
async fn look(State(app): Here) -> Answer<Json<Value>> {
    let pcs = &app.desk.pcs;
    pcs.nudge();
    let found = pcs.look().await?.into_iter();
    let shown =
        found.map(|(f, ours)| json!({ "name": f.name, "address": f.at.to_string(), "open": f.open, "ours": ours }));
    Ok(Json(shown.collect()))
}

#[derive(Deserialize)]
struct New {
    address: String,
    code: String,
}

async fn add(State(app): Here, Input(new): Input<New>) -> Answer<Json<Value>> {
    // On its own, so that two computers never know each other only by half because the window was closed in between.
    let pcs = app.desk.pcs.clone();
    let work = tokio::spawn(async move { pcs.add(&new.address, &new.code).await });
    let pc = work.await.map_err(|e| Oops::bad(e.to_string()))??;
    Ok(Json(json!(pc)))
}

async fn remove(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.pcs.remove(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The page about the models of another computer asks here for the same things as the page about this one, and that
/// computer answers.
async fn pass_on(
    State(app): Here,
    OriginalUri(uri): OriginalUri,
    Path(parts): Path<Vec<(String, String)>>,
    method: Method,
    body: Bytes,
) -> Answer {
    let id = parts.iter().find(|p| p.0 == "id").map(|p| p.1.as_str()).unwrap_or_default();
    let asked = uri.path_and_query().map(|p| p.as_str()).unwrap_or_default();
    let path = asked.split_once(&format!("/pcs/{id}")).map(|p| p.1).unwrap_or_default();
    let kind = (!body.is_empty()).then_some("application/json");
    let answer = app.desk.pcs.call(id, method, path, kind, body.to_vec()).await?;
    let status = answer.status();
    let body = answer.bytes().await.map_err(|_| Oops::bad("The other PC was gone in the middle of its answer."))?;
    Ok((status, [(CONTENT_TYPE, "application/json")], body).into_response())
}

// This computer as a helper --------------------------------------------------------------------------

async fn invite(State(app): Here, far: From) -> Answer<StatusCode> {
    only_here(far, "The code is only made at the computer itself.")?;
    if app.helping.port().is_none() {
        return Err(Oops::new(
            StatusCode::CONFLICT,
            "refused",
            "This computer does not help another PC yet. Switch that on first.",
        ));
    }
    app.desk.pcs.invite();
    Ok(StatusCode::NO_CONTENT)
}

async fn forget_code(State(app): Here) -> StatusCode {
    app.desk.pcs.forget_code();
    StatusCode::NO_CONTENT
}

async fn forget_main(State(app): Here) -> Answer<StatusCode> {
    app.desk.pcs.forget_main()?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lets the computers nearby through Windows' firewall to this app. Windows asks the user first.
async fn open_firewall(State(app): Here, far: From) -> Answer<StatusCode> {
    only_here(far, "Windows asks on the PC itself.")?;
    let no = |why: String| Oops::new(StatusCode::CONFLICT, "refused", why);
    let program = std::env::current_exe().map_err(|e| no(e.to_string()))?;
    let desk = app.desk.clone();
    // On its own: the answer to Windows counts, also when the page has been closed in the meantime.
    let work = tokio::spawn(async move { desk.admin.once(&tools::firewall::let_in(&program)).await });
    let done = work.await.map_err(|e| no(e.to_string()))?.map_err(|f| no(f.message))?;
    match done.last() {
        Some(added) if added.code == Some(0) => Ok(StatusCode::NO_CONTENT),
        other => {
            let said = other.map(|f| f.output.trim()).unwrap_or_default();
            Err(no(format!("Windows did not change its firewall: {said}")))
        }
    }
}
