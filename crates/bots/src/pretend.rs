//! Stand-ins for the servers of Telegram and Discord. They answer as the documentation says, keep what they were asked, and
//! never reach the internet.

use crate::discord::number_at;
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

pub const TELEGRAM: &str = "123456789:AApretend-token-for-the-tests-only_0";
/// Who writes to the bots here.
pub const OWNER: i64 = 4711;

/// What was asked for, in order, and how to wait until it was.
#[derive(Default)]
struct Calls {
    all: Mutex<Vec<(String, Value)>>,
    new: Notify,
}

impl Calls {
    fn add(&self, method: &str, body: Value) {
        self.all.lock().unwrap().push((method.into(), body));
        self.new.notify_waiters();
    }

    fn of(&self, method: &str) -> Vec<Value> {
        self.all.lock().unwrap().iter().filter(|(m, _)| m == method).map(|(_, b)| b.clone()).collect()
    }

    fn lines(&self) -> Vec<String> {
        self.all.lock().unwrap().iter().map(|(m, b)| format!("{m} {b}")).collect()
    }

    /// Waits until there are so many of them.
    async fn until(&self, method: &str, n: usize) -> Vec<Value> {
        let enough = async {
            loop {
                let new = self.new.notified();
                let all = self.of(method);
                if all.len() >= n {
                    return all;
                }
                new.await;
            }
        };
        let said = tokio::time::timeout(Duration::from_secs(30), enough).await;
        said.unwrap_or_else(|_| {
            let all = self.all.lock().unwrap();
            let list: Vec<String> = all
                .iter()
                .map(|(m, b)| format!("{m} {}", b.to_string().chars().take(200).collect::<String>()))
                .collect();
            panic!("{method} did not come {n} times. What came:\n{}", list.join("\n"))
        })
    }
}

struct Refusal {
    method: String,
    code: u16,
    words: String,
    times: usize,
}

fn refused(all: &Mutex<Vec<Refusal>>, method: &str) -> Option<(u16, String)> {
    let mut all = all.lock().unwrap();
    let one = all.iter_mut().find(|r| r.method == method && r.times > 0)?;
    one.times -= 1;
    Some((one.code, one.words.clone()))
}

#[derive(Default)]
struct There {
    calls: Calls,
    refusals: Mutex<Vec<Refusal>>,
    updates: Mutex<Vec<Value>>,
    came: Notify,
    /// The numbers of the next update, message and topic.
    next: Mutex<(i64, i64, i64)>,
    files: Mutex<HashMap<String, Vec<u8>>>,
    about: Mutex<String>,
    no_topics: Mutex<bool>,
    slow: Mutex<Option<(String, Duration)>>,
}

#[derive(Clone)]
pub struct Telegram {
    pub address: String,
    there: Arc<There>,
}

