//! The whole app from outside, through its doors, with providers that run on this computer.

mod away;
mod brain;
mod by_hand;
mod films;
mod jobs;
mod media;
mod pcs;
mod planned;
mod programs;
mod skills;

use api::app::Plain;
use api::update::Source;
use api::{App, Asset, Pages, Shell, Start, StartError};
use engine::local_models::StandIn;
use mock::folder::Folder;
use mock::{Mock, Reply};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use store::MemorySecrets;

struct Paper;
impl Pages for Paper {
    fn find(&self, path: &str) -> Option<Asset> {
        let (mime, text, forever) = match path {
            "" => {
                ("text/html; charset=utf-8", "<!doctype html><html data-theme=\"system\"><title>window</title>", false)
            }
            "assets/app-1a2b.js" => ("text/javascript", "1", true),
            _ => return None,
        };
        Some(Asset { mime, bytes: text.as_bytes().into(), forever })
    }
}

struct House {
    app: Arc<App>,
    secrets: Arc<MemorySecrets>,
    address: String,
    client: Client,
    /// The last one, so that the app has let go of it when it is removed.
    folder: Folder,
}

impl Drop for House {
    fn drop(&mut self) {
        self.app.close();
    }
}

fn folder() -> Folder {
    Folder::new(&domain::ids::new_id("savhouse"))
}

async fn start(folder: &std::path::Path, secrets: &Arc<MemorySecrets>) -> Result<Arc<App>, StartError> {
    start_with(folder, secrets, StandIn::default()).await
}

async fn start_with(
    folder: &std::path::Path,
    secrets: &Arc<MemorySecrets>,
    stand_in: StandIn,
) -> Result<Arc<App>, StartError> {
    start_in(folder, secrets, stand_in, Arc::new(Plain), Source::default()).await
}

async fn start_in(
    folder: &std::path::Path,
    secrets: &Arc<MemorySecrets>,
    stand_in: StandIn,
    shell: Arc<dyn Shell>,
    updates: Source,
) -> Result<Arc<App>, StartError> {
    let (data, secrets) = (folder.to_path_buf(), secrets.clone());
    App::start(Start { data, secrets, shell, pace: Duration::ZERO, stand_in, updates }).await
}

impl House {
    async fn new() -> Self {
        Self::on(folder(), StandIn::default()).await
    }

    async fn on(folder: Folder, stand_in: StandIn) -> Self {
        let secrets = Arc::new(MemorySecrets::default());
        let app = start_with(&folder, &secrets, stand_in).await.unwrap();
        Self::of(app, folder, secrets).await
    }

    async fn of(app: Arc<App>, folder: Folder, secrets: Arc<MemorySecrets>) -> Self {
        let address = api::open(&app, Arc::new(Paper), 0).await.unwrap();
        let address = address.split("/#").next().unwrap().to_string();
        Self { app, folder, secrets, address, client: Client::new() }
    }

    /// Ends the app and starts it again on the same data. `between` happens while it is closed.
    async fn again(&mut self, between: impl FnOnce(&std::path::Path)) {
        self.again_with(StandIn::default(), between).await;
    }

