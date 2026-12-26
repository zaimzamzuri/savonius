//! Three of the four doors. The window's door has a new address and a new token at every start and is only on this computer.
//! The second one is for the user's other programs. It is closed until the user opens it, and it asks for a key.
//! The third one is for the user's other devices. It is closed too, only their own network leads to it, and every device
//! has to be let in once from here. The fourth one is in helping.rs.

use crate::app::App;
use crate::oops::{Answer, Oops};
use crate::{jobs, tailnet, v1, window};
use axum::Router;
use axum::body::{Body, HttpBody};
use axum::extract::{Request, State};
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, COOKIE, HOST, ORIGIN, REFERRER_POLICY,
    SET_COOKIE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use engine::settings;
use futures_util::StreamExt;
use serde_json::json;
use std::borrow::Cow;
use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

/// One file of the window.
pub struct Asset {
    pub mime: &'static str,
    pub bytes: Cow<'static, [u8]>,
    /// Its name changes whenever its content does.
    pub forever: bool,
}

/// The files the window is made of.
pub trait Pages: Send + Sync {
    /// `path` starts without a slash. "" is the first page.
    fn find(&self, path: &str) -> Option<Asset>;
}

struct Inside {
    app: Arc<App>,
    pages: Arc<dyn Pages>,
    /// The only names this door answers to. None: it is the one for other devices, whose name comes from Tailscale.
    names: Vec<String>,
}

/// The request comes from another device of the user, and from this one.
#[derive(Debug, Clone)]
pub struct Far(pub String);

/// Says no to another device, for what only makes sense in front of this computer.
pub fn only_here(far: Option<axum::Extension<Far>>, why: &str) -> Answer<()> {
    if far.is_some() { Err(not_from_there(why)) } else { Ok(()) }
}

pub fn not_from_there(why: &str) -> Oops {
    Oops::new(StatusCode::CONFLICT, "only_here", why)
}

/// Everything comes from the app itself. No script of another origin can run, and nobody can put the window in a frame.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; media-src 'self' blob:; font-src 'self'; connect-src 'self'; frame-src blob:; manifest-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Opens the window's door and returns its address with the token behind the "#", where it is never sent to a server.
pub async fn open(app: &Arc<App>, pages: Arc<dyn Pages>, port: u16) -> io::Result<String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    let port = listener.local_addr()?.port();
    let names = vec![format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    let address = format!("http://{}", names[0]);
    let _ = app.pages.set(pages.clone());
    let inside = Arc::new(Inside { app: app.clone(), pages, names });
    let router = Router::new()
        .nest("/api", window::routes())
        .route(PLAY, get(window::films::play))
        .fallback(page)
        .with_state(app.clone())
        .layer(from_fn_with_state(inside.clone(), guard))
        .layer(axum::Extension(inside));
    let stop = app.stop.clone();
    tokio::spawn(async move {
        // An open stream of events would keep a gentle shutdown waiting for ever, so the server simply ends.
        tokio::select! {
            result = axum::serve(listener, router).into_future() => if let Err(e) = result { tracing::error!("the window's server ended: {e}") },
            _ = stop.cancelled() => {}
        }
    });
    app.leave_note(&address);
    tracing::info!("the window is at {address}");
    tailnet::follow(app, &app.desk.settings.get().away).await;
    Ok(format!("{address}/#{}", app.token))
}

/// Opens the door for the user's other devices and returns its port, which only this computer can reach. None: the window
/// is not there yet, so there is nothing to show.
pub async fn for_devices(app: &Arc<App>, stop: CancellationToken) -> io::Result<Option<u16>> {
    let Some(pages) = app.pages.get().cloned() else { return Ok(None) };
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    let inside = Arc::new(Inside { app: app.clone(), pages, names: vec![] });
    let router = Router::new()
        .nest("/api", window::routes().route(ENTER, post(enter)).route(AGAIN, post(enter_again)))
        .route(PLAY, get(window::films::play))
        .fallback(page)
        .with_state(app.clone())
        .layer(from_fn_with_state(inside.clone(), guard_devices))
        .layer(axum::Extension(inside));
    tokio::spawn(async move {
        tokio::select! {
            result = axum::serve(listener, router).into_future() => if let Err(e) = result { tracing::error!("the server for other devices ended: {e}") },
            _ = stop.cancelled() => {}
        }
    });
    Ok(Some(port))
}

/// Outside "/api", because a player cannot send a token. What it does send is in the address.
const PLAY: &str = "/play/{ticket}/{letter}/{name}";
const ENTER: &str = "/enter";
const AGAIN: &str = "/enter/again";
/// Browsers take a cookie with this kind of name only over an encrypted connection.
const KEY: &str = "__Secure-app-device";
/// As long as browsers keep one. Every visit begins it anew.
const DAYS: u32 = 400;

