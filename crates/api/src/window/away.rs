//! The ways to the app from elsewhere: the bots of the user, and the user's other devices.

use super::Input;
use crate::app::App;
use crate::door::{Far, only_here};
use crate::oops::{Answer, Oops};
use crate::tailnet::Way;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use engine::away::Service;
use qrcodegen::{QrCode, QrCodeEcc};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fmt::Write;
use std::sync::Arc;

type Here = State<Arc<App>>;
/// The device that asks, if it is not this one.
type From = Option<Extension<Far>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/away", get(view))
        .route("/away/bots/{service}", put(connect).delete(disconnect))
        .route("/away/telegram/code", post(owner_code))
        .route("/away/discord/hello", post(hello))
        .route("/away/look", post(look))
        .route("/away/devices/code", post(invite))
        .route("/away/devices/{id}", delete(remove))
}

fn refused(why: String) -> Oops {
    Oops::new(StatusCode::CONFLICT, "refused", why)
}

async fn view(State(app): Here, far: From) -> Answer<Json<Value>> {
    let me = far.as_ref().map(|f| f.0.0.as_str());
    let devices: Vec<Value> = app
        .devices
        .list()?
        .iter()
        .map(|d| {
            let mut out = json!(d);
            out["this"] = (me == Some(d.id.as_str())).into();
            out
        })
        .collect();
    let way = app.tailnet.way();
    // A code lets somebody in, so only this computer shows it.
    let code = app.devices.code().filter(|_| me.is_none()).map(|c| {
        // Behind the "#", where it is never sent to a server.
        let link = match &way {
            Way::Open { address, .. } => Some(format!("{address}/#{}", c.text)),
            _ => None,
        };
        let text = format!("{}-{}", &c.text[..4], &c.text[4..]);
        json!({ "text": text, "until": c.until, "lost": c.is_lost(), "picture": link.as_deref().and_then(picture), "link": link })
    });
    let mut bots = app.away.state()?;
    if let Some(code) = bots.pointer_mut("/telegram/code").and_then(Value::as_object_mut) {
        // Most people have Telegram on their telephone and not on this computer.
        let drawn = code["link"].as_str().and_then(picture);
        code.insert("picture".into(), json!(drawn));
    }
    Ok(Json(json!({ "bots": bots, "way": way, "devices": devices, "code": code })))
}

/// A QR code as the path of a drawing, with the white edge that cameras need.
fn picture(text: &str) -> Option<Value> {
    const EDGE: i32 = 4;
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let mut path = String::new();
    for y in 0..code.size() {
        let mut x = 0;
        while x < code.size() {
            let run = (x..code.size()).take_while(|x| code.get_module(*x, y)).count() as i32;
            if run > 0 {
                let _ = write!(path, "M{} {}h{run}v1h-{run}z", x + EDGE, y + EDGE);
            }
            x += run.max(1);
        }
    }
    Some(json!({ "size": code.size() + 2 * EDGE, "path": path }))
}

// Bots ---------------------------------------------------------------------------------------------

fn service(name: &str) -> Answer<Service> {
    name.parse().map_err(|_| Oops::missing("There is no such service."))
}

#[derive(Deserialize)]
struct Token {
    token: String,
}

async fn connect(State(app): Here, Path(name): Path<String>, Input(t): Input<Token>) -> Answer<Json<Value>> {
    let service = service(&name)?;
    // On its own, so that a bot is never half there because the window was closed in between.
    let work = tokio::spawn({
        let away = app.away.clone();
        async move { away.connect(service, &t.token).await }
    });
    work.await.map_err(|e| refused(e.to_string()))?.map_err(refused)?;
    Ok(Json(app.away.state()?))
}

async fn disconnect(State(app): Here, Path(name): Path<String>) -> Answer<StatusCode> {
    app.away.disconnect(service(&name)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A code that makes whoever sends it to the bot its owner.
async fn owner_code(State(app): Here) -> Answer<StatusCode> {
    app.away.code().map_err(refused)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn hello(State(app): Here) -> Answer<Json<Value>> {
    Ok(Json(json!({ "reached": app.away.hello().await.map_err(refused)? })))
}

// Devices ------------------------------------------------------------------------------------------

/// The user has just done what was missing.
async fn look(State(app): Here) -> StatusCode {
    app.tailnet.look();
    StatusCode::NO_CONTENT
}

async fn invite(State(app): Here, far: From) -> Answer<StatusCode> {
    only_here(far, "Codes for new devices are only made at the computer itself.")?;
    if !matches!(app.tailnet.way(), Way::Open { .. }) {
        return Err(refused("The way for your other devices is not open yet.".into()));
    }
    app.devices.invite();
    app.desk.hub.changed("devices");
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.devices.remove(&id)?;
    app.desk.hub.changed("devices");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_qr_code_is_drawn_module_by_module() {
        let drawn = picture("https://tea-pc.tail1a2b.ts.net:7443/#abcdefgh").unwrap();
        let size = drawn["size"].as_i64().unwrap() as usize;
        let mut dots = vec![vec![false; size]; size];
        for piece in drawn["path"].as_str().unwrap().split('M').skip(1) {
            let (x, rest) = piece.split_once(' ').unwrap();
            let (y, rest) = rest.split_once('h').unwrap();
            let run: usize = rest.split('v').next().unwrap().parse().unwrap();
            let (x, y): (usize, usize) = (x.parse().unwrap(), y.parse().unwrap());
            dots[y][x..x + run].fill(true);
        }
        let code = QrCode::encode_text("https://tea-pc.tail1a2b.ts.net:7443/#abcdefgh", QrCodeEcc::Medium).unwrap();
        for (y, row) in dots.iter().enumerate() {
            for (x, dot) in row.iter().enumerate() {
                assert_eq!(*dot, code.get_module(x as i32 - 4, y as i32 - 4), "{x} {y}");
            }
        }
    }
}
