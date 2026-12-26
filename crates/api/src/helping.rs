//! The fourth door. When this computer helps another one of the user, that one comes in here, over an encrypted line. It can
//! ask the models of this computer and look after them, and that is all: there is no way from here to chats, files or keys.
//! What it asks is answered and forgotten.

use crate::app::{App, held};
use crate::door::{bearer, same, until};
use crate::oops::{Answer, Oops};
use crate::window::{self, Input, Words};
use axum::body::{Body, Bytes};
use axum::extract::connect_info::{ConnectInfo, Connected};
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{Method, StatusCode};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, patch, post};
use axum::serve::{IncomingStream, Listener};
use axum::{Json, Router};
use domain::event::RunEvent;
use domain::ids::new_secret;
use engine::local_models::Does;
use engine::pcs::{About, News, TurnNews};
use engine::settings::{self, Voice};
use futures_util::stream;
use link::{Caller, Door, Line};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::convert::Infallible;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

type Here = State<Arc<App>>;
type From = ConnectInfo<Who>;

/// This computer as one that helps.
#[derive(Default)]
pub struct Helping {
    /// The port it was opened for, and how it is closed.
    open: tokio::sync::Mutex<Option<(u16, CancellationToken)>>,
    now: Mutex<(Option<u16>, Option<String>)>,
    /// The models that the main computer has right now: where they are asked, and with which key.
    turns: Mutex<HashMap<String, (String, String)>>,
    http: reqwest::Client,
}

impl Helping {
    pub fn new() -> reqwest::Result<Self> {
        let http = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build()?;
        Ok(Self { http, ..Default::default() })
    }
    /// Where the main computer calls, as long as the door is open.
    pub fn port(&self) -> Option<u16> {
        held(&self.now).0
    }
    pub fn problem(&self) -> Option<String> {
        held(&self.now).1.clone()
    }
    /// Answers that are being written for the main computer.
    pub fn at_work(&self) -> bool {
        !held(&self.turns).is_empty()
    }
    fn say(&self, app: &App, port: Option<u16>, problem: Option<String>) {
        *held(&self.now) = (port, problem);
        app.desk.hub.changed("pcs");
    }
}