/// The keys that came with it. Another computer of the same network can add one of its own, so there may be several.
fn keys(headers: &HeaderMap) -> impl Iterator<Item = &str> {
    let all = headers.get_all(COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';'));
    all.filter_map(|c| c.trim().split_once('=')).filter(|c| c.0 == KEY).map(|c| c.1)
}

/// The answer to a device that was let in: a pass for its page, and its key, which no page can read. Browsers do not keep
/// apart what belongs to different ports, so the key would also go to every other service of this computer. Bound to this
/// one path, it does not.
fn let_in(pass: &str, key: &str) -> Response {
    let cookie = format!("{KEY}={key}; Path=/api{ENTER}; Secure; HttpOnly; SameSite=Strict; Max-Age={}", DAYS * 86_400);
    ([(SET_COOKIE, cookie)], axum::Json(json!({ "token": pass }))).into_response()
}

#[derive(serde::Deserialize)]
struct Enter {
    code: String,
    #[serde(default)]
    name: String,
}

/// A device brings the code that this computer shows, and gets a key of its own.
async fn enter(State(app): State<Arc<App>>, window::Input(input): window::Input<Enter>) -> Answer {
    let (device, key) = app.devices.enter(&input.code, &input.name).inspect_err(|_| app.desk.hub.changed("devices"))?;
    tracing::info!("a device was let in: {}", device.name);
    app.desk.hub.changed("devices");
    Ok(let_in(&app.devices.admit(&device)?, &key))
}

/// A page of a device that was let in before.
async fn enter_again(State(app): State<Arc<App>>, headers: HeaderMap) -> Answer {
    for key in keys(&headers) {
        if let Some(device) = app.devices.find(key)? {
            return Ok(let_in(&app.devices.admit(&device)?, key));
        }
    }
    Err(not_signed_in())
}

fn not_signed_in() -> Oops {
    Oops::new(StatusCode::UNAUTHORIZED, "sign_in", "This device is not signed in.")
}

/// Only Tailscale and this computer itself can bring somebody here. Neither is a reason to trust them: the name has to be
/// ours, the page that calls has to be ours, and it has to have a pass.
async fn guard_devices(State(inside): State<Arc<Inside>>, mut request: Request, next: Next) -> Response {
    let app = &inside.app;
    let headers = request.headers();
    let text = |name: HeaderName| headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or("");
    let name = app.tailnet.name().unwrap_or_default();
    let ours = |from: &str| !name.is_empty() && from.eq_ignore_ascii_case(&name);
    let path = request.uri().path();
    let enters = [ENTER, AGAIN].iter().any(|p| path.strip_prefix("/api") == Some(p));
    // Pages of the user's other computers count as the same site for a browser. Only the origin tells them apart, and a
    // browser sends it with every request that enters.
    let from_us = text(ORIGIN).strip_prefix("https://").is_some_and(ours);
    let stranger = !ours(text(HOST))
        || !from_us && (enters || headers.contains_key(ORIGIN))
        // Somebody has opened this port to the whole internet. That was not the idea.
        || headers.contains_key("tailscale-funnel-request");
    let mut response = if stranger {
        Oops::new(StatusCode::FORBIDDEN, "forbidden", "This address is only for the app's own window.").into_response()
    } else if enters || !path.starts_with("/api/") {
        next.run(request).await
    } else if let Some((device, over)) = bearer(headers).and_then(|pass| app.devices.of(pass)) {
        request.extensions_mut().insert(Far(device));
        until(over, next.run(request).await)
    } else {
        not_signed_in().into_response()
    };
    harden(&mut response);
    response
}

/// Some answers go on for as long as somebody listens. They end when that one is no longer let in.
pub fn until(over: CancellationToken, response: Response) -> Response {
    if response.body().size_hint().exact().is_some() {
        return response;
    }
    response.map(|body| Body::from_stream(body.into_data_stream().take_until(over.cancelled_owned())))
}

pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (kind, token) = value.split_once(' ')?;
    kind.eq_ignore_ascii_case("bearer").then(|| token.trim())
}

/// Takes the same time whatever is different.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// A web site can make the user's browser call this computer, under any name the site likes.
/// So the name has to be ours, the page that calls has to be ours, and it has to know the token.
async fn guard(State(inside): State<Arc<Inside>>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let text = |name: HeaderName| headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or("");
    let ours = |name: &str| inside.names.iter().any(|n| n == name);
    let from = text(ORIGIN);
    let stranger =
        !ours(text(HOST)) || (headers.contains_key(ORIGIN) && !from.strip_prefix("http://").is_some_and(ours));
    let mut response = if stranger {
        Oops::new(StatusCode::FORBIDDEN, "forbidden", "This address is only for the app's own window.").into_response()
    } else if request.uri().path().starts_with("/api/") && !bearer(headers).is_some_and(|t| same(t, &inside.app.token))
    {
        Oops::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "This page belongs to an earlier start of the app. Open the window again.",
        )
        .into_response()
    } else {
        next.run(request).await
    };
    harden(&mut response);
    response
}

