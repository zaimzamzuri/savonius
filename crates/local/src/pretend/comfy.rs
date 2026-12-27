//! A ComfyUI for the tests. It answers like the real one, and what it "makes" is the workflow that it was given.

use super::SLOWLY;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, http::Uri};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::Message;

/// These words end in an error of a node.
pub const BREAKS: &str = "breaks";
/// With these words two pictures come out.
pub const TWO: &str = "two of them";
/// The picture so far, as it goes over the line.
pub const PREVIEW: &[u8] = b"so far";

#[derive(Default)]
struct Inside {
    history: Map<String, Value>,
    running: Vec<String>,
    /// Everything that was asked, as "POST /prompt", with what was sent along.
    calls: Vec<(String, Value)>,
    files: HashMap<String, Vec<u8>>,
    count: usize,
}

struct Server {
    inside: Mutex<Inside>,
    line: broadcast::Sender<Message>,
    closed: AtomicBool,
}

impl Server {
    fn inside(&self) -> MutexGuard<'_, Inside> {
        self.inside.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn note(&self, what: &str, with: Value) {
        self.inside().calls.push((what.into(), with));
    }
}

pub struct Comfy {
    pub address: String,
    there: Arc<Server>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for Comfy {
    fn drop(&mut self) {
        self.tasks.iter().for_each(tokio::task::JoinHandle::abort);
    }
}

/// The workflow that ComfyUI starts with. `words`: what the picture shows.
pub fn workflow(words: &str) -> Value {
    json!({
        "3": { "class_type": "KSampler", "inputs": { "seed": 5, "steps": 20, "cfg": 8.0,
            "model": ["4", 0], "positive": ["6", 0], "negative": ["7", 0], "latent_image": ["5", 0] } },
        "4": { "class_type": "CheckpointLoaderSimple", "inputs": { "ckpt_name": "small.safetensors" } },
        "5": { "class_type": "EmptyLatentImage", "inputs": { "width": 512, "height": 512, "batch_size": 1 } },
        "6": { "class_type": "CLIPTextEncode", "inputs": { "text": words, "clip": ["4", 1] } },
        "7": { "class_type": "CLIPTextEncode", "inputs": { "text": "watermark", "clip": ["4", 1] } },
        "8": { "class_type": "VAEDecode", "inputs": { "samples": ["3", 0], "vae": ["4", 2] } },
        "9": { "class_type": "SaveImage", "inputs": { "filename_prefix": "ComfyUI", "images": ["8", 0] } },
    })
}

impl Comfy {
    pub async fn start() -> Self {
        let there = Arc::new(Server {
            inside: Mutex::default(),
            line: broadcast::channel(64).0,
            closed: AtomicBool::new(false),
        });
        let router = Router::new()
            .route("/system_stats", get(about))
            .route("/object_info", get(info))
            .route("/history", get(history))
            .route("/history/{id}", get(one))
            .route("/queue", get(queue).post(take_back))
            .route("/prompt", post(prompt))
            .route("/interrupt", post(interrupt))
            .route("/free", post(free))
            .route("/upload/image", post(upload))
            .route("/view", get(view))
            .fallback(async |uri: Uri| (StatusCode::NOT_FOUND, uri.to_string()))
            .with_state(there.clone());
        let behind = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let pages = behind.local_addr().unwrap();
        let front = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", front.local_addr().unwrap());
        let serve = tokio::spawn(async move { drop(axum::serve(behind, router).await) });
        let lines = there.clone();
        // The open line and the pages share one address, as in the real one.
        let door = tokio::spawn(async move {
            while let Ok((mut stream, _)) = front.accept().await {
                if lines.closed.load(Ordering::SeqCst) {
                    continue;
                }
                let lines = lines.clone();
                tokio::spawn(async move {
                    let mut head = [0; 7];
                    while stream.peek(&mut head).await.is_ok_and(|n| n > 0 && n < head.len()) {
                        tokio::time::sleep(Duration::from_millis(2)).await;
                    }
                    if &head == b"GET /ws" {
                        let mut news = lines.line.subscribe();
                        let Ok(line) = tokio_tungstenite::accept_async(stream).await else { return };
                        let (mut says, mut hears) = line.split();
                        loop {
                            tokio::select! {
                                new = news.recv() => {
                                    let Ok(new) = new else { return };
                                    if says.send(new).await.is_err() {
                                        return;
                                    }
                                }
                                heard = hears.next() => if !matches!(heard, Some(Ok(_))) { return },
                            }
                        }
                    } else if let Ok(mut inner) = tokio::net::TcpStream::connect(pages).await {
                        let _ = tokio::io::copy_bidirectional(&mut stream, &mut inner).await;
                    }
                });
            }
        });
        Self { address, there, tasks: vec![serve, door] }
    }

    /// From now on nobody answers here. The port stays taken, or else the server of another test could get it and answer.
    pub fn close(&self) {
        self.there.closed.store(true, Ordering::SeqCst);
    }

    /// The user has made something there by themselves. Returns the id of the run.
    pub fn made(&self, words: &str) -> String {
        make(&self.there, &workflow(words), json!({ "create_time": 1_000 }))
    }

    pub fn calls(&self, what: &str) -> Vec<Value> {
        self.there.inside().calls.iter().filter(|c| c.0 == what).map(|c| c.1.clone()).collect()
    }

