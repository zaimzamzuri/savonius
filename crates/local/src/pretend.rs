//! A server that behaves like llama-server, for the tests here and for those of the engine. A test program starts itself a
//! second time to play it: only so the start, the end and the output of a real program are tried as well.

pub mod comfy;
pub mod cutter;
pub mod strata;
pub mod studio;

use crate::program::Runs;
use crate::server::Program;
use axum::extract::{Json, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

const ROLE: &str = "PRETEND_LLAMA";
/// In this role the name of the model's file says how it behaves: "small-damaged.gguf".
pub const BY_NAME: &str = "by-name";
/// A question with these words is answered late, and a text with them gets its numbers late.
pub const SLOWLY: &str = "take your time";

/// These words are read without an end, unless the seed is another one than 1.
pub const ENDLESS: &str = "on and on";
/// After these words nothing is read any more until the program is started again. That is what llama.cpp does when the
/// memory of a card was not enough once. A text with them gets no numbers.
pub const BREAKS: &str = "too much for me";

/// Plays our server for MLX. The name of the model says what goes wrong, as above.
pub const MLX: &str = "mlx";
/// Plays OpenVINO in the same way. A model with "no-graphics" in its name only starts on the processor.
pub const OPENVINO: &str = "openvino";
/// Plays Betelgeuse. It ends at once when it is told an option that the real one does not know.
pub const BETELGEUSE: &str = "betelgeuse";

/// A sound for the tests. It holds its words as they are, so that the pretend listener can write them down.
pub fn spoken(words: &str) -> Vec<u8> {
    let mut out = b"RIFF".to_vec();
    out.extend((words.len() as u32 + 36).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x80>\0\0\0}\0\0\x02\0\x10\0data");
    out.extend((words.len() as u32).to_le_bytes());
    out.extend(words.as_bytes());
    out
}
/// What stands behind the 44 bytes that every such file begins with.
fn words_in(sound: &[u8]) -> String {
    String::from_utf8_lossy(sound.get(44..).unwrap_or_default()).into_owned()
}

/// The test program itself, told to play a part. `test` is the name of an ignored test in it that only calls [`play`].
pub fn program(test: &str, role: &str) -> Program {
    Program {
        exe: std::env::current_exe().expect("a running program has a file"),
        // Behind the two dashes the test program takes our own arguments for names of tests, and there are none like that.
        before: ["--exact", test, "--ignored", "--nocapture", "--test-threads=1", "--"].map(Into::into).to_vec(),
        set: vec![(ROLE.into(), role.into())],
        runs: match role {
            MLX => Runs::Mlx,
            OPENVINO => Runs::OpenVino,
            strata::STRATA | strata::SETUP => Runs::Strata,
            BETELGEUSE => Runs::Betelgeuse,
            _ => Runs::Llama,
        },
    }
}

struct Stage {
    role: String,
    key: String,
    args: Vec<String>,
    asked: AtomicU32,
    broken: AtomicBool,
}

fn say(line: &str) {
    eprintln!("{line}");
}

fn argument<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|n| args.get(n + 1)).map(String::as_str)
}