impl Telegram {
    pub async fn start() -> Self {
        let there = Arc::new(There { next: Mutex::new((500, 1, 100)), ..There::default() });
        let router = Router::new()
            .route("/{bot}/{method}", any(asked))
            .route("/file/{bot}/{*path}", get(file))
            .with_state(there.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        Self { address, there }
    }

    pub fn calls(&self, method: &str) -> Vec<Value> {
        self.there.calls.of(method)
    }

    pub async fn until(&self, method: &str, n: usize) -> Vec<Value> {
        self.there.calls.until(method, n).await
    }

    /// The next `times` calls of this kind are answered with this.
    pub fn refuse(&self, method: &str, code: u16, words: &str, times: usize) {
        self.there.refusals.lock().unwrap().push(Refusal { method: method.into(), code, words: words.into(), times });
    }

    /// From now on every call of this kind takes so long.
    pub fn slow(&self, method: &str, time: Duration) {
        *self.there.slow.lock().unwrap() = Some((method.into(), time));
    }

    pub fn describe(&self, words: &str) {
        *self.there.about.lock().unwrap() = words.into();
    }

    pub fn topics(&self, yes: bool) {
        *self.there.no_topics.lock().unwrap() = !yes;
    }

    pub fn file(&self, id: &str, bytes: &[u8]) {
        self.there.files.lock().unwrap().insert(id.into(), bytes.into());
    }

    fn update(&self, mut update: Value) -> i64 {
        let mut next = self.there.next.lock().unwrap();
        next.0 += 1;
        update["update_id"] = next.0.into();
        self.there.updates.lock().unwrap().push(update);
        self.there.came.notify_waiters();
        next.0
    }

    /// The owner sends this. Returns the number of the update.
    pub fn says(&self, text: &str) -> i64 {
        self.comes(json!({ "text": text }))
    }

    pub fn says_in(&self, topic: i64, text: &str) -> i64 {
        self.comes(json!({ "text": text, "message_thread_id": topic, "is_topic_message": true }))
    }

    /// A message with these fields. What is missing is as usual.
    pub fn comes(&self, message: Value) -> i64 {
        let mut whole = json!({
            "from": { "id": OWNER, "is_bot": false, "first_name": "Tea", "last_name": "Drinker" },
            "chat": { "id": OWNER, "type": "private" },
        });
        let number = {
            let mut next = self.there.next.lock().unwrap();
            next.1 += 1;
            next.1
        };
        whole["message_id"] = number.into();
        whole["date"] = (an_hour_ago() / 1_000 + number * 10).into();
        for (name, value) in message.as_object().unwrap() {
            whole[name] = value.clone();
        }
        self.update(json!({ "message": whole }))
    }

    pub fn presses(&self, data: &str, message: i64) -> i64 {
        self.presses_as(OWNER, data, message)
    }

    pub fn presses_as(&self, who: i64, data: &str, message: i64) -> i64 {
        let chat = json!({ "message_id": message, "chat": { "id": who, "type": "private" }, "date": 1 });
        let from = json!({ "id": who, "is_bot": false, "first_name": "Tea" });
        self.update(json!({ "callback_query": { "id": format!("press-{message}"), "from": from, "message": chat, "data": data } }))
    }

    pub fn stops(&self, draft: i64) -> i64 {
        let chat = json!({ "id": OWNER, "type": "private" });
        self.update(json!({ "stopped_message_generation": { "chat": chat, "draft_id": draft } }))
    }

    pub fn stops_in(&self, topic: i64, draft: i64) -> i64 {
        let chat = json!({ "id": OWNER, "type": "private" });
        self.update(
            json!({ "stopped_message_generation": { "chat": chat, "message_thread_id": topic, "draft_id": draft } }),
        )
    }
}

/// Messages come ten seconds after each other, unless they say something else.
fn an_hour_ago() -> i64 {
    static AT: LazyLock<i64> = LazyLock::new(|| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        now.as_millis() as i64 - 3_600_000
    });
    *AT
}

fn no(code: u16, words: &str) -> Response {
    let mut body = json!({ "ok": false, "error_code": code, "description": words });
    if let Some(after) = words.split("retry after ").nth(1) {
        body["parameters"] = json!({ "retry_after": after.parse::<u64>().unwrap() });
    }
    (StatusCode::from_u16(code).unwrap(), axum::Json(body)).into_response()
}