    /// Something that the user has started there and that is still being made.
    pub fn is_busy_with(&self, id: &str) {
        self.there.inside().running.push(id.into());
    }
}

fn words(graph: &Value) -> String {
    graph["6"]["inputs"]["text"].as_str().unwrap_or_default().to_string()
}

fn make(there: &Server, graph: &Value, extra: Value) -> String {
    let mut inside = there.inside();
    inside.count += 1;
    let id = format!("00000000-0000-4000-8000-{:012}", inside.count);
    let words = words(graph);
    if words == SLOWLY {
        inside.running.push(id.clone());
        drop(inside);
        let line = there.line.clone();
        let data = json!({ "value": 5, "max": 20, "prompt_id": id, "node": "3" });
        tokio::spawn(async move {
            // Whoever listens has opened the line before it asked.
            let _ = line.send(Message::text(json!({ "type": "progress", "data": data }).to_string()));
            let _ = line.send(Message::binary([&[0, 0, 0, 1, 0, 0, 0, 1], PREVIEW].concat()));
        });
        return id;
    }
    let mut run = json!({ "prompt": [inside.count, id, graph, extra, ["9"]], "outputs": {} });
    if words == BREAKS {
        let why = json!({ "node_type": "KSampler", "exception_message": "Not enough memory on the card\n" });
        run["status"] = json!({ "status_str": "error", "completed": false, "messages": [["execution_error", why]] });
    } else {
        let names: Vec<String> =
            (0..if words == TWO { 2 } else { 1 }).map(|n| format!("ComfyUI_{}_{n}.png", inside.count)).collect();
        for name in &names {
            inside.files.insert(name.clone(), graph.to_string().into_bytes());
        }
        let files: Vec<Value> =
            names.iter().map(|n| json!({ "filename": n, "subfolder": "", "type": "output" })).collect();
        run["outputs"] = json!({ "9": { "images": files } });
        run["status"] = json!({ "status_str": "success", "completed": true, "messages": [] });
    }
    inside.history.insert(id.clone(), run);
    id
}

type There = State<Arc<Server>>;

async fn about() -> Json<Value> {
    Json(json!({ "system": { "comfyui_version": "0.9.9" }, "devices": [{ "name": "Pretend card", "type": "cuda" }] }))
}

async fn info() -> Json<Value> {
    Json(json!({
        "KSampler": { "input": { "required": {
            "steps": ["INT", { "min": 1, "max": 100 }], "cfg": ["FLOAT", { "min": 0.0, "max": 100.0, "step": 0.1 }] } } },
        "CheckpointLoaderSimple": { "input": { "required": { "ckpt_name": [["small.safetensors", "large.safetensors"]] } } },
        "EmptyLatentImage": { "input": { "required": {
            "width": ["INT", { "min": 16, "max": 4096, "step": 8 }], "height": ["INT", { "min": 16, "max": 4096, "step": 8 }] } } },
        "CLIPTextEncode": { "input": { "required": { "text": ["STRING", { "multiline": true }] } } },
        "PaidNode": { "input": {}, "api_node": true },
    }))
}

async fn history(State(there): There) -> Json<Value> {
    Json(Value::Object(there.inside().history.clone()))
}

async fn one(State(there): There, Path(id): Path<String>) -> Json<Value> {
    let run = there.inside().history.get(&id).cloned();
    Json(run.map_or(json!({}), |run| json!({ id: run })))
}

async fn queue(State(there): There) -> Json<Value> {
    let running: Vec<Value> = there.inside().running.iter().map(|id| json!([1, id, {}, {}, []])).collect();
    Json(json!({ "queue_running": running, "queue_pending": [] }))
}

async fn take_back(State(there): There, Json(what): Json<Value>) -> StatusCode {
    there.note("POST /queue", what);
    StatusCode::OK
}

async fn prompt(State(there): There, Json(what): Json<Value>) -> Response {
    there.note("POST /prompt", what.clone());
    let graph = &what["prompt"];
    if graph["4"]["inputs"]["ckpt_name"] == "gone.safetensors" {
        let errors = json!([{ "message": "Value not in list", "details": "ckpt_name: 'gone.safetensors'" }]);
        let nodes = json!({ "4": { "class_type": "CheckpointLoaderSimple", "errors": errors } });
        let no = json!({ "error": { "message": "Prompt outputs failed validation" }, "node_errors": nodes });
        return (StatusCode::BAD_REQUEST, Json(no)).into_response();
    }
    let id = make(&there, graph, json!({ "create_time": 2_000 }));
    Json(json!({ "prompt_id": id, "number": 1, "node_errors": {} })).into_response()
}

async fn interrupt(State(there): There, Json(what): Json<Value>) -> StatusCode {
    there.note("POST /interrupt", what.clone());
    there.inside().running.retain(|id| what["prompt_id"].as_str().is_some_and(|w| w != id));
    StatusCode::OK
}

async fn free(State(there): There, Json(what): Json<Value>) -> StatusCode {
    there.note("POST /free", what);
    StatusCode::OK
}

async fn upload(State(there): There, body: Bytes) -> Json<Value> {
    let text = String::from_utf8_lossy(&body).into_owned();
    let name = text.split("filename=\"").nth(1).and_then(|t| t.split('"').next()).unwrap_or_default().to_string();
    there.note("POST /upload/image", json!(text));
    Json(json!({ "name": name, "subfolder": "", "type": "input" }))
}

async fn view(State(there): There, Query(q): Query<HashMap<String, String>>) -> Response {
    let file = q.get("filename").and_then(|name| there.inside().files.get(name).cloned());
    file.map_or_else(|| StatusCode::NOT_FOUND.into_response(), IntoResponse::into_response)
}