/// Plays the server, if the program was started for that.
pub fn play() {
    let Ok(role) = std::env::var(ROLE) else { return };
    let args: Vec<String> = std::env::args().collect();
    if role == "no-runtime" {
        // What Windows says when a library is missing that the program was built with.
        std::process::exit(0xC000_0135_u32 as i32);
    }
    if role.starts_with(studio::STUDIO) {
        studio::play(&role, &args);
    }
    if role == strata::SETUP {
        strata::setup(&args);
    }
    if args.iter().any(|a| a == "--version") {
        say(if role == strata::STRATA { "Strata 0.1.99" } else { "OpenVINO Model Server 2026.5.1.pretend" });
        std::process::exit(0);
    }
    if args.iter().any(|a| a == "--list-devices") {
        say("Available devices:");
        if role == MLX {
            say("  MLX0: Apple M1 (5461 MiB, 5461 MiB free)");
            std::process::exit(0);
        }
        say("  CUDA0: Pretend RTX (12288 MiB, 11000 MiB free)");
        say("  BLAS: Accelerate (0 MiB, 0 MiB free)");
        std::process::exit(0);
    }
    if role == BETELGEUSE && args.iter().any(|a| a == "--moe-cache-fit") {
        say("error: invalid argument: --moe-cache-fit");
        std::process::exit(1);
    }
    let file = argument(&args, "--model").or(argument(&args, "--model_path")).unwrap_or_default().to_ascii_lowercase();
    let known = ["no-memory", "too-new", "damaged", "silent", "dies"];
    let bad = known.into_iter().find(|k| file.contains(k));
    if role == OPENVINO && file.contains("no-graphics") && argument(&args, "--target_device") != Some("CPU") {
        say("[modelmanager][error] Exception from src/plugins/intel_gpu/src/runtime/ocl/ocl_engine.cpp:202: no luck");
        std::process::exit(1);
    }
    if let (MLX, Some(bad)) = (role.as_str(), bad) {
        say(match bad {
            "no-memory" => "error: RuntimeError: [METAL] Command buffer execution failed: Insufficient Memory",
            "too-new" => "error: ValueError: Model type tomorrow not supported.",
            _ => "error: RuntimeError: [load_safetensors] Incomplete metadata in model.safetensors",
        });
        std::process::exit(1);
    }
    let role = match role.as_str() {
        BY_NAME => bad.unwrap_or("good").to_string(),
        _ => role,
    };
    match role.as_str() {
        "no-memory" => {
            say("ggml_vulkan: Device memory allocation of size 9 failed.");
            say("llama_model_load: error loading model: unable to allocate Vulkan0 buffer");
            std::process::exit(1);
        }
        "too-new" => {
            say("llama_model_load: error loading model: unknown model architecture: 'tomorrow'");
            std::process::exit(1);
        }
        "damaged" => {
            say(
                "gguf_init_from_file_impl: tensor data is not within the file bounds, model is corrupted or incomplete",
            );
            std::process::exit(1);
        }
        "silent" => std::process::exit(7),
        _ => {}
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
    runtime.expect("the system gives threads").block_on(serve(role, args));
}

async fn serve(role: String, args: Vec<String>) {
    let port = argument(&args, "--port")
        .or(argument(&args, "--rest_port"))
        .expect("the app always says which port")
        .to_string();
    let Ok(listener) = tokio::net::TcpListener::bind(format!("127.0.0.1:{port}")).await else {
        // Another test was quicker. The real one says it like this, and then the app takes the next port.
        say("start: couldn't bind HTTP server socket, hostname: 127.0.0.1");
        std::process::exit(1);
    };
    let key = std::env::var(match role.as_str() {
        OPENVINO => "API_KEY",
        strata::STRATA => "STRATA_API_KEY",
        _ => "LLAMA_API_KEY",
    })
    .unwrap_or_default();
    let stage = Arc::new(Stage { role, key, args, asked: AtomicU32::new(0), broken: AtomicBool::new(false) });
    let app = axum::Router::new()
        .route("/v1/chat/completions", post(chat))
        .route("/v1/audio/transcriptions", post(hear))
        .route("/tts", post(read))
        .route("/v1/embeddings", post(mean));
    // What one of them does not have, nobody may ask it for.
    let app = match stage.role.as_str() {
        OPENVINO => app.route("/v2/health/ready", get(health)),
        _ => app.route("/health", get(health)).route("/props", get(props)),
    }
    .with_state(stage.clone());
    if stage.role == OPENVINO {
        say("[modelmanager][info][modelmanager.cpp:238] Available devices for Open VINO: CPU");
        return axum::serve(listener, app).await.expect("it serves until it is stopped");
    }
    if stage.role == strata::STRATA {
        say("[strata] experts loaded: 12.5 GB in RAM");
        return axum::serve(listener, app).await.expect("it serves until it is stopped");
    }
    if stage.role == MLX {
        // Everything is on the graphics part, and memory for a conversation is taken when somebody speaks.
        say("mlx:       MLX0 model buffer size = 1000.00 MiB");
        say("mlx:       MLX0 compute buffer size = 50.00 MiB");
        say("mlx:       MLX0 compute buffer size = 100.00 MiB");
        return axum::serve(listener, app).await.expect("it serves until it is stopped");
    }
    say("load_tensors: offloaded 20/33 layers to GPU");
    say("load_tensors:   CPU_Mapped model buffer size =    40.00 MiB");
    say("load_tensors:        CUDA0 model buffer size =  1000.00 MiB");
    say("llama_kv_cache:      CUDA0 KV buffer size =   100.00 MiB");
    say("llama_context:  CUDA_Host  output buffer size =    10.00 MiB");
    if stage.role == "dies" {
        tokio::spawn(async {
            tokio::time::sleep(Duration::from_millis(1_200)).await;
            say("ggml_backend_cuda_buffer_type_alloc_buffer: failed to allocate CUDA0 buffer of size 99");
            std::process::exit(1);
        });
    }
    axum::serve(listener, app).await.expect("it serves until it is stopped");
}

async fn health(State(s): State<Arc<Stage>>) -> Response {
    // The first question always comes too early.
    if s.role == "slow" || s.asked.fetch_add(1, Ordering::SeqCst) == 0 {
        let wait = json!({ "error": { "code": 503, "message": "Loading model", "type": "unavailable_error" } });
        return (StatusCode::SERVICE_UNAVAILABLE, Json(wait)).into_response();
    }
    Json(json!({ "status": "ok" })).into_response()
}

fn knows_key(s: &Stage, headers: &HeaderMap) -> bool {
    headers.get("authorization").and_then(|v| v.to_str().ok()) == Some(&format!("Bearer {}", s.key))
}

async fn props(State(s): State<Arc<Stage>>, headers: HeaderMap) -> Response {
    if !knows_key(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let context = argument(&s.args, "--ctx-size").or(argument(&s.args, "--context"));
    let context = context.and_then(|n| n.parse().ok()).or(strata::context(&s.args)).unwrap_or(32_768);
    if s.role == MLX {
        return Json(json!({
            "default_generation_settings": { "n_ctx": context },
            "modalities": { "vision": false, "audio": false },
            "chat_template_caps": { "supports_tools": true, "supports_tool_calls": true, "supports_parallel_tool_calls": true },
            "build_info": "mlx-lm 0.32.2, mlx 0.33.0",
        }))
        .into_response();
    }
    Json(json!({
        "default_generation_settings": { "n_ctx": context },
        "total_slots": 1,
        "modalities": { "vision": argument(&s.args, "--mmproj").is_some() || s.role == strata::STRATA, "audio": false },
        "chat_template_caps": {
            "supports_tools": true, "supports_tool_calls": true, "supports_parallel_tool_calls": true,
            "supports_reasoning_effort": true, "reasoning_effort_levels": ["low", "high", "max"], "reasoning_effort_rejected": ["max"]
        },
        "build_info": if s.role == strata::STRATA { "Strata 0.1.99" } else { "b13692-pretend" },
    }))
    .into_response()
}

/// Writes down the words that the sound holds, and the language it was told.
async fn hear(State(s): State<Arc<Stage>>, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    if !knows_key(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let kind = headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let edge = kind.split_once("boundary=").map(|(_, e)| format!("--{e}")).unwrap_or_default();
    let find = |all: &[u8], what: &[u8]| all.windows(what.len()).position(|w| w == what);
    let mut rest = &body[..];
    let (mut words, mut language) = (String::new(), String::new());
    while let Some(at) = find(rest, edge.as_bytes()) {
        rest = &rest[at + edge.len()..];
        let Some(end) = find(rest, edge.as_bytes()) else { break };
        let part = &rest[..end];
        let Some(gap) = find(part, b"\r\n\r\n") else { continue };
        let (head, value) = (String::from_utf8_lossy(&part[..gap]).into_owned(), &part[gap + 4..part.len() - 2]);
        if head.contains("name=\"file\"") {
            words = words_in(value);
        } else if head.contains("name=\"language\"") {
            language = format!(" ({})", String::from_utf8_lossy(value));
        }
    }
    Json(json!({ "type": "transcript.text.done", "text": format!("{words}{language}") })).into_response()
}

/// Says who reads it, how fast, and what.
async fn read(State(s): State<Arc<Stage>>, headers: HeaderMap, Json(ask): Json<Value>) -> Response {
    if !knows_key(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let text = ask["input"].as_str().unwrap_or_default();
    if text == BREAKS || s.broken.load(Ordering::SeqCst) {
        s.broken.store(true, Ordering::SeqCst);
        let error = json!({ "error": { "code": 500, "message": "failed to process TTS prompt" } });
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
    }
    let clip = ask["speaker_ref_b64"]
        .as_str()
        .map(|c| format!("a clip of {} bytes", c.len() / 4 * 3 - c.matches('=').count()));
    if clip.is_some() && text == ENDLESS && ask["seed"] == 1 {
        return ([(CONTENT_TYPE, "audio/wav")], spoken(&" ".repeat(200_000))).into_response();
    }
    let voice = clip.as_deref().or(ask["voice"].as_str()).unwrap_or_default();
    if voice == "nobody" {
        let error =
            json!({ "error": { "code": 400, "message": "unknown voice \"nobody\", see \"voices\" in GET /props" } });
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }
    let speed = ask["speed"].as_f64().unwrap_or(1.0);
    let words = format!("{voice} {speed}: {text}");
    ([(CONTENT_TYPE, "audio/wav")], spoken(&words)).into_response()
}

/// Which words the stand-in takes for the same. A text means the groups that its words belong to.
const ALIKE: [&[&str]; 8] = [
    &["shop", "store", "kedai", "laden", "branch"],
    &["tests", "test", "check", "checks", "broke"],
    &["invoice", "invoices", "bill", "bills", "billing", "pay"],
    &["colour", "colours", "blue", "red", "green", "paint"],
    &["daughter", "girl", "child", "nur"],
    &["cookie", "login", "signed", "password", "getsession"],
    &["ship", "parcel", "deliver", "delivery"],
    &["tea", "drink", "teh"],
];
/// A word that counts as so many tokens that the app's guess is wrong.
pub const MANY_TOKENS: &str = " \u{1f375}\u{1f375}\u{1f375}\u{1f375}";

async fn mean(State(s): State<Arc<Stage>>, headers: HeaderMap, Json(ask): Json<Value>) -> Response {
    if !knows_key(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let input: Vec<&str> = ask["input"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let tokens = |t: &str| t.split_whitespace().count() + t.matches('\u{1f375}').count() * 20;
    if let Some(many) = input.iter().map(|t| tokens(t)).find(|n| *n > 2_048) {
        let why =
            format!("request ({many} tokens) exceeds the available context size (2048 tokens), try increasing it");
        let error = json!({ "error": { "code": 400, "message": why, "type": "exceed_context_size_error" } });
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }
    if input.iter().any(|t| t.contains(BREAKS)) {
        let error = json!({ "error": { "code": 500, "message": "Compute error.", "type": "server_error" } });
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
    }
    if input.iter().any(|t| t.contains(SLOWLY)) {
        tokio::time::sleep(Duration::from_millis(2_500)).await;
    }
    let numbers = |text: &str| {
        let text = text.split_once("Query:").map_or(text, |(_, q)| q).to_lowercase();
        let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).collect();
        let mut out: Vec<f64> =
            ALIKE.iter().map(|g| if g.iter().any(|w| words.contains(w)) { 1.0 } else { 0.0 }).collect();
        // Something is always there, or a text without such words would mean nothing at all.
        out.push(0.2);
        out
    };
    let data =
        input.iter().enumerate().map(|(at, t)| json!({ "object": "embedding", "index": at, "embedding": numbers(t) }));
    // The order is not promised.
    let data: Vec<Value> = data.collect::<Vec<_>>().into_iter().rev().collect();
    Json(json!({ "object": "list", "data": data, "usage": { "prompt_tokens": 9, "total_tokens": 9 } })).into_response()
}

/// Speeds that follow from the arguments in a simple way, so that a test can know what has to come out.
async fn chat(State(s): State<Arc<Stage>>, headers: HeaderMap, Json(ask): Json<Value>) -> Response {
    if !knows_key(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let number = |name: &str| argument(&s.args, name).and_then(|n| n.parse::<f64>().ok());
    let messages = ask["messages"].as_array().into_iter().flatten().filter_map(|m| m["content"].as_str());
    let text: String = messages.collect::<Vec<_>>().join("\n");
    let reading = if number("--ubatch-size") == Some(1_024.0) { 2_000.0 } else { 1_000.0 };
    let writing = if s.args.iter().any(|a| a.contains("ngram-mod")) { 60.0 } else { 40.0 };
    let written = ask["max_tokens"].as_u64().unwrap_or(16);
    // As the real one: a single token comes with the end of the reading, so there is no speed to name.
    let writing = if written > 1 { writing } else { 0.0 };
    if text.contains(SLOWLY) {
        tokio::time::sleep(Duration::from_millis(900)).await;
    }
    // MLX is told no name, only a folder, and Strata only a file with settings.
    let folder = argument(&s.args, "--model").and_then(|m| Path::new(m).file_name()?.to_str());
    let settings = argument(&s.args, "--profile").and_then(|m| Path::new(m).file_stem()?.to_str());
    let name = argument(&s.args, "--alias").or(argument(&s.args, "--model_name"));
    let model = name.or(folder).or(settings).unwrap_or("pretend");
    // The real one only knows its own name, unless it is told otherwise.
    if s.role == strata::STRATA && std::env::var("STRATA_ANY_MODEL").is_err() && ask["model"] != model {
        let error = json!({ "error": { "message": format!("The model is not loaded; currently serving '{model}'") } });
        return (StatusCode::NOT_FOUND, Json(error)).into_response();
    }
    let words = format!("This is {model}.");
    let usage = json!({ "prompt_tokens": text.len() / 4, "completion_tokens": written });
    if ask["stream"] == true {
        let choice = |delta: Value, end: Value| {
            let choices = json!([{ "index": 0, "delta": delta, "finish_reason": end }]);
            format!(
                "data: {}\n\n",
                json!({ "id": "x", "object": "chat.completion.chunk", "model": model, "choices": choices })
            )
        };
        let lines = [
            choice(json!({ "role": "assistant", "content": null }), Value::Null),
            choice(json!({ "content": words }), Value::Null),
            choice(json!({}), "stop".into()),
            format!("data: {}\n\n", json!({ "id": "x", "model": model, "choices": [], "usage": usage })),
            "data: [DONE]\n\n".to_string(),
        ];
        return ([(CONTENT_TYPE, "text/event-stream")], lines.concat()).into_response();
    }
    Json(json!({
        "id": "x", "object": "chat.completion", "model": model,
        "choices": [{ "index": 0, "finish_reason": "length", "message": { "role": "assistant", "content": words } }],
        "usage": usage,
        "timings": {
            "cache_n": 0, "prompt_n": text.len() / 4, "prompt_per_second": reading,
            "predicted_n": written, "predicted_per_second": writing
        }
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    /// Not a test: other tests start the program with this name, and then it plays the server.
    #[test]
    #[ignore = "started by other tests"]
    fn play() {
        super::play();
    }
}
