use super::*;
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};

const SOON: Duration = Duration::from_secs(20);

fn me() -> Me {
    Me { name: "bench".into(), title: "Bench".into(), version: "1.0".into() }
}
fn no() -> CancellationToken {
    CancellationToken::new()
}
fn echo() -> Value {
    json!({ "name": "echo", "title": "Say it again", "description": "Gives back the text.",
        "inputSchema": { "type": "object", "properties": { "text": { "type": "string", "x-mcp-header": "Text" } }, "required": ["text"] },
        "annotations": { "readOnlyHint": true } })
}

/// What a pretended server answers. None: it stays silent.
fn answers(kind: &str, message: &Value) -> Option<Value> {
    let id = message.get("id")?.clone();
    let good = |v: Value| Some(json!({ "jsonrpc": "2.0", "id": id, "result": v }));
    let bad = |code: i64, text: &str, data: Value| {
        Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": text, "data": data } }))
    };
    let new = matches!(kind, "modern" | "future");
    match message["method"].as_str()? {
        "server/discover" if kind == "modern" => good(json!({
            "resultType": "complete", "supportedVersions": [MODERN, "2025-11-25"], "capabilities": { "tools": {} },
            "instructions": "Be kind.", "ttlMs": 1000, "cacheScope": "public",
            "_meta": { SERVER: { "name": "newer", "version": "3" } } })),
        "server/discover" if kind == "future" => {
            bad(-32022, "Unsupported protocol version", json!({ "supported": ["2031-01-01"], "requested": MODERN }))
        }
        "server/discover" if kind == "silent" => None,
        "initialize" if !new => good(json!({
            "protocolVersion": if kind == "ancient" { "2023-01-01" } else { "2025-06-18" }, "capabilities": { "tools": {} },
            "serverInfo": { "name": "older", "version": "2" } })),
        "tools/list" if new && message["params"]["_meta"][VERSION] != MODERN => bad(-32602, "no version", Value::Null),
        "tools/list" if !new && !message["params"]["_meta"].is_null() => bad(-32602, "too new", Value::Null),
        "tools/list" => match message["params"]["cursor"].as_str() {
            None => good(
                json!({ "tools": [echo(), { "name": "broken", "inputSchema": { "type": "array" } }], "nextCursor": "two" }),
            ),
            Some(_) => {
                good(json!({ "tools": [{ "name": "slow", "inputSchema": { "type": "object" } }, { "name": "quit" }] }))
            }
        },
        "tools/call" => match message["params"]["name"].as_str()? {
            "echo" => good(json!({ "content": [
                { "type": "text", "text": message["params"]["arguments"]["text"] },
                { "type": "image", "mimeType": "image/png", "data": "iVBORw==" },
                { "type": "resource_link", "uri": "file:///a.txt", "name": "a" } ], "structuredContent": { "n": 1 } })),
            "quit" => {
                if kind != "web" {
                    eprintln!("I have had enough.");
                    std::process::exit(3);
                }
                None
            }
            "ask" => good(json!({ "resultType": "input_required", "inputRequests": {} })),
            _ => None,
        },
        _ => bad(-32601, "Method not found", Value::Null),
    }
}