    async fn again_with(&mut self, stand_in: StandIn, between: impl FnOnce(&std::path::Path)) {
        self.app.close();
        // Something has to stand in its place, so that the last part of it can go. Then its lock is given back.
        let other = folder();
        let old = std::mem::replace(&mut self.app, start(&other, &Arc::default()).await.unwrap());
        for _ in 0..200 {
            if Arc::strong_count(&old) == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        drop(old);
        between(&self.folder);
        for _ in 0..200 {
            match start_with(&self.folder, &self.secrets, stand_in.clone()).await {
                Ok(app) => {
                    std::mem::replace(&mut self.app, app).close();
                    let address = api::open(&self.app, Arc::new(Paper), 0).await.unwrap();
                    self.address = address.split("/#").next().unwrap().to_string();
                    return;
                }
                Err(StartError::AlreadyOpen(_)) => tokio::time::sleep(Duration::from_millis(25)).await,
                Err(e) => panic!("{e}"),
            }
        }
        panic!("it does not start again");
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut r = self.client.request(method, format!("{}/api{path}", self.address)).bearer_auth(&self.app.token);
        if let Some(body) = body {
            r = r.json(&body);
        }
        let r = r.send().await.unwrap();
        let status = r.status();
        let text = r.text().await.unwrap();
        (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }
    async fn get(&self, path: &str) -> Value {
        let (status, body) = self.call(Method::GET, path, None).await;
        assert!(status.is_success(), "GET {path}: {status} {body}");
        body
    }
    async fn post(&self, path: &str, body: Value) -> Value {
        let (status, answer) = self.call(Method::POST, path, Some(body)).await;
        assert!(status.is_success(), "POST {path}: {status} {answer}");
        answer
    }
    async fn refused(&self, method: Method, path: &str, body: Value) -> String {
        let (status, answer) = self.call(method, path, Some(body)).await;
        assert!(status.is_client_error() || status.is_server_error(), "{path}: {status} {answer}");
        answer["error"]["message"].as_str().unwrap_or_default().to_string()
    }

    async fn set(&self, change: Value) {
        let (status, answer) = self.call(Method::PATCH, "/settings", Some(change)).await;
        assert!(status.is_success(), "{answer}");
    }

    /// Waits until a run has come to an end, and returns it.
    async fn ended(&self, run: &Value) -> Value {
        let id = run["id"].as_str().unwrap();
        for _ in 0..1_500 {
            let d = self.get(&format!("/runs/{id}")).await;
            if d["at_work"] == false {
                return d["run"].clone();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the run does not end");
    }

    /// A provider with these models, and an account there.
    async fn connect(&self, id: &str, models: Value) -> Mock {
        self.connect_at(Duration::ZERO, id, models).await
    }
    /// `pace`: its pause between two words.
    async fn connect_at(&self, pace: Duration, id: &str, models: Value) -> Mock {
        let mock = Mock::start(pace).await.unwrap();
        mock.stage().models = Some(json!({ "data": models }));
        self.post("/profiles", json!({ "text": profile(id, &mock.base_url()) })).await;
        let made = self
            .post("/providers/connect", json!({ "provider_id": id, "key": "a-good-key-123", "funded": false }))
            .await;
        assert_eq!(made["account"]["status"], "WORKING", "{made}");
        mock
    }

    /// Opens the door for other programs and makes a key.
    async fn public(&self, scopes: Value) -> (String, String) {
        let mut tries = 0;
        let address = loop {
            // One that is free now can belong to another test a moment later. Then it is the next one.
            let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
            let (status, all) =
                self.call(Method::PATCH, "/settings", Some(json!({ "api": { "on": true, "port": port } }))).await;
            assert!(status.is_success(), "{all}");
            let state = self.get("/state").await;
            tries += 1;
            match state["api"]["address"].as_str() {
                Some(address) => break address.to_string(),
                None => assert!(tries < 5, "{state}"),
            }
        };
        let key = self.post("/keys", json!({ "name": "Test", "scopes": scopes })).await;
        (address, key["secret"].as_str().unwrap().to_string())
    }
}

fn model(id: &str, price: &str) -> Value {
    json!({ "id": id, "name": id, "context_length": 128000, "pricing": { "prompt": price, "completion": price },
        "architecture": { "input_modalities": ["text", "image"], "output_modalities": ["text"] }, "top_provider": { "max_completion_tokens": 8192 },
        "supported_parameters": ["tools", "response_format", "structured_outputs"] })
}

fn profile(id: &str, base_url: &str) -> String {
    format!(
        r#"
        schema = 1
        id = "{id}"
        name = "{id}"
        version = "2026-12-23"
        summary = "-"
        website = "https://example.com"
        protocol = "openai_chat"
        base_url = "{base_url}"
        class = "RECURRING_FREE"
        overage = {{ kind = "stops" }}
        pricing = {{ proof = "catalogue", url = "https://example.com", checked = "2026-12-23" }}
        account = {{ path = "/key" }}
        defaults = {{ streaming = true }}
        [[tier]]
        id = "free"
        label = "Free"
        limit = [{{ metric = "requests", window = "day", limit = 100, scope = "account", source = "published_provider_default" }}]
        [discovery]
        path = "/models"
        prices = {{ at = "/pricing", unit = "token" }}
        [discovery.fields]
        context = ["/context_length"]
        max_output = ["/top_provider/max_completion_tokens"]
        input = ["/architecture/input_modalities"]
        output = ["/architecture/output_modalities"]
        tools = [{{ at = "/supported_parameters", has = "tools" }}]
        structured_output = [{{ at = "/supported_parameters", has = "structured_outputs" }}]
        json_mode = [{{ at = "/supported_parameters", has = "response_format" }}]
        "#
    )
}

/// The events of a stream as they arrive, until `last` says that it was the last one.
async fn events(r: reqwest::Response, last: impl Fn(&Value) -> bool) -> Vec<Value> {
    let mut r = r;
    let (mut text, mut out) = (String::new(), Vec::new());
    while let Ok(Ok(Some(piece))) = tokio::time::timeout(Duration::from_secs(20), r.chunk()).await {
        text.push_str(&String::from_utf8_lossy(&piece));
        while let Some((one, rest)) = text.split_once("\n\n").map(|(a, b)| (a.to_string(), b.to_string())) {
            text = rest;
            let Some(data) = one.lines().find_map(|l| l.strip_prefix("data: ")) else { continue };
            let value = serde_json::from_str(data).unwrap_or(Value::String(data.into()));
            let end = last(&value);
            out.push(value);
            if end {
                return out;
            }
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_apps_own_window_gets_in() {
    let h = House::new().await;
    let page = h.client.get(&h.address).send().await.unwrap();
    assert_eq!(page.status(), 200);
    let policy = page.headers()["content-security-policy"].to_str().unwrap().to_string();
    assert!(policy.contains("default-src 'none'") && policy.contains("frame-ancestors 'none'"));
    let inner = h.client.get(format!("{}/models", h.address)).send().await.unwrap();
    assert!(inner.text().await.unwrap().contains("window"), "addresses inside the window lead to its page");
    let asset = h.client.get(format!("{}/assets/app-1a2b.js", h.address)).send().await.unwrap();
    assert!(asset.headers()["cache-control"].to_str().unwrap().contains("immutable"));
    assert_eq!(h.client.get(format!("{}/assets/no.js", h.address)).send().await.unwrap().status(), 404);

    let state = format!("{}/api/state", h.address);
    assert_eq!(h.client.get(&state).send().await.unwrap().status(), 401, "without the token");
    assert_eq!(h.client.get(&state).bearer_auth("wrong").send().await.unwrap().status(), 401);
    let good = || h.client.get(&state).bearer_auth(&h.app.token);
    assert_eq!(good().send().await.unwrap().status(), 200);
    // A web site that points its own name at this computer.
    assert_eq!(good().header("host", "evil.example").send().await.unwrap().status(), 403);
    assert_eq!(good().header("origin", "https://evil.example").send().await.unwrap().status(), 403);
    assert_eq!(good().header("origin", &h.address).send().await.unwrap().status(), 200);
    assert_eq!(h.client.get(&h.address).header("host", "evil.example").send().await.unwrap().status(), 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_is_answered_while_the_window_watches() {
    let h = House::new().await;
    let state = h.get("/state").await;
    assert!(state["practice"] == true && state["accounts"] == 0, "{state}");
    let stream = h.client.get(format!("{}/api/events", h.address)).bearer_auth(&h.app.token).send().await.unwrap();
    let run = h.post("/ask", json!({ "text": "What is 12 * 7?", "mode": "instant" })).await;
    let id = run["id"].clone();
    let seen = events(stream, |e| e["type"] == "run_completed" && e["run_id"] == id).await;
    let of = |kind: &str| seen.iter().filter(|e| e["type"] == kind).count();
    assert!(
        of("run_started") == 1 && of("route_selected") >= 1 && of("text_delta") >= 1 && of("message_completed") >= 1,
        "{seen:?}"
    );

    let conversation = run["conversation_id"].as_str().unwrap();
    let open = h.get(&format!("/conversations/{conversation}")).await;
    let last = open["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!((last["role"].as_str(), last["simulated"].as_bool()), (Some("assistant"), Some(true)), "{last}");
    assert!(last["parts"].to_string().contains("84"), "{last}");
    assert_eq!(open["runs"][0]["status"], "COMPLETED");

    // A window that was away for a moment gets the rest from where it was.
    let first = seen.iter().find(|e| e["type"] == "run_started").unwrap()["id"].as_u64().unwrap();
    let again =
        h.client.get(format!("{}/api/events?after={first}", h.address)).bearer_auth(&h.app.token).send().await.unwrap();
    let rest = events(again, |e| e["type"] == "run_completed" && e["run_id"] == id).await;
    assert!(rest[0]["reset"] == false && rest.iter().any(|e| e["type"] == "text_delta"));

    // A window that opens in the middle of an answer gets all of it.
    let slow = h.post("/ask", json!({ "text": "Tell me about yourself", "mode": "instant" })).await;
    let late =
        h.client.get(format!("{}/api/events?running=true", h.address)).bearer_auth(&h.app.token).send().await.unwrap();
    let seen = events(late, |e| e["type"] == "run_completed" && e["run_id"] == slow["id"]).await;
    let text: String = seen.iter().filter(|e| e["run_id"] == slow["id"]).filter_map(|e| e["text"].as_str()).collect();
    let stored = h.get(&format!("/conversations/{}", slow["conversation_id"].as_str().unwrap())).await;
    if !text.is_empty() {
        assert_eq!(stored["messages"][1]["parts"][0]["text"], text.as_str());
    }
    h.call(Method::DELETE, &format!("/conversations/{}", slow["conversation_id"].as_str().unwrap()), None).await;

    let list = h.get("/conversations").await;
    assert_eq!(list[0]["id"], conversation);
    assert!(!h.get("/search?q=12").await.as_array().unwrap().is_empty());
    let (status, _) = h.call(Method::DELETE, &format!("/conversations/{conversation}"), None).await;
    assert_eq!(status, 204);
    assert!(h.get("/conversations").await.as_array().unwrap().is_empty());
    assert!(h.get("/runs").await.as_array().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_services_begin_with_the_one_to_start_with() {
    let h = House::new().await;
    let all = h.get("/providers").await;
    let ids: Vec<_> = all.as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(ids[..3], ["google", "openrouter", "groq"]);
    let limits = |n: usize| {
        all[n]["tiers"][0]["limits"].as_array().unwrap().iter().map(|l| l["differs"] == true).collect::<Vec<_>>()
    };
    assert!(limits(0).iter().all(|d| *d), "the window says that some models there have other numbers");
    assert!(limits(2).iter().all(|d| !*d));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_is_connected_checked_and_takes_over_from_practice() {
    let h = House::new().await;
    let mock = Mock::start(Duration::ZERO).await.unwrap();
    mock.stage().models =
        Some(json!({ "data": [model("glm-5.3", "0"), model("gpt-oss-20b", "0"), model("gold-1", "0.00001")] }));
    h.post("/profiles", json!({ "text": profile("groq", &mock.base_url()) })).await;
    let why = h.refused(Method::POST, "/providers/connect", json!({ "provider_id": "groq", "key": "bad" })).await;
    assert!(!why.is_empty());
    let mine = |all: &Value| all.as_array().unwrap().iter().find(|p| p["id"] == "groq").unwrap().clone();
    assert!(mine(&h.get("/providers").await)["accounts"].as_array().unwrap().is_empty(), "a wrong key is not kept");

    let made =
        h.post("/providers/connect", json!({ "provider_id": "groq", "key": "a-good-key-123", "funded": false })).await;
    assert_eq!((made["report"]["models"].as_i64(), made["report"]["free"].as_i64()), (Some(3), Some(2)));
    let account = made["account"]["id"].as_str().unwrap().to_string();
    assert!(!h.get("/providers").await.to_string().contains("a-good-key-123"), "a key is never shown again");
    let state = h.get("/state").await;
    assert_eq!(
        (state["practice"].as_bool(), state["accounts"].as_i64(), state["ready"].as_i64()),
        (Some(false), Some(1), Some(2))
    );

    mock.will("", [Reply::Text("OK".into())]);
    let tried = h.post("/providers/verify", json!({ "account_id": account })).await;
    assert_eq!(tried["text"], "OK");
    assert_eq!(mock.seen().last().unwrap().model(), "gpt-oss-20b", "a rationed model is not spent on a test");
    let p = mine(&h.get("/providers").await);
    assert_eq!((p["accounts"][0]["ready"].as_i64(), p["accounts"][0]["listed"].as_i64()), (Some(2), Some(3)));
    let day = p["accounts"][0]["levels"].as_array().unwrap().iter().find(|l| l["window"] == "day").unwrap().clone();
    assert_eq!((day["used"].as_f64(), day["limit"].as_f64()), (Some(1.0), Some(100.0)));

    // The full check: an answer in pieces, a tool there and back, and a fixed format.
    let call = Reply::Tools(vec![("add".into(), "{\"a\": 4817, \"b\": 2956}".into())]);
    let numbers = (1..=20).map(|n| n.to_string()).collect::<Vec<_>>().join(", ");
    let city = "{\"city\": \"Lisbon\", \"country\": \"Portugal\"}";
    mock.will("", [Reply::Text(numbers), call, Reply::Text("The sum is 7,773.".into()), Reply::Text(city.into())]);
    let proof = h.post("/providers/prove", json!({ "account_id": account })).await;
    let marks = |p: &Value| p["steps"].as_array().unwrap().iter().map(|s| s["ok"].as_bool()).collect::<Vec<_>>();
    assert_eq!(marks(&proof), [Some(true); 3], "{proof}");
    assert_eq!(mine(&h.get("/providers").await)["accounts"][0]["proof"], proof, "the result is kept");
    let back = mock.seen().iter().rev().nth(1).unwrap().body["messages"].to_string();
    assert!(back.contains("7773") && back.contains("tool_call_id"), "{back}");
    // What goes wrong is said in plain words, and what cannot be asked is no failure.
    mock.stage().models = Some(
        json!({ "data": [{ "id": "gpt-oss-20b", "context_length": 128000, "pricing": { "prompt": "0", "completion": "0" }, "supported_parameters": ["response_format"] }] }),
    );
    mock.will("", [Reply::Text("Sure! One, two".into()), Reply::Text("Portugal".into())]);
    let proof = h.post("/providers/prove", json!({ "account_id": account })).await;
    assert_eq!(marks(&proof), [Some(false), None, Some(false)], "{proof}");
    assert!(proof["steps"][0]["note"].as_str().unwrap().contains("Sure! One, two"), "{proof}");
    assert!(proof["steps"][1]["note"].as_str().unwrap().contains("Tool calling"), "{proof}");
    assert!(!h.refused(Method::POST, "/providers/prove", json!({ "account_id": "practice" })).await.is_empty());
    mock.stage().models =
        Some(json!({ "data": [model("glm-5.3", "0"), model("gpt-oss-20b", "0"), model("gold-1", "0.00001")] }));
    h.post("/models/refresh", json!({ "account_id": account })).await;

    assert_eq!(h.get("/models").await.as_array().unwrap().len(), 2);
    let all = h.get("/models?all=true").await;
    let gold = all.as_array().unwrap().iter().find(|m| m["upstream_id"] == "gold-1").unwrap().clone();
    assert!(gold["costs"] == true && gold["ready"] == false && !gold["reasons"].as_array().unwrap().is_empty());
    let plan = h.post("/models/explain", json!({ "text": "Write a poem", "mode": "smart" })).await;
    assert_eq!(plan["candidates"].as_array().unwrap().len(), 2, "{plan}");
    let id = plan["candidates"][0]["route_id"].as_str().unwrap();
    h.call(Method::PATCH, "/models", Some(json!({ "id": id, "enabled": false }))).await;
    let plan = h.post("/models/explain", json!({ "text": "Write a poem", "mode": "smart" })).await;
    assert!(plan["candidates"].as_array().unwrap().iter().all(|c| c["route_id"] != id));

    let used = h.get("/usage?days=1").await;
    assert_eq!((used["total"]["requests"].as_i64(), used["purposes"][0]["id"].as_str()), (Some(7), Some("test")));
    let (status, _) = h.call(Method::DELETE, &format!("/accounts/{account}"), None).await;
    assert_eq!(status, 204);
    assert!(h.get("/models").await.as_array().unwrap().is_empty());
    assert_eq!(h.get("/providers/groq/profile").await["changed"], true);
    h.call(Method::DELETE, "/providers/groq/profile", None).await;
    let back = h.get("/providers/groq/profile").await;
    assert!(back["changed"] == false && back["text"].as_str().unwrap().contains("api.groq.com"));
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_texts_and_files_can_be_changed_and_mistakes_change_nothing() {
    let h = House::new().await;
    let (_, all) = h
        .call(Method::PATCH, "/settings", Some(json!({ "look": { "theme": "dark" }, "agents": { "workers": 2 } })))
        .await;
    assert_eq!(
        (all["look"]["theme"].as_str(), all["agents"]["workers"].as_i64(), all["cost"]["strict_free"].as_bool()),
        (Some("dark"), Some(2), Some(true))
    );
    assert!(h.refused(Method::PATCH, "/settings", json!({ "agents": { "workers": 0 } })).await.contains("Workers"));
    assert!(
        h.refused(Method::PATCH, "/settings", json!({ "agents": { "workers": "many" } }))
            .await
            .contains("cannot be used")
    );
    // The browser of agents is a program that is there, or none is named.
    for wrong in ["C:\\nothing\\here.exe", "chrome.exe"] {
        let why = h.refused(Method::PATCH, "/settings", json!({ "tools": { "browser": wrong } })).await;
        assert!(why.contains("no such program"), "{why}");
    }
    let (_, all) = h.call(Method::PATCH, "/settings", Some(json!({ "agents": null }))).await;
    assert_eq!((all["agents"]["workers"].as_i64(), all["look"]["theme"].as_str()), (Some(4), Some("dark")));

    let page = h.client.get(&h.address).send().await.unwrap().text().await.unwrap();
    assert!(
        page.contains("data-theme=\"dark\"") && page.contains("--size:15px"),
        "the page has its colours from the start: {page}"
    );
    h.call(Method::PATCH, "/ui", Some(json!({ "panel": true, "wide": 3 }))).await;
    h.call(Method::PATCH, "/ui", Some(json!({ "wide": null }))).await;
    assert_eq!(h.get("/state").await["ui"], json!({ "panel": true }));

    let why = h.refused(Method::PUT, "/words/roles", json!({ "text": "this is not a list of roles" })).await;
    assert!(why.contains("roles.toml"), "{why}");
    let role = "[[role]]\nid = \"poet\"\ntitle = \"Poet\"\nkind = \"writing\"\nduty = \"You write verse.\"\n";
    let (_, words) = h.call(Method::PUT, "/words/roles", Some(json!({ "text": role }))).await;
    assert!(words["roles"].as_array().unwrap().iter().any(|r| r["id"] == "poet"), "{words}");
    let (_, words) = h.call(Method::PUT, "/words/roles", Some(json!({ "text": "" }))).await;
    assert!(
        words["files"]["roles"]["text"].is_null()
            && !words["roles"].as_array().unwrap().iter().any(|r| r["id"] == "poet")
    );

    let put = |name: &str, bytes: &'static [u8]| {
        h.client.post(format!("{}/api/files?name={name}", h.address)).bearer_auth(&h.app.token).body(bytes).send()
    };
    let kept: Value = put("page.html", b"<script>alert(1)</script>").await.unwrap().json().await.unwrap();
    let back = h
        .client
        .get(format!("{}/api/files/{}", h.address, kept["id"].as_str().unwrap()))
        .bearer_auth(&h.app.token)
        .send()
        .await
        .unwrap();
    assert!(
        back.headers()["content-disposition"].to_str().unwrap().starts_with("attachment"),
        "a page is never shown inside the window"
    );
    assert_eq!(back.headers()["x-content-type-options"], "nosniff");
    assert_eq!(h.call(Method::DELETE, &format!("/files/{}", kept["id"].as_str().unwrap()), None).await.0, 204);

    assert!(h.get("/tools").await["tools"].as_array().unwrap().len() > 20);
    h.call(Method::PATCH, "/tools/run_command", Some(json!({ "on": false }))).await;
    let tools = h.get("/tools").await;
    let command = tools["tools"].as_array().unwrap().iter().find(|t| t["name"] == "run_command").unwrap().clone();
    assert_eq!(command["on"], false);
    let saved = h.post("/backup", json!({})).await;
    assert!(saved["size"].as_i64().unwrap() > 10_000);
    assert!(
        h.refused(Method::POST, "/system/open", json!({ "what": "url", "url": "file:///C:/x.exe" }))
            .await
            .contains("web addresses")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_switch_of_a_project_does_not_take_back_another_one() {
    let h = House::new().await;
    let root = h.folder.join("shop");
    std::fs::create_dir_all(&root).unwrap();
    let id = h.post("/projects", json!({ "root": root })).await["id"].as_str().unwrap().to_string();
    let path = format!("/projects/{id}");
    for one in [json!({ "no_index": true }), json!({ "off": ["run_command"] }), json!({ "run_requests": 7 })] {
        let (status, now) = h.call(Method::PATCH, &path, Some(json!({ "settings": one }))).await;
        assert_eq!(status, 200, "{now}");
    }
    let now = h.get(&path).await["project"]["settings"].clone();
    assert_eq!(
        (&now["no_index"], &now["off"], &now["run_requests"]),
        (&json!(true), &json!(["run_command"]), &json!(7))
    );
    let (status, no) = h.call(Method::PATCH, &path, Some(json!({ "settings": { "run_requests": "many" } }))).await;
    assert_eq!(status, 400, "{no}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_is_read_only_while_the_user_wants_it() {
    let h = House::new().await;
    let root = h.folder.join("shop");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("tea.md"), "# Tea\n").unwrap();
    let project = h.post("/projects", json!({ "root": root })).await;
    let at = format!("/projects/{}", project["id"].as_str().unwrap());
    let holds = async |files: i64| {
        for _ in 0..500 {
            if h.get(&at).await["indexed"] == files {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the search index never came to {files} files");
    };
    holds(1).await;
    for (off, files) in [(true, 0), (false, 1)] {
        assert_eq!(h.call(Method::PATCH, &at, Some(json!({ "settings": { "no_index": off } }))).await.0, 200);
        holds(files).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_team_works_in_a_project_and_asks_before_it_changes_files() {
    let h = House::new().await;
    let root = h.folder.join("site");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("a.txt"), "one\n").unwrap();
    std::fs::write(root.join("Cargo.toml"), "").unwrap();
    let project = h.post("/projects", json!({ "root": root })).await;
    let id = project["id"].as_str().unwrap();
    let detected = h.get(&format!("/projects/{id}")).await["detected"].clone();
    assert_eq!(
        (detected["run_tests"][1].as_str(), detected["lint_code"][1].as_str(), detected["compile_project"][1].as_str()),
        (Some("test"), Some("clippy"), Some("build"))
    );
    assert_eq!(h.get(&format!("/projects/{id}/files")).await[0]["name"], "a.txt");
    assert_eq!(h.get(&format!("/projects/{id}/file?path=a.txt")).await["text"], "one\n");
    assert!(h.refused(Method::GET, &format!("/projects/{id}/file?path=../../x"), json!({})).await.contains("outside"));
    h.post("/notes", json!({ "project_id": id, "kind": "decision", "text": "Use British spelling" })).await;
    assert_eq!(h.get(&format!("/notes?project_id={id}")).await.as_array().unwrap().len(), 1);

    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    let write = json!({ "path": "b.txt", "content": "two\n" }).to_string();
    mock.will("gpt-oss-120b", [Reply::Tools(vec![("write_file".into(), write)]), Reply::Text("Done.".into())]);
    let run = h.post("/ask", json!({ "text": "Create the file b.txt", "mode": "coding", "project_id": id })).await;
    let mut open = Value::Null;
    for _ in 0..1_000 {
        open = h.get("/approvals").await;
        if open.as_array().is_some_and(|a| !a.is_empty()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let so_far = h.get(&format!("/runs/{}", run["id"].as_str().unwrap())).await;
    assert!(!root.join("b.txt").exists() && open[0]["tool"] == "write_file", "{open} {so_far:#}");
    h.call(
        Method::POST,
        &format!("/approvals/{}/resolve", open[0]["id"].as_str().unwrap()),
        Some(json!({ "yes": true })),
    )
    .await;
    assert_eq!(h.ended(&run).await["status"], "COMPLETED");
    assert_eq!(std::fs::read_to_string(root.join("b.txt")).unwrap(), "two\n");
    let detail = h.get(&format!("/runs/{}", run["id"].as_str().unwrap())).await;
    let talk = h.get(&format!("/conversations/{}", run["conversation_id"].as_str().unwrap())).await;
    let seen = &talk["steps"][0];
    assert_eq!(
        (seen["tool"].as_str(), seen["status"].as_str(), seen["changed_files"].as_bool()),
        (Some("write_file"), Some("SUCCEEDED"), Some(true)),
        "{seen}"
    );
    let step = detail["tools"].as_array().unwrap().iter().find(|t| t["tool"] == "write_file").unwrap().clone();
    h.post(&format!("/executions/{}/undo", step["id"].as_str().unwrap()), json!({})).await;
    assert!(!root.join("b.txt").exists(), "taken back");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_goes_back_to_a_step_and_changes_its_model() {
    let h = House::new().await;
    let root = h.folder.join("site");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("a.txt"), "one").unwrap();
    let made = h.post("/projects", json!({ "root": root, "permission_mode": "WORKSPACE_WRITE" })).await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0"), model("llama-3.3-70b", "0")])).await;
    let write = |path: &str, text: &str| {
        Reply::Tools(vec![("write_file".into(), json!({ "path": path, "content": text }).to_string())])
    };
    let steps = [write("a.txt", "two"), write("b.txt", "new"), Reply::Text("Done.".into())];
    mock.thinks(move |b| {
        let done = b["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool").count();
        steps.get(done).cloned()
    });
    let run = h.post("/ask", json!({ "text": "Change them", "mode": "coding", "project_id": made["id"] })).await;
    assert_eq!(h.ended(&run).await["status"], "COMPLETED");
    let chat = format!("/conversations/{}", run["conversation_id"].as_str().unwrap());
    let messages = h.get(&chat).await["messages"].clone();
    let n = |i: usize| messages[i]["n"].as_i64().unwrap();
    let read = |name: &str| std::fs::read_to_string(root.join(name)).ok();

    // Before the second step: the file it made goes, and what the first one did stays.
    let back = h.get(&format!("{chat}/back?n={}", n(3))).await;
    assert_eq!(back["files"][0], json!({ "path": "b.txt", "kind": "gone", "others": false, "lost": false }), "{back}");
    let went = h.post(&format!("{chat}/back"), json!({ "n": n(3), "files": true, "chat": true })).await;
    assert_eq!((read("a.txt"), read("b.txt")), (Some("two".into()), None));
    let now = h.get(&chat).await;
    assert_eq!(now["messages"].as_array().unwrap().len(), 3);
    let step = now["steps"].as_array().unwrap().iter().find(|s| s["tool"] == "go_back").unwrap().clone();
    assert_eq!(step["id"], went["execution"]);
    assert_eq!(h.get("/tools").await["titles"]["go_back"], "Go back to a step");
    let kept = h.get(&format!("/conversations/{}", went["kept"].as_str().unwrap())).await;
    assert_eq!(kept["messages"].as_array().unwrap().len(), messages.as_array().unwrap().len());

    let id = step["id"].as_str().unwrap();
    h.post(&format!("/executions/{id}/undo"), json!({})).await;
    assert_eq!(read("b.txt"), Some("new".into()));
    h.post(&format!("/executions/{id}/redo"), json!({})).await;
    assert_eq!(read("b.txt"), None);

    // Somebody else has worked on the other one. It is left alone, unless the user says otherwise.
    std::fs::write(root.join("a.txt"), "by hand").unwrap();
    assert_eq!(h.get(&format!("{chat}/back?n={}", n(0))).await["files"][0]["others"], true);
    h.post(&format!("{chat}/back"), json!({ "n": n(0), "files": true })).await;
    assert_eq!(read("a.txt"), Some("by hand".into()));
    assert!(h.refused(Method::GET, &format!("{chat}/back?n=999999"), json!({})).await.contains("no longer there"));
    // Asked again, the question finds the files as they were.
    std::fs::write(root.join("a.txt"), "two").unwrap();
    mock.thinks(|_| Some(Reply::Late(Duration::from_millis(400), Box::new(Reply::Text("Done.".into())))));
    let again = h.post(&format!("{chat}/again"), json!({ "n": n(0), "text": "Look at them", "put_back": true })).await;
    h.ended(&again).await;
    assert_eq!(read("a.txt"), Some("one".into()));

    // A job at work goes to another model, and back to whoever suits best.
    let run = h.post("/ask", json!({ "text": "Tell me more", "conversation_id": run["conversation_id"] })).await;
    let models = h.get("/models").await;
    let other = models.as_array().unwrap().iter().find(|m| m["upstream_id"] == "llama-3.3-70b").unwrap().clone();
    let path = format!("/runs/{}/model", run["id"].as_str().unwrap());
    let changed = h.post(&path, json!({ "route_id": other["id"] })).await;
    assert_eq!(changed["options"]["route_id"], other["id"]);
    assert_eq!(h.get(&chat).await["conversation"]["route_id"], other["id"]);
    assert_eq!(h.post(&path, json!({})).await["options"]["route_id"], Value::Null);
    assert!(!h.refused(Method::POST, &path, json!({ "route_id": "nobody" })).await.is_empty());
    h.ended(&run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn other_programs_ask_in_the_language_of_openai() {
    let h = House::new().await;
    let mock = h
        .connect("groq", json!([model("gpt-oss-120b", "0"), model("gpt-oss-20b", "0"), model("gold-1", "0.00001")]))
        .await;
    let (address, key) = h.public(json!({})).await;
    let models = format!("{address}/models");
    assert_eq!(h.client.get(&models).send().await.unwrap().status(), 401);
    assert_eq!(
        h.client.get(&models).bearer_auth(&h.app.token).send().await.unwrap().status(),
        401,
        "the window's token opens only the window's door"
    );
    let list: Value = h.client.get(&models).bearer_auth(&key).send().await.unwrap().json().await.unwrap();
    let ids: Vec<&str> = list["data"].as_array().unwrap().iter().filter_map(|m| m["id"].as_str()).collect();
    assert!(
        ids.contains(&"orchestrator/deep-work")
            && ids.contains(&"groq/gpt-oss-120b")
            && !ids.iter().any(|i| i.contains("gold")),
        "{ids:?}"
    );

    let ask = |body: Value| h.client.post(format!("{address}/chat/completions")).bearer_auth(&key).json(&body).send();
    mock.will("gpt-oss-20b", [Reply::Text("Hello there.".into())]);
    let r = ask(json!({ "model": "gpt-oss-20b", "messages": [{ "role": "system", "content": "Be short." }, { "role": "user", "content": "Hi" }], "max_tokens": 50 })).await.unwrap();
    assert_eq!(r.headers()["x-route-model"], "gpt-oss-20b");
    let r: Value = r.json().await.unwrap();
    assert_eq!(
        (r["choices"][0]["message"]["content"].as_str(), r["choices"][0]["finish_reason"].as_str()),
        (Some("Hello there."), Some("stop"))
    );
    assert!(r["usage"]["total_tokens"].as_i64().unwrap() > 0 && r["routing"]["provider"] == "groq");
    assert_eq!(mock.seen().last().unwrap().body["messages"][0]["role"], "system");

    // Tools of the program itself: the call goes out whole, and the conversation stays with the model that made it.
    let tool = json!([{ "type": "function", "function": { "name": "weather", "description": "Weather", "parameters": { "type": "object", "properties": { "city": { "type": "string" } } } } }]);
    mock.will("", [Reply::Tools(vec![("weather".into(), "{\"city\":\"Ipoh\"}".into())])]);
    let talk = json!([{ "role": "user", "content": "How is the weather in Ipoh?" }]);
    let r = ask(json!({ "model": "orchestrator/smart", "messages": talk, "tools": tool, "stream": true, "stream_options": { "include_usage": true } })).await.unwrap();
    let pieces = events(r, |e| e == "[DONE]").await;
    let call = pieces.iter().find_map(|p| p["choices"][0]["delta"]["tool_calls"].get(0)).unwrap().clone();
    assert_eq!(
        (call["function"]["name"].as_str(), call["function"]["arguments"].as_str()),
        (Some("weather"), Some("{\"city\":\"Ipoh\"}"))
    );
    assert!(
        pieces.iter().any(|p| p["choices"][0]["finish_reason"] == "tool_calls")
            && pieces.iter().any(|p| p["usage"]["total_tokens"].is_number()),
        "{pieces:?}"
    );
    let first = mock.seen().last().unwrap().model().to_string();
    let talk = json!([talk[0], { "role": "assistant", "content": null, "tool_calls": [call] }, { "role": "tool", "tool_call_id": call["id"], "content": "Rain" }]);
    mock.will("", [Reply::Text("It rains.".into())]);
    let r: Value = ask(json!({ "model": "orchestrator/smart", "messages": talk, "tools": tool }))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r["choices"][0]["message"]["content"], "It rains.");
    assert_eq!(mock.seen().last().unwrap().model(), first);

    mock.will("gpt-oss-120b", [Reply::Text("One two three four five six seven.".into())]);
    let r = ask(
        json!({ "model": "groq/gpt-oss-120b", "messages": [{ "role": "user", "content": "Count" }], "stream": true }),
    )
    .await
    .unwrap();
    let pieces = events(r, |e| e == "[DONE]").await;
    let text: String = pieces.iter().filter_map(|p| p["choices"][0]["delta"]["content"].as_str()).collect();
    assert_eq!(text, "One two three four five six seven.");

    // What must not work, with a status that says so.
    let status = |body: Value| async { ask(body).await.unwrap().status().as_u16() };
    let hi = json!([{ "role": "user", "content": "Hi" }]);
    assert_eq!(status(json!({ "model": "gold-1", "messages": hi })).await, 402, "a model that costs money");
    assert_eq!(status(json!({ "model": "nothing", "messages": hi })).await, 404);
    assert_eq!(status(json!({ "model": "orchestrator/magic", "messages": hi })).await, 404);
    assert_eq!(status(json!({ "messages": [] })).await, 400);
    let link = json!([{ "role": "user", "content": [{ "type": "image_url", "image_url": { "url": "https://example.com/a.png" } }] }]);
    assert_eq!(status(json!({ "messages": link })).await, 400, "a link would make a provider open something for us");
    let foreign = h.client.get(&models).bearer_auth(&key).header("host", "evil.example").send().await.unwrap();
    assert_eq!(foreign.status(), 403);

    h.call(Method::PATCH, "/settings", Some(json!({ "api": { "requests_per_minute": 1 } }))).await;
    let slow = h.client.get(&models).bearer_auth(&key).send().await.unwrap();
    assert!(slow.status() == 429 && slow.headers().contains_key("retry-after"));
    h.call(Method::PATCH, "/settings", Some(json!({ "api": { "on": false } }))).await;
    assert!(h.get("/state").await["api"]["address"].is_null());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(h.client.get(&models).bearer_auth(&key).send().await.is_err(), "the door is closed again");
}

#[tokio::test(flavor = "multi_thread")]
async fn other_programs_ask_in_the_language_of_anthropic_and_a_key_has_a_model_of_its_own() {
    let h = House::new().await;
    let mock =
        h.connect("groq", json!([model("gpt-oss-120b", "0"), model("glm-5.3", "0"), model("gold-1", "0.00001")])).await;
    let (address, key) = h.public(json!({ "format": "anthropic", "model": "groq/gpt-oss-120b" })).await;
    let call =
        |r: reqwest::RequestBuilder| r.header("x-api-key", &key).header("anthropic-version", "2023-06-01").send();
    let ask = |path: &str, body: Value| call(h.client.post(format!("{address}{path}")).json(&body));
    let read = async |r: reqwest::Response| r.json::<Value>().await.unwrap();

    // Programs send the name of a model they know. The key's own model answers, and the answer says so.
    let hi = json!([{ "role": "user", "content": "Hi" }]);
    mock.will("gpt-oss-120b", [Reply::Text("Hello there.".into())]);
    let short = json!({ "model": "claude-something", "max_tokens": 50, "system": "Be short.", "messages": hi });
    let r = ask("/messages?beta=true", short.clone()).await.unwrap();
    assert_eq!(r.headers()["x-route-model"], "gpt-oss-120b");
    let r = read(r).await;
    assert_eq!(
        (r["type"].as_str(), r["content"][0]["text"].as_str(), r["stop_reason"].as_str(), r["model"].as_str()),
        (Some("message"), Some("Hello there."), Some("end_turn"), Some("groq/gpt-oss-120b")),
        "{r}"
    );
    assert!(r["usage"]["input_tokens"].as_i64().unwrap() > 0 && r["usage"]["output_tokens"].as_i64().unwrap() > 0);
    assert_eq!(mock.seen().last().unwrap().body["messages"][0]["role"], "system");
    assert!(read(ask("/messages/count_tokens", short).await.unwrap()).await["input_tokens"].as_i64().unwrap() > 5);

    // Tools of the program itself, there and back.
    let tool = json!([{ "name": "weather", "description": "Weather", "input_schema": { "type": "object", "properties": { "city": { "type": "string" } } } }]);
    let talk = json!([{ "role": "user", "content": "How is the weather in Ipoh?" }]);
    mock.will("", [Reply::Tools(vec![("weather".into(), "{\"city\":\"Ipoh\"}".into())])]);
    let r =
        ask("/messages", json!({ "model": "x", "max_tokens": 500, "messages": talk, "tools": tool, "stream": true }));
    let pieces = events(r.await.unwrap(), |e| e["type"] == "message_stop").await;
    let block = &pieces.iter().find(|p| p["content_block"]["type"] == "tool_use").unwrap()["content_block"];
    let input = pieces.iter().find_map(|p| p["delta"]["partial_json"].as_str()).unwrap();
    assert_eq!((block["name"].as_str(), input), (Some("weather"), "{\"city\":\"Ipoh\"}"));
    assert!(pieces[0]["type"] == "message_start" && pieces.iter().any(|p| p["delta"]["stop_reason"] == "tool_use"));
    let talk = json!([talk[0],
        { "role": "assistant", "content": [{ "type": "tool_use", "id": block["id"], "name": "weather", "input": { "city": "Ipoh" } }] },
        { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": block["id"], "content": [{ "type": "text", "text": "Rain" }] }] }]);
    mock.will("", [Reply::Text("It rains in Ipoh, so take an umbrella.".into())]);
    let r =
        ask("/messages", json!({ "model": "x", "max_tokens": 500, "messages": talk, "tools": tool, "stream": true }));
    let pieces = events(r.await.unwrap(), |e| e["type"] == "message_stop").await;
    let text: String = pieces.iter().filter_map(|p| p["delta"]["text"].as_str()).collect();
    assert_eq!(text, "It rains in Ipoh, so take an umbrella.");
    let seen = mock.seen().last().unwrap().body["messages"].clone();
    assert_eq!((seen[2]["role"].as_str(), seen[2]["content"].as_str()), (Some("tool"), Some("Rain")));

    // The list has only the key's own model, and errors look the way these programs expect.
    let list = read(call(h.client.get(format!("{address}/models"))).await.unwrap()).await;
    assert_eq!((list["data"].as_array().unwrap().len(), list["first_id"].as_str()), (1, Some("groq/gpt-oss-120b")));
    let r = ask(
        "/messages",
        json!({ "max_tokens": 9, "messages": hi, "tools": [{ "type": "web_search_20260209", "name": "web_search" }] }),
    )
    .await
    .unwrap();
    assert_eq!(r.status(), 400);
    let r = read(r).await;
    assert_eq!((r["type"].as_str(), r["error"]["type"].as_str()), (Some("error"), Some("invalid_request_error")));
    let r = h.client.post(format!("{address}/messages")).json(&json!({})).send().await.unwrap();
    assert_eq!((r.status().as_u16(), read(r).await["error"]["type"].as_str()), (401, Some("authentication_error")));

    // The same key gets another model, and both formats work with it.
    let id = h.get("/keys").await[0]["id"].as_str().unwrap().to_string();
    let change = |model: &str| json!({ "name": "Test", "scopes": { "format": "anthropic", "model": model } });
    let why = h.refused(Method::PATCH, &format!("/keys/{id}"), change("groq/gold-1")).await;
    assert!(why.contains("costs money"), "{why}");
    let (status, _) = h.call(Method::PATCH, &format!("/keys/{id}"), Some(change("groq/glm-5.3"))).await;
    assert_eq!(status, 204);
    mock.will("glm-5.3", [Reply::Text("Now me.".into())]);
    let r = ask("/chat/completions", json!({ "model": "gpt-oss-120b", "messages": hi })).await.unwrap();
    assert_eq!(read(r).await["choices"][0]["message"]["content"], "Now me.");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_of_ones_own_is_added_by_its_address_changed_and_taken_away() {
    let h = House::new().await;
    let mock = Mock::start(Duration::ZERO).await.unwrap();
    mock.stage().models = Some(
        json!({ "object": "list", "data": [{ "id": "qwen4-35b", "object": "model" }, { "id": "nomic-embed-text", "object": "model" }] }),
    );
    let form = json!({ "name": "Living room", "address": mock.addr.to_string(), "money": "own_computer" });
    let with = |more: Value| {
        let mut all = form.as_object().unwrap().clone();
        all.extend(more.as_object().unwrap().clone());
        Value::Object(all)
    };
    let files = || std::fs::read_dir(h.folder.join("providers")).map_or(0, |d| d.count());

    // What does not work leaves nothing behind.
    let why = h.refused(Method::POST, "/services", with(json!({ "address": "https://api.example.com" }))).await;
    assert!(why.contains("on the internet"), "{why}");
    h.refused(Method::POST, "/services", with(json!({ "key": "bad" }))).await;
    assert_eq!((files(), h.secrets.list().len()), (0, 0));

    let made = h.post("/services", form.clone()).await;
    let (id, free) = (made["account"]["provider_id"].as_str().unwrap(), made["report"]["free"].as_i64());
    assert_eq!((id, free), ("own-living-room", Some(1)), "{made}");
    let service = format!("/services/{id}");
    let saved = h.get(&service).await;
    assert_eq!((saved["name"].as_str(), saved["money"].as_str()), (Some("Living room"), Some("own_computer")));
    let (address, key) = h.public(json!({ "model": "own-living-room/qwen4-35b" })).await;
    let ask = || {
        let body = json!({ "messages": [{ "role": "user", "content": "Where are you?" }] });
        h.client.post(format!("{address}/chat/completions")).bearer_auth(&key).json(&body).send()
    };
    mock.will("qwen4-35b", [Reply::Text("At home.".into())]);
    let r: Value = ask().await.unwrap().json().await.unwrap();
    assert_eq!(r["choices"][0]["message"]["content"], "At home.", "a model at home is free in strict free mode: {r}");

    // Nobody knows what it costs any more, so it is listed and not used.
    let changed = h.post("/services", with(json!({ "id": id, "money": "unknown", "name": "Office" }))).await;
    assert_eq!((changed["account"]["provider_id"].as_str(), changed["report"]["free"].as_i64()), (Some(id), Some(0)));
    let sent = mock.calls_to("qwen4-35b");
    assert!(ask().await.unwrap().status().is_client_error() || ask().await.unwrap().status().is_server_error());
    assert_eq!(mock.calls_to("qwen4-35b"), sent, "nothing went out");

    // A key goes nowhere but to the address it was given for.
    h.post("/services", with(json!({ "id": id, "key": "a-good-key-123" }))).await;
    assert_eq!(h.secrets.list().len(), 1);
    let other = Mock::start(Duration::ZERO).await.unwrap();
    let why = h.refused(Method::POST, "/services", with(json!({ "id": id, "address": other.addr.to_string() }))).await;
    assert!(why.contains("Paste the key once more"), "{why}");

    let (status, _) = h.call(Method::DELETE, &service, None).await;
    assert_eq!((status.as_u16(), files(), h.secrets.list().len()), (204, 0, 0));
    assert!(!h.get("/providers").await.to_string().contains("own-living-room"));
    h.refused(Method::DELETE, "/services/groq", json!({})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn other_programs_can_ask_for_several_opinions_and_for_work_in_a_project() {
    let h = House::new().await;
    let root = h.folder.join("work");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("notes.txt"), "The code word is heron.\n").unwrap();
    let project = h.post("/projects", json!({ "root": root, "permission_mode": "READ_ONLY" })).await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0"), model("glm-5.3", "0")])).await;
    let (address, key) = h.public(json!({ "project_id": project["id"] })).await;
    let ask = |body: Value| h.client.post(format!("{address}/chat/completions")).bearer_auth(&key).json(&body).send();

    mock.thinks(|body| {
        let all = body["messages"].to_string();
        Some(if body["tools"].is_array() && !all.contains("heron") {
            Reply::Tools(vec![("read_file".into(), "{\"path\":\"notes.txt\"}".into())])
        } else {
            Reply::Text(if all.contains("heron") { "It is heron." } else { "Blue." }.into())
        })
    });
    let r: Value = ask(json!({ "model": "orchestrator/coding", "messages": [{ "role": "user", "content": "Read notes.txt. What is the code word?" }] })).await.unwrap().json().await.unwrap();
    assert_eq!(r["choices"][0]["message"]["content"], "It is heron.", "{r}");

    // What it says on the way stays apart from the answer.
    let call = json!({ "index": 0, "id": "c1", "type": "function", "function": { "name": "read_file", "arguments": "{\"path\":\"notes.txt\"}" } });
    let looks =
        json!({ "choices": [{ "index": 0, "delta": { "content": "I look into the notes.", "tool_calls": [call] } }] });
    let end = json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": "tool_calls" }] });
    let steps = format!("data: {looks}\n\ndata: {end}\n\ndata: [DONE]\n\n");
    mock.thinks(move |body| {
        let known = body["messages"].as_array().unwrap().last().unwrap()["role"] == "tool";
        Some(if known { Reply::Text("It is heron.".into()) } else { Reply::sse(&steps) })
    });
    let r = ask(json!({ "model": "orchestrator/coding", "messages": [{ "role": "user", "content": "Read notes.txt. What is the code word?" }], "stream": true })).await.unwrap();
    let pieces = events(r, |e| e == "[DONE]").await;
    let text: String = pieces.iter().filter_map(|p| p["choices"][0]["delta"]["content"].as_str()).collect();
    assert_eq!(text, "I look into the notes.\n\nIt is heron.");

    // A model that was asked to go on may leave two answers in a row. Both of them count.
    mock.thinks(|body| {
        let all = body["messages"].to_string();
        let step = |text: &str, state: &str| json!({ "text": text, "state": state });
        let plan = json!({ "steps": [step("Read", "done"), step("Tell", "todo")] }).to_string();
        Some(if all.contains("plan are still open") {
            Reply::Text("The rest is not needed.".into())
        } else if all.contains("\"tool\"") {
            Reply::Text("It is heron.".into())
        } else {
            Reply::Tools(vec![("update_plan".into(), plan)])
        })
    });
    let r: Value = ask(json!({ "model": "orchestrator/coding", "messages": [{ "role": "user", "content": "Read notes.txt. What is the code word?" }] })).await.unwrap().json().await.unwrap();
    assert_eq!(r["choices"][0]["message"]["content"], "It is heron.\n\nThe rest is not needed.", "{r}");

    mock.thinks(|_| Some(Reply::Text("Blue.".into())));
    let r = ask(json!({ "model": "orchestrator/consensus", "messages": [{ "role": "user", "content": "Which colour?" }], "stream": true })).await.unwrap();
    let pieces = events(r, |e| e == "[DONE]").await;
    let text: String = pieces.iter().filter_map(|p| p["choices"][0]["delta"]["content"].as_str()).collect();
    assert_eq!(text, "Blue.");
    assert!(
        h.get("/conversations").await.as_array().unwrap().is_empty(),
        "they do not mix with the user's own conversations"
    );
    assert_eq!(h.get("/conversations?archived=true").await.as_array().unwrap().len(), 4);
    assert_eq!(h.get("/runs").await.as_array().unwrap().len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_program_gets_every_word_of_the_apps_own_work() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0"), model("glm-5.3", "0")])).await;
    let long: Vec<String> = (0..9_000).map(|n| format!("word{n}")).collect();
    let long = long.join(" ");
    let answer = long.clone();
    mock.thinks(move |_| Some(Reply::Text(answer.clone())));
    let (address, key) = h.public(json!({})).await;
    let team =
        json!({ "model": "orchestrator/consensus", "messages": [{ "role": "user", "content": "Hi" }], "stream": true });
    // Something else happens in the app all the time.
    let hub = h.app.desk.hub.clone();
    let other = tokio::spawn(async move {
        loop {
            hub.changed("projects");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    });
    // One takes breaks at the beginning, as a program does that shows something on a slow screen. The other is quick.
    for breaks in [8, 0] {
        let ask = h.client.post(format!("{address}/chat/completions")).bearer_auth(&key).json(&team);
        let mut r = ask.send().await.unwrap();
        let mut all = Vec::new();
        for n in 0.. {
            let Some(piece) = r.chunk().await.unwrap() else { break };
            all.extend_from_slice(&piece);
            if n < breaks {
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        }
        let all = String::from_utf8(all).unwrap();
        let pieces = all.lines().filter_map(|l| serde_json::from_str::<Value>(l.strip_prefix("data: ")?).ok());
        let said: String =
            pieces.filter_map(|p| p["choices"][0]["delta"]["content"].as_str().map(str::to_string)).collect();
        let (there, wanted) = (said.split(' ').count(), long.split(' ').count());
        assert!(said == long, "with {breaks} breaks: {there} of {wanted} words");
        assert!(all.ends_with("data: [DONE]\n\n"));
    }
    other.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_keeps_to_the_privacy_of_its_project() {
    let h = House::new().await;
    let root = h.folder.join("work");
    std::fs::create_dir_all(&root).unwrap();
    let project = h.post("/projects", json!({ "root": root, "sensitivity": "no_training" })).await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    mock.thinks(|_| Some(Reply::Text("Blue.".into())));
    let (address, key) = h.public(json!({ "project_id": project["id"] })).await;
    let ask = async |more: Value| {
        let mut body = json!({ "messages": [{ "role": "user", "content": "What does this code do?" }] });
        body.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let r =
            h.client.post(format!("{address}/chat/completions")).bearer_auth(&key).json(&body).send().await.unwrap();
        (r.status().as_u16(), r.json::<Value>().await.unwrap())
    };
    let tool = json!([{ "type": "function", "function": { "name": "look", "parameters": { "type": "object" } } }]);
    // With tools of its own, or with a model it names, the program asks that model without the rest of the app.
    let ways = [json!({ "tools": tool }), json!({ "model": "groq/gpt-oss-120b" })];
    for more in &ways {
        let (status, body) = ask(more.clone()).await;
        assert!(status >= 400 && body["error"]["message"].as_str().unwrap().contains("Privacy"), "{more}: {body}");
    }
    assert_eq!(mock.seen().len(), 0, "nobody has said that this provider does not learn from it");

    let id = project["id"].as_str().unwrap();
    let (status, _) = h.call(Method::PATCH, &format!("/projects/{id}"), Some(json!({ "sensitivity": "normal" }))).await;
    assert!(status.is_success());
    for more in &ways {
        assert_eq!(ask(more.clone()).await.0, 200, "{more}");
    }

    // What nobody knows any more is not allowed.
    let (status, _) = h.call(Method::DELETE, &format!("/projects/{id}"), None).await;
    assert!(status.is_success());
    let (status, body) = ask(ways[0].clone()).await;
    assert!(status == 400 && body["error"]["message"].as_str().unwrap().contains("Choose another one"), "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_without_a_project_gets_answers_and_no_tools() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0"), model("glm-5.3", "0")])).await;
    let (address, key) = h.public(json!({})).await;
    let names = |body: &Value| -> Vec<String> {
        let all = body["tools"].as_array().cloned().unwrap_or_default();
        all.iter().filter_map(|t| t["function"]["name"].as_str().map(Into::into)).collect()
    };
    mock.thinks(move |body| {
        let step = |key: &str| {
            json!({ "key": key, "title": key, "role": "researcher", "objective": "Look it up.", "depends_on": [], "files": [], "done_when": ["It is known."] })
        };
        let all = names(body);
        let use_it = |name: &str, args: Value| Some(Reply::Tools(vec![(name.into(), args.to_string())]));
        if all.iter().any(|n| n == "submit_plan") {
            return use_it("submit_plan", json!({ "summary": "Two parts.", "tasks": [step("a"), step("b")] }));
        }
        if all.iter().any(|n| n == "submit_review") {
            return use_it("submit_review", json!({ "ok": true, "problems": [] }));
        }
        Some(Reply::Text("Blue.".into()))
    });
    for mode in ["deep-work", "consensus"] {
        let body = json!({ "model": format!("orchestrator/{mode}"), "messages": [{ "role": "user", "content": "Which colour does https://example.com have?" }] });
        let r = h.client.post(format!("{address}/chat/completions")).bearer_auth(&key).json(&body).send();
        let r: Value = r.await.unwrap().json().await.unwrap();
        assert_eq!(r["choices"][0]["message"]["content"], "Blue.", "{r}");
    }
    let mut offered: Vec<String> = mock.seen().iter().flat_map(|s| names(&s.body)).collect();
    offered.sort();
    offered.dedup();
    let among_agents = [
        "cancel_task",
        "check_progress",
        "delegate_parallel",
        "delegate_task",
        "merge_results",
        "review_result",
        "submit_plan",
        "submit_review",
    ];
    assert!(offered.iter().all(|n| among_agents.contains(&n.as_str())), "{offered:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_playground_shows_what_is_sent_and_runs_no_tool() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    let route = h.get("/models").await[0]["id"].clone();
    let trial = json!({ "route_id": route, "tool_names": ["read_file"], "stream": true,
        "request": { "messages": [{ "role": "system", "parts": [{ "type": "text", "text": "Be brief." }] }, { "role": "user", "parts": [{ "type": "text", "text": "Read a.txt" }] }], "temperature": 0.3, "max_output_tokens": 300 } });
    let raw = h.post("/playground/preview", trial.clone()).await;
    assert_eq!(
        (
            raw["body"]["temperature"].as_f64(),
            raw["body"]["max_tokens"].as_i64(),
            raw["body"]["tools"][0]["function"]["name"].as_str()
        ),
        (Some(0.3), Some(300), Some("read_file")),
        "{raw}"
    );
    assert!(!raw.to_string().contains("a-good-key-123"));
    mock.will("", [Reply::Tools(vec![("read_file".into(), "{\"path\":\"a.txt\"}".into())])]);
    let r = h
        .client
        .post(format!("{}/api/playground", h.address))
        .bearer_auth(&h.app.token)
        .json(&trial)
        .send()
        .await
        .unwrap();
    let seen = events(r, |e| e["type"] == "done" || e["type"] == "failed").await;
    let last = seen.last().unwrap();
    assert_eq!(last["message"]["tool_calls"][0]["name"], "read_file", "{last}");
    assert_eq!(mock.seen().len(), 1, "the call is shown, not run");
    assert_eq!(h.get("/usage?days=1").await["purposes"][0]["id"], "playground");
    // Somebody who leaves in the middle does not keep an allowance busy.
    mock.will("", [Reply::Hang("Once upon a time".into())]);
    let plain = json!({ "route_id": route, "stream": true, "request": { "messages": [{ "role": "user", "parts": [{ "type": "text", "text": "Tell a story" }] }] } });
    let r = h
        .client
        .post(format!("{}/api/playground", h.address))
        .bearer_auth(&h.app.token)
        .json(&plain)
        .send()
        .await
        .unwrap();
    drop(events(r, |e| e["type"] == "text_delta").await);
    for _ in 0..300 {
        if h.get("/usage?days=1").await["running"] == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the request is still held");
}

/// Not a test: the test program starts itself with this one as a tool server.
#[test]
#[ignore = "a server for the next test"]
fn pretend() {
    if std::env::var("PRETEND_KEY").is_err() {
        return;
    }
    eprintln!("the pad is open");
    for line in std::io::stdin().lines() {
        let m: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let Some(id) = m.get("id") else { continue };
        let answer = match m["method"].as_str().unwrap() {
            "initialize" => {
                json!({ "result": { "protocolVersion": "2025-11-25", "capabilities": { "tools": {} }, "serverInfo": { "name": "pad", "version": "1" } } })
            }
            "tools/list" => {
                json!({ "result": { "tools": [{ "name": "write", "title": "Write a note", "inputSchema": { "type": "object" } }] } })
            }
            _ => json!({ "error": { "code": -32601, "message": "no" } }),
        };
        let mut answer = answer;
        answer["jsonrpc"] = json!("2.0");
        answer["id"] = id.clone();
        println!("{answer}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_server_is_pasted_looked_at_allowed_and_taken_away() {
    let h = House::new().await;
    let program = std::env::current_exe().unwrap();
    let pasted = json!({ "mcpServers": { "Pad": { "command": program, "args": ["--exact", "pretend", "--ignored", "--nocapture"], "env": { "PRETEND_KEY": "a-secret-of-the-pad" } } } });
    let mut draft = h.post("/servers/read", json!({ "text": pasted.to_string() })).await[0].clone();
    assert_eq!(draft["config"]["secret_env"][0], "PRETEND_KEY", "{draft}");
    draft["config"]["free"] = json!(true);
    let made = h.post("/servers", draft).await;
    assert_eq!((made["needs"].as_str(), made["status"].as_str()), (Some("approval"), Some("off")), "{made}");
    let place = format!("/servers/{}", made["id"].as_str().unwrap());
    assert!(h.refused(Method::POST, &format!("{place}/approve"), json!({ "hash": "x" })).await.contains("changed"));
    let ready = h.post(&format!("{place}/approve"), json!({ "hash": made["hash"] })).await;
    assert_eq!((ready["status"].as_str(), ready["running"].as_bool()), (Some("ready"), Some(true)), "{ready}");
    let all = h.get("/tools").await;
    let tool = all["tools"].as_array().unwrap().iter().find(|t| t["name"] == "pad__write").unwrap();
    assert_eq!((tool["group"].as_str(), tool["on"].as_bool()), (Some("server Pad"), Some(true)));
    assert_eq!(all["titles"]["pad__write"], "Write a note");
    assert!(all["groups"].as_array().unwrap().iter().any(|g| g["id"] == "server Pad"));
    assert!(h.get(&format!("{place}/log")).await["text"].as_str().unwrap().contains("the pad is open"));
    // The secret went in and never comes out again.
    for path in ["/servers", "/tools", "/log", "/state"] {
        assert!(!h.get(path).await.to_string().contains("a-secret-of-the-pad"), "{path}");
    }
    let off = h.call(Method::PATCH, &place, Some(json!({ "enabled": false }))).await.1;
    assert_eq!((off["enabled"].as_bool(), off["running"].as_bool()), (Some(false), Some(false)));
    assert!(!h.get("/tools").await["tools"].to_string().contains("pad__write"));
    assert_eq!(h.call(Method::DELETE, &place, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(h.get("/servers").await, json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_one_app_works_on_the_same_data_and_the_next_start_finds_everything() {
    let mut h = House::new().await;
    let _mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    match start(&h.folder, &h.secrets).await {
        Err(StartError::AlreadyOpen(address)) => assert_eq!(address.as_deref(), Some(h.address.as_str())),
        other => panic!("{:?}", other.map(|_| ())),
    }
    assert_eq!(api::app::where_open(&h.folder).unwrap().1, h.app.token);
    let run = h.post("/ask", json!({ "text": "Remember me" })).await;
    h.ended(&run).await;
    let old = h.app.token.clone();
    h.again(|folder| assert!(api::app::where_open(folder).is_none())).await;
    assert_ne!(h.app.token, old);
    assert_eq!(h.get("/conversations").await.as_array().unwrap().len(), 1);
    assert_eq!(h.get("/state").await["accounts"], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_brings_everything_back_at_the_next_start() {
    let mut h = House::new().await;
    let _mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    let run = h.post("/ask", json!({ "text": "Before the backup" })).await;
    h.ended(&run).await;
    assert_eq!(h.get("/backups").await["items"], json!([]));
    let made = h.post("/backup", json!({})).await;
    assert_eq!((made["why"].as_str(), made["conversations"].as_i64()), (Some("you"), Some(1)), "{made}");
    assert!(made["size"].as_i64() > Some(0) && std::path::Path::new(made["path"].as_str().unwrap()).is_file());
    // The key is nowhere in it.
    let bytes = std::fs::read(made["path"].as_str().unwrap()).unwrap();
    assert!(!bytes.windows(14).any(|w| w == b"a-good-key-123"));

    let run = h.post("/ask", json!({ "text": "After the backup" })).await;
    h.ended(&run).await;
    assert_eq!(h.get("/conversations").await.as_array().unwrap().len(), 2);
    let answer = h.post("/backups/restore", json!({ "path": made["path"] })).await;
    assert_eq!((answer["restarts"].as_bool(), &answer["backup"]["name"]), (Some(false), &made["name"]));
    assert_eq!(h.get("/conversations").await.as_array().unwrap().len(), 2, "not before the next start");
    h.again(|_| {}).await;
    let chats = h.get("/conversations").await;
    assert_eq!((chats.as_array().unwrap().len(), chats[0]["title"].as_str()), (1, Some("Before the backup")));
    let state = h.get("/state").await;
    assert_eq!((&state["brought_back"]["name"], state["accounts"].as_i64()), (&made["name"], Some(1)));
    assert_eq!(state["problems"], json!([]));
    assert_eq!(h.get("/providers").await.to_string().matches("\"FAILED\"").count(), 0);

    // What was there before is one of the backups now. The next start knows nothing of all this.
    let all = h.get("/backups").await;
    let whys: Vec<_> = all["items"].as_array().unwrap().iter().map(|b| b["why"].as_str().unwrap()).collect();
    assert_eq!(whys, ["before", "you"]);
    h.again(|_| {}).await;
    assert_eq!(h.get("/state").await["brought_back"], Value::Null);

    // On another computer the keys are missing, and the app says so instead of asking without one.
    h.secrets = Arc::default();
    h.again(|_| {}).await;
    assert!(h.get("/providers").await.to_string().contains("not on this computer"));
    assert_eq!(h.get("/state").await["ready"], 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_can_come_from_elsewhere_and_only_backups_can_be_deleted() {
    let h = House::new().await;
    h.post("/conversations", json!({ "title": "A / strange: \"title\"" })).await;
    let made = h.post("/backup", json!({})).await;
    let bytes = std::fs::read(made["path"].as_str().unwrap()).unwrap();
    let send = |name: &str, bytes: Vec<u8>| {
        h.client.put(format!("{}/api/backups/{name}", h.address)).bearer_auth(&h.app.token).body(bytes).send()
    };
    let taken: Value = send("..%2F..%2FFrom%20the%20old%20PC.db", bytes.clone()).await.unwrap().json().await.unwrap();
    assert_eq!((taken["name"].as_str(), &taken["made_at"]), (Some("From-the-old-PC.db"), &made["made_at"]));
    let again: Value = send("..%2F..%2FFrom%20the%20old%20PC.db", bytes.clone()).await.unwrap().json().await.unwrap();
    assert_eq!(again["name"], "From-the-old-PC-2.db");
    let bad = send("photo.db", b"not at all".to_vec()).await.unwrap();
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
    assert!(bad.text().await.unwrap().contains("not a backup"));
    let cut = send("half.db", bytes[..bytes.len() / 2].to_vec()).await.unwrap();
    assert_eq!(cut.status(), StatusCode::BAD_REQUEST, "{}", cut.text().await.unwrap());
    let there = std::fs::read_dir(h.folder.join("backups")).unwrap().count();
    assert_eq!((there, h.get("/backups").await["items"].as_array().unwrap().len()), (3, 3));

    let path = |p: &str| format!("/backups?path={}", p.replace('%', "%25").replace('\\', "%5C").replace(' ', "%20"));
    let other = h.folder.join("app.db").to_string_lossy().into_owned();
    assert_eq!(h.call(Method::DELETE, &path(&other), None).await.0, StatusCode::NOT_FOUND);
    let gone = h.call(Method::DELETE, &path(taken["path"].as_str().unwrap()), None).await;
    assert_eq!((gone.0, h.get("/backups").await["items"].as_array().unwrap().len()), (StatusCode::NO_CONTENT, 2));
    let why = h.refused(Method::POST, "/backups/restore", json!({ "path": taken["path"] })).await;
    assert!(why.contains("not there"), "{why}");

    // All chats as text, without the app.
    let zip = h.client.get(format!("{}/api/conversations/export", h.address)).bearer_auth(&h.app.token);
    let zip = zip.send().await.unwrap().error_for_status().unwrap().bytes().await.unwrap();
    assert!(zip.starts_with(b"PK\x03\x04"));
    assert!(String::from_utf8_lossy(&zip).contains("A strange title.md"));
}

#[tokio::test(flavor = "multi_thread")]
async fn backups_are_made_without_asking_and_a_damaged_database_is_named() {
    let mut h = House::new().await;
    assert!(!h.app.back_up_if_due().await, "there is nothing to keep yet");
    h.post("/conversations", json!({ "title": "One" })).await;
    let change = |v: Value| json!({ "data": v });
    let set = |v: Value| h.call(Method::PATCH, "/settings", Some(change(v)));
    assert!(set(json!({ "backup_every_days": 0 })).await.0.is_success());
    assert!(!h.app.back_up_if_due().await);
    assert!(set(json!({ "backup_every_days": 1, "backup_folder": "Backups" })).await.0.is_client_error());

    // The folder cannot be used: the user hears about it until it works again.
    std::fs::write(h.folder.join("file"), "x").unwrap();
    let bad = h.folder.join("file").join("in");
    assert!(set(json!({ "backup_every_days": 1, "backup_folder": bad })).await.0.is_success());
    assert!(!h.app.back_up_if_due().await);
    assert!(h.get("/state").await["problems"][0].as_str().unwrap().contains("could not make its backup"));
    assert!(set(json!({ "backup_folder": null })).await.0.is_success());
    assert!(h.app.back_up_if_due().await);
    assert_eq!(h.get("/state").await["problems"], json!([]));
    assert!(!h.app.back_up_if_due().await, "one a day is enough");
    let made = h.get("/backups").await["items"][0].clone();
    assert_eq!(made["why"], "itself");

    // Broken while it was closed. The start says so in a way that lets the program offer the backup.
    let backup = PathBuf::from(made["path"].as_str().unwrap());
    h.again(|folder| {
        std::fs::write(folder.join("app.db"), "nonsense ".repeat(1_000)).unwrap();
        let secrets = Arc::default();
        let start =
            || tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(start(folder, &secrets)));
        // On a Mac, a test beside this one that starts a program holds every lock of ours for an instant longer.
        let mut tried = start();
        for _ in 0..200 {
            if !matches!(tried, Err(StartError::AlreadyOpen(_))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
            tried = start();
        }
        assert!(matches!(tried, Err(StartError::Damaged(_))), "{:?}", tried.map(|_| ()));
        api::backup::plan(folder, &backup).unwrap();
    })
    .await;
    assert_eq!(h.get("/conversations").await[0]["title"], "One");
}

#[tokio::test]
async fn models_are_tested_from_the_window() {
    let h = House::new().await;
    let board = h.get("/benchmarks").await;
    assert!(board["tests"].as_array().unwrap().len() > 30 && board["at_work"] == false && board["runs"] == json!([]));
    let refused = h.refused(Method::POST, "/benchmarks/run", json!({ "profile": "quick" })).await;
    assert!(refused.contains("Connect a provider first"), "{refused}");
    let _mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    let wish = json!({ "tests": ["planning.two_workers"] });
    let plan = h.post("/benchmarks/plan", wish.clone()).await;
    assert_eq!((plan["tests"].as_u64(), plan["today"].as_u64()), (Some(1), Some(1)), "{plan}");
    h.post("/benchmarks/run", wish).await;
    let mut board = json!(null);
    for _ in 0..500 {
        board = h.get("/benchmarks").await;
        if board["at_work"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(board["runs"][0]["status"], "COMPLETED", "{}", board["runs"]);
    let route = board["results"][0]["route_id"].as_str().unwrap().to_string();
    let shown = h.get(&format!("/benchmarks/results?route_id={route}&test=planning.two_workers")).await;
    assert!(shown["question"]["ask"].as_str().unwrap().contains("Two people share six tasks"));
    assert!(shown["results"][0]["metrics"]["answer"].is_string(), "{shown}");
    let (status, _) = h.call(Method::DELETE, "/benchmarks/results", None).await;
    assert!(status.is_success() && h.get("/benchmarks").await["results"] == json!([]));
    assert!(h.get("/words").await["files"]["benchmarks"]["default"].as_str().unwrap().contains("[[test]]"));
    h.call(Method::PUT, "/words/ums", Some(json!({ "text": "en = [\"like\"]" }))).await;
    assert_eq!(h.app.desk.words().ums.of("en"), ["like"], "what counts as an um is up to the user");
    let broken = h.refused(Method::PUT, "/words/benchmarks", json!({ "text": "[[test]]\nid = 4" })).await;
    assert!(broken.contains("benchmarks.toml"), "{broken}");
}

/// A program around the engine that only writes down what it was asked for.
#[derive(Default)]
struct Frame {
    window: bool,
    seen: Mutex<Vec<String>>,
    /// The installer of a new version.
    setup: Mutex<Option<PathBuf>>,
}
impl api::Shell for Frame {
    fn is_desktop(&self) -> bool {
        self.window
    }
    fn show(&self) -> bool {
        self.seen.lock().unwrap().push("show".into());
        self.window
    }
    fn leave(&self, stay: bool) {
        self.seen.lock().unwrap().push(format!("leave, stay: {stay}"));
    }
    fn dress(&self, settings: &engine::settings::Settings) {
        self.seen.lock().unwrap().push(format!("theme: {}, stay: {}", settings.look.theme, settings.desktop.stay));
    }
    fn cannot_update(&self) -> Option<&'static str> {
        None
    }
    fn install(&self, setup: PathBuf) -> Result<(), String> {
        *self.setup.lock().unwrap() = Some(setup);
        Ok(())
    }
}

#[tokio::test]
async fn a_second_start_asks_the_first_one_to_show_its_window() {
    for window in [true, false] {
        let folder = folder();
        assert_eq!(api::app::knock(&folder).await, None, "nobody is there");
        let shell = Arc::new(Frame { window, ..Default::default() });
        let secrets = Arc::new(MemorySecrets::default());
        let app = start_in(&folder, &secrets, StandIn::default(), shell.clone(), Source::default()).await.unwrap();
        assert_eq!(api::app::knock(&folder).await, None, "its door is not open yet");
        let address = api::open(&app, Arc::new(Paper), 0).await.unwrap();
        let house =
            House { app, secrets, address: address.split("/#").next().unwrap().into(), client: Client::new(), folder };
        assert!(matches!(
            start(&house.folder, &Arc::default()).await,
            Err(StartError::AlreadyOpen(Some(a))) if a == house.address
        ));
        assert_eq!(api::app::knock(&house.folder).await, Some(window));
        assert_eq!(house.get("/state").await["desktop"], window);

        // What the frame has to know about the settings, it hears at the start and at every change.
        let change = json!({ "look": { "theme": "dark" }, "desktop": { "stay": true } });
        assert!(house.call(Method::PATCH, "/settings", Some(change)).await.0.is_success());
        assert!(house.call(Method::POST, "/system/leave", Some(json!({ "stay": true }))).await.0.is_success());
        assert!(house.call(Method::POST, "/system/leave", Some(json!({ "stay": false }))).await.0.is_success());
        assert_eq!(
            *shell.seen.lock().unwrap(),
            [
                "theme: system, stay: false",
                "show",
                "theme: dark, stay: true",
                "leave, stay: true",
                "leave, stay: false"
            ]
        );
        house.app.close();
        assert_eq!(api::app::knock(&house.folder).await, None, "it is closed");
    }
}

/// Many look while a real model takes the place of the practice. The window would send the user to the providers otherwise.
#[tokio::test(flavor = "multi_thread")]
async fn when_practice_ends_nobody_sees_an_app_without_any_model() {
    let h = House::new().await;
    let registry = &h.app.desk.registry;
    let small: providers::profile::ListedModel =
        serde_json::from_value(json!({ "id": "small", "free": true, "caps": { "context_window": 16_000 } })).unwrap();
    let look = async || {
        for _ in 0..5_000 {
            let state = h.get("/state").await;
            if state["practice"] == false {
                return state["ready"].as_i64();
            }
        }
        panic!("practice does not end");
    };
    for _ in 0..30 {
        registry.add_practice("http://127.0.0.1:9/v1").unwrap();
        registry.set_this_pc(vec![]).unwrap();
        let (registry, small) = (registry.clone(), small.clone());
        let change = tokio::task::spawn_blocking(move || {
            registry.set_this_pc(vec![small]).unwrap();
            registry.remove_practice();
        });
        let (change, a, b, c, d) = tokio::join!(change, look(), look(), look(), look());
        change.unwrap();
        assert_eq!([a, b, c, d], [Some(1); 4]);
    }
}

/// Not a test: the next one starts this program once more with this name, and then it plays llama.cpp.
#[test]
#[ignore = "started by another test"]
fn play() {
    local::pretend::play();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_on_this_computer_answers() {
    use local::machine::{Card, GIB, Machine, Memory};
    let folder = folder();
    let place = folder.join("models").join("maker").join("Small-GGUF").join("Small-Q4_K_M.gguf");
    local::sample::Sample::model("Small").number("llama.context_length", 65_536).write(&place);
    let machine = |_: usize| Machine {
        cards: vec![Card { name: "Pretend RTX".into(), memory: 12 * GIB, free: Some(11 * GIB), ..Default::default() }],
        memory: Memory { total: 32 * GIB, free: 20 * GIB },
        ..Default::default()
    };
    let program = local::pretend::program("play", local::pretend::BY_NAME);
    let stand_in = StandIn { program: Some(program), machine: Some(Arc::new(machine)), ..Default::default() };
    let h = House::on(folder, stand_in).await;
    let mut state = h.get("/state").await;
    for _ in 0..500 {
        if state["practice"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        state = h.get("/state").await;
    }
    assert_eq!(
        (state["practice"].as_bool(), state["accounts"].as_i64(), state["ready"].as_i64()),
        (Some(false), Some(1), Some(1)),
        "practice ends when something real can answer: {state}"
    );
    let page = h.get("/local").await;
    let model = &page["models"][0];
    assert_eq!(
        (page["engine"]["state"].as_str(), model["state"].as_str(), model["fit"].as_str()),
        (Some("ready"), Some("off"), Some("card"))
    );
    assert!(page["picks"].as_array().is_some_and(|p| p.len() > 5) && page["folder"]["usual"] == true, "{page}");
    let id = model["id"].as_str().unwrap().to_string();

    let run = h.post("/ask", json!({ "text": "Hello", "mode": "instant" })).await;
    assert_eq!(h.ended(&run).await["status"], "COMPLETED");
    let open = h.get(&format!("/conversations/{}", run["conversation_id"].as_str().unwrap())).await;
    let last = open["messages"].as_array().unwrap().last().unwrap().clone();
    assert!(last["parts"].to_string().contains("This is small") && last["simulated"] == false, "{last}");
    assert_eq!(h.get("/local").await["models"][0]["state"], "ready");
    assert!(h.get(&format!("/local/log?id={id}")).await["text"].as_str().unwrap().contains("offloaded"));

    let change = json!({ "id": id, "tuning": { "context": 16_384, "extra": "--port 1" } });
    assert!(!h.refused(Method::PATCH, "/local/models", change).await.is_empty(), "the app decides about the port");
    let change = json!({ "id": id, "tuning": { "context": 16_384 } });
    assert_eq!(h.call(Method::PATCH, "/local/models", Some(change)).await.0, 204);
    assert_eq!(h.get("/local").await["models"][0]["context"], 16_384);
    assert!(h.refused(Method::DELETE, "/accounts/this-pc", json!({})).await.contains("My PCs"));
    let wrong = json!({ "local": { "folder": "models" } });
    assert!(!h.refused(Method::PATCH, "/settings", wrong).await.is_empty());
    h.post("/local/models/delete", json!({ "id": id })).await;
    assert!(!place.exists());
    assert_eq!(h.get("/state").await["accounts"], 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_said_becomes_text_and_an_answer_is_read_aloud() {
    use local::machine::{GIB, Machine, Memory};
    use local::pretend::spoken;
    let folder = folder();
    let place = folder.join("models").join("maker").join("Voice-GGUF");
    std::fs::create_dir_all(&place).unwrap();
    let model = |id: &str, does: &str, speakers: Value| {
        let files = [format!("{id}.gguf"), format!("mmproj-{id}.gguf")];
        files.iter().for_each(|f| std::fs::write(place.join(f), "two").unwrap());
        let files = files.map(|path| json!({ "path": path, "size": 3, "sha256": "" }));
        let known = json!({
            "id": id, "does": does, "name": id, "about": "", "repo": "maker/Voice-GGUF", "revision": "1", "licence": "apache-2.0",
            "languages": ["en", "ms"], "files": files, "memory": 9, "speed": true, "speakers": speakers,
        });
        serde_json::from_value(known).unwrap()
    };
    let voices =
        vec![model("ear", "listen", json!([])), model("mouth", "read", json!([{ "id": "heart", "name": "Heart" }]))];
    let machine = |_: usize| Machine { memory: Memory { total: 32 * GIB, free: 20 * GIB }, ..Default::default() };
    let stand_in = StandIn {
        program: Some(local::pretend::program("play", local::pretend::BY_NAME)),
        machine: Some(Arc::new(machine)),
        small: Some(voices),
        ..Default::default()
    };
    let h = House::on(folder, stand_in).await;
    let mut view = h.get("/voice").await;
    for _ in 0..500 {
        if view["models"][1]["here"] == true {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        view = h.get("/voice").await;
    }
    assert_eq!((view["listens"].as_str(), view["reads"].as_str()), (Some("ear"), Some("mouth")), "{view}");
    assert!(view["models"][0]["here"] == true && view["models"][1]["speakers"][0]["name"] == "Heart", "{view}");
    assert_eq!(h.call(Method::POST, "/voice/wake", Some(json!({ "does": "listen" }))).await.0, 204);
    assert_eq!(h.call(Method::POST, "/voice/setup", Some(json!({ "models": ["ear", "mouth"] }))).await.0, 204);
    assert_eq!(h.get("/local").await["downloads"], json!([]), "everything is here already");

    let send = async |path: &str, kind: &str, body: Vec<u8>| {
        let ask = h.client.post(format!("{}/api{path}", h.address)).bearer_auth(&h.app.token);
        ask.header("content-type", kind).body(body).send().await.unwrap()
    };
    let heard = send("/voice/hear", "audio/wav", spoken("Make it green.")).await;
    assert_eq!(heard.json::<Value>().await.unwrap(), json!({ "text": "Make it green." }));
    let wrong = send("/voice/hear", "audio/wav", b"a video".to_vec()).await;
    assert_eq!(wrong.status(), 400);
    assert!(wrong.json::<Value>().await.unwrap()["error"]["message"].as_str().unwrap().contains("recording"));

    let line = json!({ "text": "It is green." }).to_string().into_bytes();
    let read = send("/voice/say", "application/json", line).await;
    assert_eq!(read.headers()["content-type"], "audio/wav");
    assert_eq!(read.bytes().await.unwrap(), spoken("heart 1: It is green."));
    assert!(!h.refused(Method::POST, "/voice/say", json!({ "text": " " })).await.is_empty());
    let wrong = json!({ "voice": { "speed": 7 } });
    assert!(h.refused(Method::PATCH, "/settings", wrong).await.contains("speed"));
}

/// A website with a new version of an app that exists only here. Its note was signed by a key that is only for this test.
/// Windows says yes to everything here.
fn says_yes() -> StandIn {
    let start = || {
        Box::pin(async {
            let (ours, theirs) = tokio::io::duplex(4096);
            tokio::spawn(tools::admin::serve(theirs, true));
            tools::admin::Helper::over(ours, None).await
        }) as engine::admin::Starting
    };
    StandIn { admin: Some(Arc::new(start)), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn administrator_rights_are_switched_on_for_one_chat_and_off_again() {
    let h = House::on(folder(), says_yes()).await;
    let root = h.folder.join("shop");
    std::fs::create_dir_all(&root).unwrap();
    let project = h.post("/projects", json!({ "root": root })).await;
    let chat = async |project: &Value| {
        let made = h.post("/conversations", json!({ "project_id": project })).await;
        made["id"].as_str().unwrap().to_string()
    };
    let (chat, plain) = (chat(&project["id"]).await, chat(&Value::Null).await);
    assert_eq!(h.get("/state").await["admin"], json!({ "here": "ask", "on": [], "asks": null }));
    let why = h.refused(Method::POST, "/admin", json!({ "conversation_id": plain })).await;
    assert!(why.contains("project"), "{why}");
    assert!(!h.refused(Method::POST, "/admin", json!({ "conversation_id": "gone" })).await.is_empty());
    assert_eq!(h.call(Method::POST, "/admin", Some(json!({ "conversation_id": chat }))).await.0, 204);
    let on = h.get("/state").await["admin"]["on"].clone();
    assert!(on[0]["conversation_id"] == chat.as_str() && on[0]["since"].is_i64() && on[1].is_null(), "{on}");
    assert_eq!(h.call(Method::DELETE, &format!("/admin/{chat}"), None).await.0, 204);
    assert_eq!(h.get("/state").await["admin"]["on"], json!([]));
    // The end of the app takes them along.
    h.post("/admin", json!({ "conversation_id": chat })).await;
    h.app.close();
    assert!(h.app.desk.admin.view().on.is_empty());
}

/// The pieces of the page beside the chat, as the window reads them.
struct Pieces {
    stream: reqwest::Response,
    rest: Vec<u8>,
}

impl Pieces {
    async fn next(&mut self) -> Option<(Value, Vec<u8>)> {
        loop {
            let long = |at: usize| Some(u32::from_le_bytes(self.rest.get(at..at + 4)?.try_into().ok()?) as usize);
            if let (Some(head), Some(body)) = (long(0), long(4))
                && self.rest.len() >= 8 + head + body
            {
                let whole: Vec<u8> = self.rest.drain(..8 + head + body).collect();
                return Some((serde_json::from_slice(&whole[8..8 + head]).unwrap(), whole[8 + head..].to_vec()));
            }
            self.rest.extend(self.stream.chunk().await.ok()??);
        }
    }
    async fn until(&mut self, what: &str, ready: impl Fn(&Value, &[u8]) -> bool) -> Value {
        let work = async {
            while let Some((head, body)) = self.next().await {
                if ready(&head, &body) {
                    return head;
                }
            }
            panic!("it ended before this came: {what}")
        };
        tokio::time::timeout(Duration::from_secs(25), work).await.unwrap_or_else(|_| panic!("this never came: {what}"))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_beside_the_chat_is_shown_used_and_pointed_at() {
    if tools::browser::find("").is_none() {
        return eprintln!("There is no browser here, so this was not tested.");
    }
    let h = House::new().await;
    let root = h.folder.join("shop");
    std::fs::create_dir_all(&root).unwrap();
    let page = "<!doctype html><title>Shop</title><button style='position:absolute;left:100px;top:100px;width:200px;height:50px' onclick=\"document.title='bought'\">Buy</button>";
    std::fs::write(root.join("index.html"), page).unwrap();
    let project = h.post("/projects", json!({ "root": root, "name": "Shop" })).await;
    let room = json!({ "width": 640, "height": 400, "ratio": 1.5, "phone": false });
    let open = async |wish: Value| {
        let r = h.client.post(format!("{}/api/live", h.address)).bearer_auth(&h.app.token).json(&wish).send().await;
        let stream = r.unwrap();
        assert_eq!(stream.status(), StatusCode::OK);
        Pieces { stream, rest: vec![] }
    };
    let mut pieces = open(json!({ "project_id": project["id"], "room": room })).await;
    let first = pieces.until("the state", |head, _| head["kind"] == "state").await;
    let id = first["state"]["id"].as_str().unwrap().to_string();
    let titled = |title: &'static str| move |h: &Value, _: &[u8]| h["state"]["shown"]["title"] == title;
    pieces.until("the page", titled("Shop")).await;
    let sharp = |h: &Value, b: &[u8]| h["mime"] == "image/png" && b.starts_with(b"\x89PNG");
    pieces.until("a picture", sharp).await;

    let call = async |what: &str, body: Value| h.post(&format!("/live/{id}/{what}"), body).await;
    let at = call("at", json!({ "x": 200, "y": 125 })).await;
    assert_eq!((at["kind"].as_str(), at["name"].as_str()), (Some("button"), Some("Buy")), "{at}");
    let kept = call("point", json!({ "x": 200, "y": 125 })).await;
    assert_eq!(kept["name"], "button \"Buy\"");
    // It goes along like a file, and it can be taken off again.
    let file = format!("/files/{}", kept["id"].as_str().unwrap());
    assert_eq!(h.get(&file).await["file"], "index.html");
    assert_eq!(h.call(Method::DELETE, &file, None).await.0, StatusCode::NO_CONTENT);
    let press = json!({ "do": "press", "x": 200, "y": 125, "held": 1, "times": 1 });
    let release = json!({ "do": "release", "x": 200, "y": 125, "times": 1 });
    let done = call("use", json!({ "acts": [{ "do": "move", "x": 200, "y": 125 }, press, release] })).await;
    assert_eq!(done, json!({ "cursor": "default", "list": null }));
    pieces.until("the click", titled("bought")).await;
    call("go", json!("again")).await;
    pieces.until("the page again", titled("Shop")).await;
    let phone = json!({ "room": { "width": 400, "height": 844, "ratio": 1, "phone": true } });
    let (status, _) = h.call(Method::PATCH, &format!("/live/{id}"), Some(phone)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    pieces.until("the size of a phone", |h, _| h["state"]["shown"]["size"]["width"] == 390.0).await;
    let no = h.refused(Method::POST, &format!("/live/{id}/go"), json!({ "address": "no address" })).await;
    assert!(no.contains("localhost:3000"), "{no}");
    assert_eq!(h.get("/state").await["live"], json!([]), "it is the user's own page");

    // Another project takes its place, and the first one says that it is over.
    let _other = open(json!({ "room": room })).await;
    pieces.until("the end", |h, _| h["kind"] == "end").await;
    let (status, _) = h.call(Method::POST, &format!("/live/{id}/use"), Some(json!({ "acts": [] }))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

async fn website(setup: &'static str) -> Source {
    use axum::routing::get;
    let site = axum::Router::new()
        .route("/latest/update.json", get(async || include_str!("update/update.json")))
        .route("/latest/update.json.sig", get(async || include_str!("update/update.json.sig")))
        .route("/changed/update.json", get(async || include_str!("update/update.json").replace("9.9.9", "9.9.8")))
        .route("/changed/update.json.sig", get(async || include_str!("update/update.json.sig")))
        .route("/9.9.9/setup.exe", get(move || async move { setup }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/latest/update.json", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    Source { address, key: include_str!("update/key.txt").into(), app: "an.app.for.tests".into() }
}

const SETUP: &str = include_str!("update/setup.exe.txt");

async fn house_with_updates(updates: Source) -> (House, Arc<Frame>) {
    let (folder, secrets, frame) = (folder(), Arc::<MemorySecrets>::default(), Arc::new(Frame::default()));
    let app = start_in(&folder, &secrets, StandIn::default(), frame.clone(), updates).await.unwrap();
    (House::of(app, folder, secrets).await, frame)
}

async fn update_at(h: &House, step: &str) -> Value {
    for _ in 0..1_500 {
        let now = h.get("/update").await;
        if now["step"] == step {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("it never comes to \"{step}\": {}", h.get("/update").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_version_waits_for_running_work_and_is_then_installed() {
    let (h, frame) = house_with_updates(website(SETUP).await).await;
    let now = h.get("/update").await;
    assert_eq!((&now["news"], &now["cannot"], now["possible"].as_bool()), (&Value::Null, &Value::Null, Some(true)));
    assert!(h.refused(Method::POST, "/update", json!({})).await.contains("newest version already"));

    let now = h.post("/update/look", json!({})).await;
    let news = &now["news"];
    assert_eq!((news["version"].as_str(), news["size"].as_u64()), (Some("9.9.9"), Some(SETUP.len() as u64)));
    let changes = news["changes"].as_array().unwrap();
    assert!(changes.len() == 1 && changes[0]["text"].as_str().unwrap().contains("Something new"), "{now}");
    h.post("/update/seen", json!({})).await;
    assert_eq!(h.get("/update").await["news"]["hidden"], true, "it stays known, but nobody is reminded of it");

    let mock = h.connect("cloudy", json!([model("openai/gpt-oss-120b:free", "0")])).await;
    mock.will("", [Reply::Hang("Once upon a time".into())]);
    let run = h.post("/ask", json!({ "text": "Tell me a story", "mode": "instant" })).await;
    h.post("/update", json!({})).await;
    assert_eq!(update_at(&h, "waiting").await["waits_for"], json!(["runs"]));
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert!(frame.setup.lock().unwrap().is_none(), "nothing is cut off");
    h.post(&format!("/runs/{}/cancel", run["id"].as_str().unwrap()), json!({})).await;
    h.ended(&run).await;
    update_at(&h, "installing").await;
    let handed_over = async || {
        for _ in 0..200 {
            if let Some(setup) = frame.setup.lock().unwrap().clone() {
                return setup;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the installer is not handed over");
    };
    assert_eq!(std::fs::read_to_string(handed_over().await).unwrap(), SETUP);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_version_that_is_not_the_signed_one_is_not_installed() {
    // As long as the signed one, but something else.
    let other: &'static str = "x".repeat(SETUP.len()).leak();
    let mut source = website(other).await;
    let (h, frame) = house_with_updates(source.clone()).await;
    h.post("/update/look", json!({})).await;
    h.post("/update", json!({})).await;
    let mut now = Value::Null;
    for _ in 0..1_000 {
        now = h.get("/update").await;
        if !now["problem"].is_null() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(now["problem"].as_str().unwrap_or_default().contains("damaged") && now["step"] == "none", "{now}");
    assert!(frame.setup.lock().unwrap().is_none());

    source.address = source.address.replace("latest", "changed");
    let (h, _) = house_with_updates(source).await;
    assert!(h.refused(Method::POST, "/update/look", json!({})).await.contains("not signed"));
    let now = h.get("/update").await;
    assert!(now["news"].is_null() && now["in_vain"].as_str().unwrap().contains("not signed"), "{now}");

    // A program in a terminal can say that there is one, but not install it.
    let h = House::new().await;
    assert!(h.get("/update").await["cannot"].as_str().unwrap().contains("terminal"));
    assert!(h.refused(Method::POST, "/update", json!({})).await.contains("terminal"));
}

#[tokio::test]
async fn closing_the_window_asks_only_while_something_is_unfinished() {
    let house = House::new().await;
    assert_eq!(house.app.unfinished(), 0);
    let mock = house.connect("slow", json!([model("slow/model:free", "0")])).await;
    let late = Reply::Late(Duration::from_millis(600), Box::new(Reply::Text("Done.".into())));
    mock.stage().script.insert(String::new(), [late].into());
    let asked = house.post("/ask", json!({ "text": "Take your time", "mode": "instant" })).await;
    for _ in 0..200 {
        if house.app.unfinished() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(house.app.unfinished(), 1);
    assert_eq!(house.ended(&asked).await["status"], "COMPLETED");
    assert_eq!(house.app.unfinished(), 0);
}