async fn asked(State(there): State<Arc<There>>, Path((bot, method)): Path<(String, String)>, body: Bytes) -> Response {
    if bot != format!("bot{TELEGRAM}") {
        return no(401, "Unauthorized");
    }
    let body = serde_json::from_slice(&body).unwrap_or_else(|_| json!({ "form": String::from_utf8_lossy(&body) }));
    if method != "getUpdates" {
        there.calls.add(&method, body.clone());
    }
    let slow = there.slow.lock().unwrap().clone();
    if let Some((_, time)) = slow.filter(|s| s.0 == method) {
        tokio::time::sleep(time).await;
    }
    if let Some((code, words)) = refused(&there.refusals, &method) {
        return no(code, &words);
    }
    let result = match method.as_str() {
        "getUpdates" => updates(&there, &body).await,
        "getMe" => json!({ "id": 123_456_789, "is_bot": true, "first_name": "Tea Helper", "username": "tea_helper_bot",
            "has_topics_enabled": !*there.no_topics.lock().unwrap() }),
        "getMyDescription" => json!({ "description": *there.about.lock().unwrap() }),
        "getFile" => match there.files.lock().unwrap().contains_key(body["file_id"].as_str().unwrap_or("")) {
            true => {
                json!({ "file_id": body["file_id"], "file_path": format!("documents/{}", body["file_id"].as_str().unwrap()) })
            }
            false => return no(400, "Bad Request: invalid file_id"),
        },
        "createForumTopic" => {
            let mut next = there.next.lock().unwrap();
            next.2 += 1;
            json!({ "message_thread_id": next.2 - 1, "name": body["name"] })
        }
        "sendRichMessage" | "sendMessage" | "sendDocument" | "sendPhoto" => {
            let mut next = there.next.lock().unwrap();
            next.1 += 1;
            json!({ "message_id": next.1 })
        }
        _ => json!(true),
    };
    axum::Json(json!({ "ok": true, "result": result })).into_response()
}

async fn updates(there: &There, body: &Value) -> Value {
    let end = tokio::time::Instant::now() + Duration::from_secs(body["timeout"].as_u64().unwrap_or(0));
    loop {
        let came = there.came.notified();
        {
            let mut all = there.updates.lock().unwrap();
            if let Some(from) = body["offset"].as_i64() {
                all.retain(|u| u["update_id"].as_i64().unwrap() >= from);
            }
            if !all.is_empty() {
                return json!(*all);
            }
        }
        if tokio::time::timeout_at(end, came).await.is_err() {
            return json!([]);
        }
    }
}