/// Not a test: the test program starts itself with this one as a server.
#[test]
#[ignore = "a server for the other tests"]
fn pretend() {
    let Ok(kind) = std::env::var("PRETEND") else { return };
    let mut out = std::io::stdout().lock();
    // Without an end of the line, so that the first message sticks to it.
    write!(out, "Server starting on stdio, version {{1}} ").unwrap();
    if kind.starts_with("sleepy") {
        std::thread::sleep(Duration::from_millis(3_000));
    }
    let mut first = true;
    // One that knows both ways keeps to the greeting it heard last.
    let mut both = "modern";
    for line in std::io::stdin().lock().lines() {
        let message: Value = serde_json::from_str(&line.unwrap()).unwrap();
        if kind == "strict" && std::mem::take(&mut first) && message["method"] != "initialize" {
            eprintln!("expected initialize");
            std::process::exit(1);
        }
        if message["method"] == "notifications/initialized" {
            // Older servers may ask the client something at any time.
            writeln!(out, r#"{{"jsonrpc":"2.0","id":"p1","method":"ping"}}"#).unwrap();
            writeln!(out, r#"{{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}}"#).unwrap();
        }
        if message["id"] == "p1" {
            eprintln!("the ping came back: {}", message["result"]);
        }
        if message["method"] == "notifications/cancelled" {
            eprintln!("taken back: {}", message["params"]["requestId"]);
        }
        match message["method"].as_str() {
            Some("server/discover") => both = "modern",
            Some("initialize") => both = "classic",
            _ => {}
        }
        if let Some(greeting @ ("server/discover" | "initialize")) = message["method"].as_str() {
            eprintln!("greeted with {greeting}");
        }
        let kind = match kind.as_str() {
            "sleepy both" | "both" => both,
            "sleepy" => "modern",
            other => other,
        };
        if let Some(answer) = answers(kind, &message) {
            writeln!(out, "{answer}").unwrap();
        }
        out.flush().unwrap();
    }
}

fn program(kind: &str) -> Target {
    let mut launch = Launch::new(
        std::env::current_exe().unwrap(),
        &["--exact", "tests::pretend", "--ignored", "--nocapture", "--test-threads=1"],
        &std::env::temp_dir(),
    );
    launch.input = Some(vec![]);
    launch.set = vec![("PRETEND".into(), kind.into())];
    Target::Program(launch)
}

async fn said(peer: &Peer, what: &str) {
    for _ in 0..100 {
        if peer.log().contains(what) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    panic!("{what:?} is not in: {}", peer.log());
}

#[tokio::test]
async fn programs_of_every_age_are_understood() {
    for (kind, name, protocol) in [
        ("modern", "newer", MODERN),
        ("classic", "older", "2025-06-18"),
        // Ends when it hears anything but the handshake.
        ("strict", "older", "2025-06-18"),
        // Never says that it does not know the question.
        ("silent", "older", "2025-06-18"),
        ("both", "newer", MODERN),
        // Needs so long to start that both greetings wait for it.
        ("sleepy", "newer", MODERN),
        ("sleepy both", "older", "2025-06-18"),
    ] {
        let peer = Peer::connect(program(kind), me(), SOON, "").await.unwrap_or_else(|e| panic!("{kind}: {e}"));
        assert_eq!((peer.hello().name.as_str(), peer.hello().protocol.as_str()), (name, protocol), "{kind}");
        let list = peer.tools(SOON).await.unwrap();
        let names: Vec<&str> = list.tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["echo", "slow", "quit"], "{kind}");
        assert_eq!(list.left_out, ["broken: its arguments are not an object."], "{kind}");
        let reply = peer.call(&list.tools[0], &json!({ "text": "hello" }), &no(), SOON).await.unwrap();
        assert_eq!(reply.blocks[0], Block::Text("hello".into()), "{kind}");
        assert_eq!(reply.blocks[1], Block::Data { mime: "image/png".into(), bytes: vec![0x89, b'P', b'N', b'G'] });
        assert_eq!(reply.structured, Some(json!({ "n": 1 })));
        assert!(peer.log().contains("Server starting"), "what is no message goes to the log: {}", peer.log());
        if name == "older" {
            said(&peer, "the ping came back: {}").await;
            assert!(peer.list_changed(), "{kind}");
        }
        peer.close().await;
        assert!(!peer.alive(), "{kind}");
    }
}

#[tokio::test]
async fn what_a_program_spoke_the_last_time_is_tried_first() {
    // This one never answers the new greeting. Knowing that saves the wait.
    let peer = Peer::connect(program("silent"), me(), SOON, "2025-06-18").await.unwrap();
    said(&peer, "greeted with initialize").await;
    assert!(!peer.log().contains("greeted with server/discover"), "{}", peer.log());
    assert_eq!(peer.tools(SOON).await.unwrap().tools.len(), 3);
    // A newer version of the program no longer knows the old way.
    let peer = Peer::connect(program("modern"), me(), SOON, "2025-06-18").await.unwrap();
    assert_eq!((peer.hello().protocol.as_str(), peer.tools(SOON).await.unwrap().tools.len()), (MODERN, 3));
}

#[tokio::test]
async fn a_program_that_cannot_be_used_says_why() {
    let why = async |kind: &str| Peer::connect(program(kind), me(), SOON, "").await.err().unwrap().to_string();
    assert!(why("future").await.contains("2031-01-01"));
    assert!(why("ancient").await.contains("2023-01-01"));
    let nothing = Launch::new("C:/no/such/program.exe".into(), &[], &std::env::temp_dir());
    assert!(matches!(Peer::connect(Target::Program(nothing), me(), SOON, "").await, Err(Fault::Down(_))));
}

#[tokio::test]
async fn waiting_ends_when_it_should() {
    let peer = Peer::connect(program("classic"), me(), SOON, "").await.unwrap();
    let tools = peer.tools(SOON).await.unwrap().tools;
    let short = Duration::from_millis(150);
    assert_eq!(peer.call(&tools[1], &json!({}), &no(), short).await, Err(Fault::Timeout));
    said(&peer, "taken back").await;
    let cancel = no();
    let stop = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        stop.cancel();
    });
    assert_eq!(peer.call(&tools[1], &json!({}), &cancel, SOON).await, Err(Fault::Cancelled));
    // It dies in the middle: that is said at once, with its last words.
    let Err(Fault::Down(why)) = peer.call(&tools[2], &json!({}), &no(), SOON).await else { panic!() };
    assert!(why.contains("I have had enough."), "{why}");
    assert!(!peer.alive());
    assert!(matches!(peer.call(&tools[0], &json!({ "text": "x" }), &no(), SOON).await, Err(Fault::Down(_))));
}