fn harden(response: &mut Response) {
    let out = response.headers_mut();
    for (name, value) in [
        (CONTENT_SECURITY_POLICY, POLICY),
        (X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (REFERRER_POLICY, "no-referrer"),
        (HeaderName::from_static("cross-origin-opener-policy"), "same-origin"),
        (HeaderName::from_static("cross-origin-resource-policy"), "same-origin"),
    ] {
        out.insert(name, HeaderValue::from_static(value));
    }
    if !out.contains_key(CACHE_CONTROL) {
        out.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
}

/// The page already has the user's colours when it arrives, so that a dark window never opens with a white flash. And it
/// knows through which door it came.
fn dressed(page: &[u8], look: &settings::Look, far: bool) -> Vec<u8> {
    let own = if look.accent.is_empty() { String::new() } else { format!("--own:{};", look.accent) };
    let door = if far { "data-door=\"away\" " } else { "" };
    let attributes = format!(
        "{door}data-theme=\"{}\" data-density=\"{}\" style=\"{own}--size:{}px\"",
        look.theme, look.density, look.text_size
    );
    String::from_utf8_lossy(page).replacen("data-theme=\"system\"", &attributes, 1).into_bytes()
}

async fn page(axum::Extension(inside): axum::Extension<Arc<Inside>>, request: Request) -> Response {
    let path = request.uri().path().trim_start_matches('/');
    if path.starts_with("api/") {
        return Oops::missing("There is nothing at this address.").into_response();
    }
    // Addresses inside the window, such as /models, all lead to the one page.
    let asset = match inside.pages.find(path) {
        Some(asset) => Some(asset),
        None if !path.contains('.') => inside.pages.find(""),
        None => None,
    };
    let Some(mut asset) = asset else { return Oops::missing("There is no such file.").into_response() };
    if asset.mime.starts_with("text/html") {
        asset.bytes = dressed(&asset.bytes, &inside.app.desk.settings.get().look, inside.names.is_empty()).into();
    }
    let keep = if asset.forever { "public, max-age=31536000, immutable" } else { "no-cache" };
    let mut response = Response::new(Body::from(asset.bytes.into_owned()));
    response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static(asset.mime));
    response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static(keep));
    response
}

/// The door for other programs, as it stands now.
#[derive(Default)]
pub struct PublicDoor {
    open: Option<(settings::Api, String, CancellationToken)>,
    problem: Option<String>,
}

impl PublicDoor {
    pub fn address(&self) -> Option<String> {
        self.open.as_ref().map(|o| o.1.clone())
    }
    pub fn problem(&self) -> Option<String> {
        self.problem.clone()
    }
}

/// Opens, closes or moves the door for other programs, as the settings say.
pub async fn follow(app: &Arc<App>, wanted: &settings::Api) {
    let mut door = app.public.lock().await;
    let same_place = |o: &settings::Api| o.port == wanted.port && o.network == wanted.network;
    if wanted.on && door.open.as_ref().is_some_and(|o| same_place(&o.0)) {
        return;
    }
    if let Some((_, _, stop)) = door.open.take() {
        stop.cancel();
        // The old listener has to be gone before the same port can be opened again.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    door.problem = None;
    if !wanted.on {
        return;
    }
    let host: IpAddr = if wanted.network { Ipv4Addr::UNSPECIFIED.into() } else { Ipv4Addr::LOCALHOST.into() };
    match TcpListener::bind((host, wanted.port)).await {
        Ok(listener) => {
            let address = format!("http://127.0.0.1:{}/v1", wanted.port);
            let stop = app.stop.child_token();
            let router = v1::routes(app.clone(), wanted.network).merge(jobs::routes(app.clone(), wanted.network));
            let ends = stop.clone();
            tokio::spawn(async move {
                tokio::select! {
                    result = axum::serve(listener, router).into_future() => if let Err(e) = result { tracing::error!("the server for other programs ended: {e}") },
                    _ = ends.cancelled() => {}
                }
            });
            tracing::info!("other programs can ask at {address}");
            door.open = Some((wanted.clone(), address, stop));
        }
        Err(e) => {
            tracing::warn!("port {} could not be opened: {e}", wanted.port);
            door.problem = Some(format!(
                "Port {} could not be opened: {e} Another program may be using it. Choose another port in Settings.",
                wanted.port
            ));
        }
    }
}