/// Opens, closes or moves the door, as the settings say.
pub async fn follow(app: &Arc<App>, wanted: &settings::Pcs) {
    let (helping, pcs) = (&app.helping, &app.desk.pcs);
    let mut open = helping.open.lock().await;
    if wanted.help && open.as_ref().is_some_and(|o| o.0 == wanted.port) {
        return;
    }
    if let Some((_, stop)) = open.take() {
        stop.cancel();
        pcs.forget_code();
        // The old one has to be gone before the same port can be opened again.
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    if !wanted.help {
        if helping.port().is_some() || helping.problem().is_some() {
            helping.say(app, None, None);
        }
        return;
    }
    let stop = app.stop.child_token();
    match start(app, stop.clone()).await {
        Ok((port, problem)) => {
            tracing::info!("this computer helps another one, on port {port}");
            helping.say(app, Some(port), problem);
            *open = Some((wanted.port, stop));
        }
        Err(e) => {
            tracing::warn!("the door for the main computer could not be opened: {e}");
            let why = format!(
                "Port {} could not be opened: {e} Another program may be using it. Choose another port here.",
                wanted.port
            );
            helping.say(app, None, Some(why));
        }
    }
}

async fn start(app: &Arc<App>, stop: CancellationToken) -> io::Result<(u16, Option<String>)> {
    let pcs = app.desk.pcs.clone();
    let me = pcs.identity().map_err(io::Error::other)?;
    let (from, port) = pcs.place();
    let door = Door::open(from, port, me, pcs.clone(), stop.clone()).await?;
    let port = door.port;
    let sign_at = pcs.sign_at(port);
    let sign = Arc::new(move || pcs.sign(port));
    let problem = link::answer(from, sign_at, sign, stop.clone()).await.err().map(|e| {
        tracing::warn!("nobody will find this computer: {e}");
        "Your main PC cannot find this one by itself right now. Type the address of this computer there.".to_string()
    });
    let router = routes(app).into_make_service_with_connect_info::<Who>();
    tokio::spawn(async move {
        tokio::select! {
            result = axum::serve(Lines(door), router).into_future() => if let Err(e) = result { tracing::error!("the server for the main computer ended: {e}") },
            () = stop.cancelled() => {}
        }
    });
    Ok((port, problem))
}

/// The lines that were let in, as something that HTTP can be spoken on.
struct Lines(Door);

/// Who is at the other end.
#[derive(Debug, Clone)]
struct Who(Arc<Caller>);

impl Listener for Lines {
    type Io = Line;
    type Addr = Who;
    async fn accept(&mut self) -> (Line, Who) {
        match self.0.next().await {
            Some((line, caller)) => (line, Who(Arc::new(caller))),
            // The door is closed, and whoever waits here ends with it.
            None => std::future::pending().await,
        }
    }
    fn local_addr(&self) -> io::Result<Who> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

impl Connected<IncomingStream<'_, Lines>> for Who {
    fn connect_info(line: IncomingStream<'_, Lines>) -> Self {
        line.remote_addr().clone()
    }
}

fn routes(app: &Arc<App>) -> Router {
    Router::new()
        .route("/watch", get(watch))
        .route("/turn", post(turn))
        .route("/turn/{turn}/v1/chat/completions", any(pass_on))
        .route("/main", delete(leave))
        .route("/local/settings", get(settings_here).patch(change_settings))
        .route("/local/models", patch(change_model))
        .route("/voice/view", post(voice))
        .route("/voice/setup", post(set_up_voice))
        .route("/voice/wake", post(wake_voice))
        .route("/voice/hear", post(hear))
        .route("/voice/say", post(say))
        .route("/meaning", post(meaning))
        .merge(window::local::everywhere())
        .fallback(async || Oops::missing("The app on this computer does not know that."))
        .layer(DefaultBodyLimit::max(window::MOST))
        .layer(from_fn_with_state(app.clone(), guard))
        .with_state(app.clone())
}

/// The line already proves that this is the main computer. The word that was said first on it proves that it is the app
/// there and not another program that found the way to it. And everything ends when it is no longer the main computer.
async fn guard(State(app): Here, ConnectInfo(Who(caller)): From, request: Request, next: Next) -> Response {
    let word = std::str::from_utf8(&caller.first).ok().filter(|w| !w.is_empty());
    let good = word.zip(bearer(request.headers())).is_some_and(|(word, said)| same(word, said));
    match app.desk.pcs.is_main(&caller.key).filter(|_| good) {
        Some(over) => until(over, next.run(request).await),
        None => {
            Oops::new(StatusCode::UNAUTHORIZED, "stranger", "This computer does not help that one.").into_response()
        }
    }
}

/// An answer that goes on, one line for each thing that is new.
struct Tells {
    out: mpsc::Sender<Bytes>,
}

impl Tells {
    fn new() -> (Self, Response) {
        let (out, mut lines) = mpsc::channel::<Bytes>(64);
        let body = stream::poll_fn(move |cx| lines.poll_recv(cx).map(|b| b.map(Ok::<_, Infallible>)));
        (Self { out }, ([(CONTENT_TYPE, "application/x-ndjson")], Body::from_stream(body)).into_response())
    }
    /// False: nobody listens any more.
    async fn say(&self, what: &impl Serialize) -> bool {
        let mut line = serde_json::to_vec(what).unwrap_or_default();
        line.push(b'\n');
        self.out.send(line.into()).await.is_ok()
    }
    /// A sign of life. False: nobody listens any more.
    async fn alive(&self) -> bool {
        self.out.send(Bytes::from_static(b"\n")).await.is_ok()
    }
    async fn closed(&self) {
        self.out.closed().await;
    }
}

/// Everything that is new here, for as long as the main computer listens.
async fn watch(State(app): Here, ConnectInfo(Who(caller)): From) -> Response {
    let (tells, response) = Tells::new();
    let listening = app.desk.pcs.listens(&caller.key);
    tokio::spawn(async move {
        let _listening = listening;
        let mut events = app.desk.hub.watch(None).next;
        let mut told: Option<About> = None;
        loop {
            let about = app.desk.pcs.about().await;
            if told.as_ref() != Some(&about) {
                if !tells.say(&News::About(Box::new(about.clone()))).await {
                    return;
                }
                told = Some(about);
            }
            // Until something changes that matters over there.
            loop {
                let mut matters = false;
                let mut see = |event: &RunEvent| {
                    matters |= matches!(event, RunEvent::Changed { what } if what == "local" || what == "settings");
                };
                let next = tokio::select! {
                    () = tells.closed() => return,
                    next = tokio::time::timeout(app.desk.pcs.pace.beat, events.recv()) => next,
                };
                match next {
                    Err(_) if tells.alive().await => continue,
                    Err(_) | Ok(Err(RecvError::Closed)) => return,
                    Ok(Ok(item)) => see(&item.envelope.event),
                    Ok(Err(RecvError::Lagged(_))) => see(&RunEvent::Changed { what: "local".into() }),
                }
                // Much of it comes at once, and one word is enough for all of it.
                loop {
                    match events.try_recv() {
                        Ok(item) => see(&item.envelope.event),
                        Err(TryRecvError::Lagged(_)) => see(&RunEvent::Changed { what: "local".into() }),
                        Err(_) => break,
                    }
                }
                if matters {
                    break;
                }
            }
            if !tells.say(&News::Page).await {
                return;
            }
        }
    });
    response
}

#[derive(Deserialize)]
struct Wanted {
    model: String,
}

/// Gives the main computer a turn at a model, for as long as it listens here.
async fn turn(State(app): Here, Input(wanted): Input<Wanted>) -> Response {
    let (tells, response) = Tells::new();
    tokio::spawn(async move {
        let (cancel, beat) = (CancellationToken::new(), app.desk.pcs.pace.beat);
        let (tell, mut told) = mpsc::unbounded_channel::<String>();
        let tell = move |what: &str| drop(tell.send(what.into()));
        let ready = {
            let work = app.desk.local.ready(&wanted.model, &cancel, &tell);
            tokio::pin!(work);
            loop {
                let there = tokio::select! {
                    ready = &mut work => break ready,
                    Some(what) = told.recv() => tells.say(&TurnNews::Told(what)).await,
                    () = tokio::time::sleep(beat) => tells.alive().await,
                    () = tells.closed(), if !cancel.is_cancelled() => false,
                };
                if !there {
                    // It is not needed any more. What is under way ends in good order.
                    cancel.cancel();
                }
            }
        };
        let ready = match ready {
            Ok(ready) => ready,
            Err(e) => {
                tells.say(&TurnNews::Ended(e.message)).await;
                return;
            }
        };
        let turn = Turn::of(app.clone(), (ready.address.clone(), ready.key.clone()));
        if !tells.say(&TurnNews::Ready(turn.name.clone())).await {
            return;
        }
        let end = ready.end();
        tokio::pin!(end);
        loop {
            tokio::select! {
                why = &mut end => {
                    tells.say(&TurnNews::Ended(why)).await;
                    return;
                }
                () = tells.closed() => return,
                () = tokio::time::sleep(beat) => if !tells.alive().await { return },
            }
        }
    });
    response
}

/// Under this name the main computer asks the model, until this is dropped.
struct Turn {
    app: Arc<App>,
    name: String,
}

impl Turn {
    fn of(app: Arc<App>, model: (String, String)) -> Self {
        let name = new_secret("");
        held(&app.helping.turns).insert(name.clone(), model);
        Self { app, name }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        held(&self.app.helping.turns).remove(&self.name);
    }
}

/// A question of the main computer to the model that it has now. The answer passes through as it is written.
async fn pass_on(State(app): Here, Path(turn): Path<String>, method: Method, question: Bytes) -> Answer {
    let model = held(&app.helping.turns).get(&turn).cloned();
    let (address, key) = model.ok_or_else(|| Oops::missing("This model is no longer kept for you."))?;
    let ask = app.helping.http.request(method, format!("{address}/v1/chat/completions")).bearer_auth(key);
    let answer = ask.header(CONTENT_TYPE, "application/json").body(question).send().await;
    let answer = answer.map_err(|_| Oops::new(StatusCode::BAD_GATEWAY, "failed", "The model does not answer."))?;
    let kind = answer.headers().get(CONTENT_TYPE).cloned();
    let mut out = Response::new(Body::empty());
    *out.status_mut() = answer.status();
    if let Some(kind) = kind {
        out.headers_mut().insert(CONTENT_TYPE, kind);
    }
    *out.body_mut() = Body::from_stream(answer.bytes_stream());
    Ok(out)
}

/// The main computer does not need this one any more.
async fn leave(State(app): Here) -> Answer<StatusCode> {
    app.desk.pcs.forget_main()?;
    Ok(StatusCode::NO_CONTENT)
}

/// The settings that belong to the models here. Nothing else can be read or changed from there.
async fn settings_here(State(app): Here) -> Json<Value> {
    Json(json!({ "now": app.desk.settings.get().local, "usual": settings::Local::default() }))
}

async fn change_settings(State(app): Here, Input(change): Input<Value>) -> Answer<Json<Value>> {
    if !change.is_object() {
        return Err(Oops::bad("Say what to change."));
    }
    window::change_settings(&app, &json!({ "local": change }), false).await?;
    Ok(settings_here(State(app)).await)
}

async fn change_model(State(app): Here, Input(c): Input<window::local::Change>) -> Answer<StatusCode> {
    app.desk.local.change_from_there(&c.id, c.tuning)?;
    Ok(StatusCode::NO_CONTENT)
}

// Speaking and listening for the main computer. What the user wants is said there, not here.

#[derive(Deserialize)]
struct Speech {
    how: Voice,
}

async fn voice(State(app): Here, Input(s): Input<Speech>) -> Json<Value> {
    Json(app.desk.local.small_view(&s.how).await)
}

#[derive(Deserialize)]
struct SetUp {
    models: Vec<String>,
}

async fn set_up_voice(State(app): Here, Input(s): Input<SetUp>) -> Answer<StatusCode> {
    app.desk.local.set_up_small(&s.models).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Wake {
    does: Does,
    how: Voice,
}

async fn wake_voice(State(app): Here, Input(w): Input<Wake>) -> Answer<StatusCode> {
    app.desk.local.wake_small(w.does, &w.how).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Hear {
    /// In JSON.
    how: String,
}

async fn hear(State(app): Here, Words(h): Words<Hear>, sound: Bytes) -> Answer<Json<Value>> {
    let how: Voice = serde_json::from_str(&h.how).map_err(|e| Oops::bad(e.to_string()))?;
    Ok(Json(json!({ "text": app.desk.local.hear(&sound, &how).await? })))
}

#[derive(Deserialize)]
struct Say {
    text: String,
    how: Voice,
}

async fn say(State(app): Here, Input(s): Input<Say>) -> Answer<Response> {
    let sound = app.desk.local.say(&s.text, &s.how).await?;
    Ok(([(CONTENT_TYPE, "audio/wav")], sound).into_response())
}

#[derive(Deserialize)]
struct Texts {
    texts: Vec<String>,
}

/// What texts mean, as numbers.
async fn meaning(State(app): Here, Input(t): Input<Texts>) -> Answer<Json<Value>> {
    let (model, numbers) = app.desk.local.numbers(&t.texts).await?;
    let numbers: Vec<String> = numbers.iter().map(|n| n.to_text()).collect();
    Ok(Json(json!({ "model": model, "numbers": numbers })))
}