async fn file(State(there): State<Arc<There>>, Path((bot, path)): Path<(String, String)>) -> Response {
    let files = there.files.lock().unwrap();
    match files.get(path.trim_start_matches("documents/")).filter(|_| bot == format!("bot{TELEGRAM}")) {
        // Sent in pieces, so that its length is not known before.
        Some(bytes) => {
            let pieces: Vec<Result<Vec<u8>, std::io::Error>> = bytes.chunks(4).map(|c| Ok(c.to_vec())).collect();
            Body::from_stream(futures_util::stream::iter(pieces)).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

// Discord ----------------------------------------------------------------------------------------

pub const DISCORD: &str = "NzAwMDAwMDAwMDAw.pretend.token-for-the-tests-only";
/// The chat of the owner with the bot.
pub const CHAT: &str = "8800";

struct Line {
    /// Everything that was ever sent, so that a line which broke can go on.
    events: Mutex<Vec<Value>>,
    /// What does not count as an event, such as "open a new line".
    other: tokio::sync::broadcast::Sender<Value>,
    new: Notify,
    close: tokio::sync::broadcast::Sender<Option<u16>>,
    /// The number of sessions so far. The last one is known, all before it are forgotten.
    sessions: Mutex<(usize, bool)>,
    beat: Mutex<u64>,
    deaf: Mutex<bool>,
    left: Mutex<u64>,
}

struct Server {
    calls: Calls,
    refusals: Mutex<Vec<(Refusal, u64)>>,
    line: Line,
    line_address: String,
    messages: Mutex<Vec<Value>>,
    next: Mutex<i64>,
    files: Mutex<HashMap<String, Vec<u8>>>,
    team: Mutex<bool>,
    /// So many messages in a turn, and how long one takes.
    turns: Mutex<(usize, f64, usize)>,
}

#[derive(Clone)]
pub struct Discord {
    pub address: String,
    there: Arc<Server>,
}

impl Discord {
    pub async fn start() -> Self {
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let line = Line {
            events: Mutex::default(),
            other: tokio::sync::broadcast::channel(20).0,
            new: Notify::new(),
            close: tokio::sync::broadcast::channel(20).0,
            sessions: Mutex::new((0, false)),
            beat: Mutex::new(41_250),
            deaf: Mutex::new(false),
            left: Mutex::new(999),
        };
        let there = Arc::new(Server {
            calls: Calls::default(),
            refusals: Mutex::default(),
            line,
            line_address: format!("ws://{}", socket.local_addr().unwrap()),
            messages: Mutex::default(),
            next: Mutex::new(number_at(an_hour_ago())),
            files: Mutex::default(),
            team: Mutex::new(false),
            turns: Mutex::new((usize::MAX, 0.0, 0)),
        });
        let lines = there.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = socket.accept().await {
                tokio::spawn(hold(lines.clone(), stream));
            }
        });
        let router = Router::new().fallback(any(rest)).with_state(there.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        Self { address, there }
    }

    /// Requests by their method and path, and what was said on the line: "line 2" is the beginning, "line 1" a beat.
    pub fn calls(&self, what: &str) -> Vec<Value> {
        self.there.calls.of(what)
    }

    /// All of them, in their order.
    pub fn all(&self) -> Vec<String> {
        self.there.calls.lines()
    }

    pub async fn until(&self, what: &str, n: usize) -> Vec<Value> {
        self.there.calls.until(what, n).await
    }

    pub fn refuse(&self, what: &str, status: u16, code: u64, words: &str, times: usize) {
        let refusal = Refusal { method: what.into(), code: status, words: words.into(), times };
        self.there.refusals.lock().unwrap().push((refusal, code));
    }

    pub fn team(&self, yes: bool) {
        *self.there.team.lock().unwrap() = yes;
    }

    pub fn file(&self, name: &str, bytes: &[u8]) {
        self.there.files.lock().unwrap().insert(name.into(), bytes.into());
    }

    pub fn beat(&self, milliseconds: u64) {
        *self.there.line.beat.lock().unwrap() = milliseconds;
    }

    /// It does not answer to beats.
    pub fn deaf(&self, yes: bool) {
        *self.there.line.deaf.lock().unwrap() = yes;
    }

    pub fn lines_left(&self, n: u64) {
        *self.there.line.left.lock().unwrap() = n;
    }

    /// So many messages may be sent in so many seconds.
    pub fn turns(&self, messages: usize, seconds: f64) {
        *self.there.turns.lock().unwrap() = (messages, seconds, 0);
    }

    /// Without a code the line just ends.
    pub fn break_line(&self, code: Option<u16>) {
        self.there.line.close.send(code).unwrap();
    }

    /// The session is too old to go on.
    pub fn forget(&self) {
        self.there.line.sessions.lock().unwrap().1 = false;
    }

    pub fn sends(&self, what: Value) {
        self.there.line.other.send(what).unwrap();
    }

    fn number(&self) -> i64 {
        let mut next = self.there.next.lock().unwrap();
        *next += 10_000 << 22;
        *next
    }

    fn event(&self, kind: &str, data: Value) {
        let mut events = self.there.line.events.lock().unwrap();
        let number = events.len() + 1;
        events.push(json!({ "op": 0, "t": kind, "s": number, "d": data }));
        self.there.line.new.notify_waiters();
    }

    /// The owner writes this. Returns the number of the message.
    pub fn says(&self, text: &str) -> i64 {
        self.comes(json!({ "content": text }))
    }

    /// A message with these fields. What is missing is as usual.
    pub fn comes(&self, message: Value) -> i64 {
        let number = self.number();
        let mut whole = json!({
            "id": number.to_string(),
            "channel_id": CHAT,
            "channel_type": 1,
            "type": 0,
            "author": { "id": OWNER.to_string(), "username": "tea.drinker", "global_name": "Tea Drinker" },
            "attachments": [],
        });
        for (name, value) in message.as_object().unwrap() {
            whole[name] = value.clone();
        }
        self.there.messages.lock().unwrap().push(whole.clone());
        self.event("MESSAGE_CREATE", whole);
        number
    }

    fn chosen(&self, kind: u8, mut more: Value) {
        let number = self.number();
        more["id"] = number.to_string().into();
        more["token"] = format!("token-{number}").into();
        more["type"] = kind.into();
        more["channel_id"] = CHAT.into();
        more["user"] = json!({ "id": OWNER.to_string(), "username": "tea.drinker", "global_name": "Tea Drinker" });
        self.event("INTERACTION_CREATE", more);
    }

    pub fn command(&self, name: &str, text: Option<&str>) {
        let options: Vec<Value> = text.iter().map(|t| json!({ "name": "text", "type": 3, "value": t })).collect();
        self.chosen(2, json!({ "data": { "name": name, "options": options } }));
    }

    pub fn presses(&self, button: &str, message: i64) {
        self.chosen(
            3,
            json!({ "data": { "custom_id": button, "component_type": 2 }, "message": { "id": message.to_string() } }),
        );
    }
}

async fn rest(State(there): State<Arc<Server>>, request: axum::extract::Request) -> Response {
    let (parts, body) = request.into_parts();
    let body = axum::body::to_bytes(body, 64 << 20).await.unwrap();
    let path = parts.uri.path().to_string();
    if let Some(name) = path.strip_prefix("/files/") {
        assert!(!parts.headers.contains_key("authorization"), "a file is fetched without the token");
        let files = there.files.lock().unwrap();
        let pieces: Vec<Result<Vec<u8>, std::io::Error>> = files[name].chunks(4).map(|c| Ok(c.to_vec())).collect();
        return Body::from_stream(futures_util::stream::iter(pieces)).into_response();
    }
    let say = |status: u16, body: Value| (StatusCode::from_u16(status).unwrap(), axum::Json(body)).into_response();
    if parts.headers.get("authorization").is_none_or(|a| a != &format!("Bot {DISCORD}")) {
        return say(401, json!({ "message": "401: Unauthorized", "code": 0 }));
    }
    let method = format!("{} {path}", parts.method);
    let body = serde_json::from_slice(&body).unwrap_or_else(|_| json!({ "form": String::from_utf8_lossy(&body) }));
    there.calls.add(&method, body);
    {
        let mut all = there.refusals.lock().unwrap();
        if let Some((r, code)) = all.iter_mut().find(|(r, _)| r.method == method && r.times > 0) {
            r.times -= 1;
            return say(r.code, json!({ "message": r.words, "code": code, "retry_after": 0.3 }));
        }
    }
    let user = json!({ "id": OWNER.to_string(), "username": "tea.drinker", "global_name": "Tea Drinker" });
    let steps: Vec<&str> = path.trim_matches('/').split('/').collect();
    match (parts.method.as_str(), steps.as_slice()) {
        ("GET", ["applications", "@me"]) => {
            let mut me = json!({ "id": "777", "name": "Tea Helper", "bot_public": true, "owner": user });
            if *there.team.lock().unwrap() {
                me["owner"] = json!({ "id": "1", "username": "team1" });
                me["team"] = json!({ "owner_user_id": OWNER.to_string(), "members": [{ "user": { "id": "5", "username": "other" } }, { "user": user }] });
            }
            say(200, me)
        }
        ("GET", ["gateway", "bot"]) => {
            let limit = json!({ "total": 1000, "remaining": *there.line.left.lock().unwrap(), "reset_after": 14_400_000, "max_concurrency": 1 });
            say(200, json!({ "url": there.line_address, "shards": 1, "session_start_limit": limit }))
        }
        ("POST", ["users", "@me", "channels"]) => say(200, json!({ "id": CHAT, "type": 1 })),
        ("GET", ["channels", _, "messages"]) => {
            let query = parts.uri.query().unwrap_or("");
            let after: i64 = query.split('&').find_map(|q| q.strip_prefix("after=")).unwrap().parse().unwrap();
            let all = there.messages.lock().unwrap();
            let new = |m: &&Value| m["id"].as_str().unwrap().parse::<i64>().unwrap() > after;
            say(200, all.iter().rev().filter(new).cloned().collect())
        }
        ("POST", ["channels", _, "messages"]) => {
            let number = {
                let mut next = there.next.lock().unwrap();
                *next += 1;
                *next
            };
            let mut response = say(200, json!({ "id": number.to_string() }));
            let mut turns = there.turns.lock().unwrap();
            turns.2 += 1;
            if turns.2.is_multiple_of(turns.0) {
                response.headers_mut().insert("x-ratelimit-remaining", "0".parse().unwrap());
                response.headers_mut().insert("x-ratelimit-reset-after", turns.1.to_string().parse().unwrap());
            }
            response
        }
        ("PATCH", _) => say(200, json!({ "id": "1" })),
        ("PUT", _) => say(200, json!([])),
        ("DELETE", _) | ("POST", ["interactions", ..]) => StatusCode::NO_CONTENT.into_response(),
        _ => say(404, json!({ "message": "404: Not Found", "code": 0 })),
    }
}

/// One open line.
async fn hold(there: Arc<Server>, stream: tokio::net::TcpStream) {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::tungstenite::protocol::CloseFrame;
    let line = &there.line;
    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
    let (mut close, mut other) = (line.close.subscribe(), line.other.subscribe());
    let hello = json!({ "op": 10, "d": { "heartbeat_interval": *line.beat.lock().unwrap() } });
    socket.send(Message::text(hello.to_string())).await.unwrap();
    // The number of the last event that this line has sent. None: it has not begun.
    let mut sent: Option<usize> = None;
    loop {
        let new = line.new.notified();
        let due: Vec<Value> = match sent {
            Some(n) => line.events.lock().unwrap()[n..].to_vec(),
            None => Vec::new(),
        };
        if !due.is_empty() {
            for event in due {
                sent = event["s"].as_u64().map(|n| n as usize);
                if socket.send(Message::text(event.to_string())).await.is_err() {
                    return;
                }
            }
            continue;
        }
        let came = tokio::select! {
            _ = new => continue,
            Ok(what) = other.recv() => {
                let _ = socket.send(Message::text(what.to_string())).await;
                continue;
            }
            Ok(code) = close.recv() => {
                if let Some(code) = code {
                    let _ = socket.close(Some(CloseFrame { code: code.into(), reason: "why it was".into() })).await;
                }
                return;
            }
            came = socket.next() => came,
        };
        let text = match came {
            Some(Ok(Message::Text(text))) => text,
            Some(Ok(Message::Close(why))) => {
                return there.calls.add("line closed", json!(why.map(|w| u16::from(w.code))));
            }
            Some(Ok(_)) => continue,
            _ => return,
        };
        let said: Value = serde_json::from_str(&text).unwrap();
        let op = said["op"].as_u64().unwrap();
        there.calls.add(&format!("line {op}"), said.clone());
        let answer = match op {
            1 if *line.deaf.lock().unwrap() => continue,
            1 => json!({ "op": 11 }),
            2 => {
                let mut sessions = line.sessions.lock().unwrap();
                *sessions = (sessions.0 + 1, true);
                let mut events = line.events.lock().unwrap();
                let ready = json!({ "session_id": format!("session-{}", sessions.0), "resume_gateway_url": there.line_address });
                let number = events.len() + 1;
                let ready = json!({ "op": 0, "t": "READY", "s": number, "d": ready });
                events.push(ready.clone());
                sent = Some(number);
                ready
            }
            6 => {
                let sessions = line.sessions.lock().unwrap();
                if !sessions.1 || said["d"]["session_id"] != format!("session-{}", sessions.0) {
                    json!({ "op": 9, "d": false })
                } else {
                    let from = said["d"]["seq"].as_u64().unwrap() as usize;
                    sent = Some(from);
                    json!({ "op": 0, "t": "RESUMED", "s": from, "d": {} })
                }
            }
            _ => continue,
        };
        if socket.send(Message::text(answer.to_string())).await.is_err() {
            return;
        }
    }
}