// Over the web --------------------------------------------------------------------------------------

#[derive(Clone)]
struct House {
    kind: &'static str,
    seen: Arc<Mutex<Vec<(HeaderMap, Value)>>>,
}

async fn door(State(h): State<House>, headers: HeaderMap, body: Bytes) -> Response {
    let message: Value = serde_json::from_slice(&body).unwrap();
    h.seen.lock().unwrap().push((headers.clone(), message.clone()));
    if headers.get("authorization").is_none_or(|v| v != "Bearer secret") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let method = message["method"].as_str().unwrap_or("").to_string();
    if h.kind == "classic" {
        if method == "server/discover" {
            return (StatusCode::BAD_REQUEST, "Bad Request: no valid session ID provided").into_response();
        }
        if method != "initialize" && headers.get("mcp-session-id").is_none_or(|v| v != "s-1") {
            return StatusCode::NOT_FOUND.into_response();
        }
        if message.get("id").is_none() {
            return StatusCode::ACCEPTED.into_response();
        }
        let answer = answers("web", &message).unwrap();
        // As a stream, with something else before the answer.
        let news = r#"{"jsonrpc":"2.0","method":"notifications/progress","params":{}}"#;
        let text = format!("event: message\ndata: {news}\n\nevent: message\ndata: {answer}\n\n");
        return ([("content-type", "text/event-stream"), ("mcp-session-id", "s-1")], text).into_response();
    }
    match answers(h.kind, &message) {
        Some(v) if v["error"].is_object() => (StatusCode::BAD_REQUEST, axum::Json(v)).into_response(),
        Some(v) => axum::Json(v).into_response(),
        None => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn house(kind: &'static str) -> (Url, House) {
    let h = House { kind, seen: Arc::default() };
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap()).parse().unwrap();
    let app = Router::new().route("/mcp", post(door)).with_state(h.clone());
    tokio::spawn(async move { axum::serve(listener, app).await });
    (url, h)
}

fn reach(url: &Url, token: &str) -> Target {
    Target::Web { url: url.clone(), headers: vec![("Authorization".into(), format!("Bearer {token}"))] }
}

#[tokio::test]
async fn both_ages_are_understood_over_the_web() {
    for (kind, protocol) in [("modern", MODERN), ("classic", "2025-06-18")] {
        let (url, h) = house(kind).await;
        let peer = Peer::connect(reach(&url, "secret"), me(), SOON, "").await.unwrap_or_else(|e| panic!("{kind}: {e}"));
        assert_eq!(peer.hello().protocol, protocol);
        let tools = peer.tools(SOON).await.unwrap().tools;
        let reply = peer.call(&tools[0], &json!({ "text": "schöne Grüße" }), &no(), SOON).await.unwrap();
        assert_eq!(reply.blocks[0], Block::Text("schöne Grüße".into()));
        let seen = h.seen.lock().unwrap();
        let (headers, body) = seen.last().unwrap();
        let header = |name: &str| headers.get(name).map(|v| v.to_str().unwrap().to_string());
        assert_eq!(header("mcp-protocol-version").as_deref(), Some(protocol));
        if kind == "modern" {
            assert_eq!(header("mcp-method").as_deref(), Some("tools/call"));
            assert_eq!(header("mcp-name").as_deref(), Some("echo"));
            assert_eq!(header("mcp-param-text").as_deref(), Some("=?base64?c2Now7ZuZSBHcsO8w59l?="));
            assert_eq!(body["params"]["_meta"][CLIENT]["name"], "bench");
        } else {
            assert_eq!(header("mcp-session-id").as_deref(), Some("s-1"));
            assert!(header("mcp-method").is_none() && body["params"].get("_meta").is_none());
        }
    }
}

#[tokio::test]
async fn trouble_over_the_web_is_named() {
    let (url, _) = house("modern").await;
    assert_eq!(Peer::connect(reach(&url, "wrong"), me(), SOON, "").await.err(), Some(Fault::SignIn));
    let (url, _) = house("future").await;
    let why = Peer::connect(reach(&url, "secret"), me(), SOON, "").await.err().unwrap().to_string();
    assert!(why.contains("2031-01-01"), "{why}");
    let elsewhere = url.join("/other").unwrap();
    let why = Peer::connect(reach(&elsewhere, "secret"), me(), SOON, "").await.err().unwrap().to_string();
    assert!(why.contains("no such server"), "{why}");
    let nobody: Url = "http://127.0.0.1:9/mcp".parse().unwrap();
    assert!(matches!(Peer::connect(reach(&nobody, "x"), me(), SOON, "").await.err(), Some(Fault::Down(_))));
    // A server that wants an answer from the user in the middle of its work.
    let (url, _) = house("modern").await;
    let peer = Peer::connect(reach(&url, "secret"), me(), SOON, "").await.unwrap();
    let ask = Tool { name: "ask".into(), ..Default::default() };
    assert!(matches!(peer.call(&ask, &json!({}), &no(), SOON).await, Err(Fault::Odd(_))));
}

#[test]
fn tools_are_read_with_care() {
    let tool = |v: Value| read_tool(&v);
    let good = tool(echo()).unwrap();
    assert!(good.read_only && good.destructive.is_none() && good.title == "Say it again");
    assert_eq!(good.headers, [("text".to_string(), "Text".to_string())]);
    for (what, schema) in [
        ("no such type", json!({ "type": "object", "properties": { "a": { "type": "wrong" } } })),
        (
            "a header with a space",
            json!({ "type": "object", "properties": { "a": { "type": "string", "x-mcp-header": "a b" } } }),
        ),
        (
            "a list in a header",
            json!({ "type": "object", "properties": { "a": { "type": "array", "x-mcp-header": "A" } } }),
        ),
        (
            "the same header twice",
            json!({ "type": "object", "properties": {
            "a": { "type": "string", "x-mcp-header": "X" }, "b": { "type": "string", "x-mcp-header": "x" } } }),
        ),
    ] {
        assert!(tool(json!({ "name": "t", "inputSchema": schema })).is_err(), "{what}");
    }
    assert!(tool(json!({ "name": "with space" })).is_err() && tool(json!({ "name": "" })).is_err());
    assert_eq!(tool(json!({ "name": "none" })).unwrap().input["type"], "object");
    assert_eq!(safe_header("plain text"), "plain text");
    assert_eq!(safe_header(" a"), "=?base64?IGE=?=");
    assert!(safe_header("a\r\nX-Evil: 1").starts_with("=?base64?"));
}
