//! The two doors. The window's door has a new address and a new token at every start and is only on this computer.
//! The other one is for the user's other programs. It is closed until the user opens it, and it asks for a key.

use crate::app::App;
use crate::oops::Oops;
use crate::{v1, window};
use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, HOST, ORIGIN, REFERRER_POLICY,
    X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use engine::settings;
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
    /// The only names this door answers to.
    names: [String; 2],
}

/// Everything comes from the app itself. No script of another origin can run, and nobody can put the window in a frame.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; media-src blob:; font-src 'self'; connect-src 'self'; frame-src blob:; manifest-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Opens the window's door and returns its address with the token behind the "#", where it is never sent to a server.
pub async fn open(app: &Arc<App>, pages: Arc<dyn Pages>, port: u16) -> io::Result<String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    let port = listener.local_addr()?.port();
    let names = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    let address = format!("http://{}", names[0]);
    let inside = Arc::new(Inside { app: app.clone(), pages, names });
    let router = Router::new()
        .nest("/api", window::routes())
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
    Ok(format!("{address}/#{}", app.token))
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
    response
}

/// The page already has the user's colours when it arrives, so that a dark window never opens with a white flash.
fn dressed(page: &[u8], look: &settings::Look) -> Vec<u8> {
    let own = if look.accent.is_empty() { String::new() } else { format!("--own:{};", look.accent) };
    let attributes = format!(
        "data-theme=\"{}\" data-density=\"{}\" style=\"{own}--size:{}px\"",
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
        asset.bytes = dressed(&asset.bytes, &inside.app.desk.settings.get().look).into();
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
            let router = v1::routes(app.clone(), wanted.network);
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
