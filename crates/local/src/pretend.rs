//! A server that behaves like llama-server, for the tests here and for those of the engine. A test program starts itself a
//! second time to play it: only so the start, the end and the output of a real program are tried as well.

use crate::server::Program;
use axum::extract::{Json, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

const ROLE: &str = "PRETEND_LLAMA";
/// In this role the name of the model's file says how it behaves: "small-damaged.gguf".
pub const BY_NAME: &str = "by-name";
/// A question with these words is answered late.
pub const SLOWLY: &str = "take your time";

/// The test program itself, told to play a part. `test` is the name of an ignored test in it that only calls [`play`].
pub fn program(test: &str, role: &str) -> Program {
    Program {
        exe: std::env::current_exe().expect("a running program has a file"),
        // Behind the two dashes the test program takes our own arguments for names of tests, and there are none like that.
        before: ["--exact", test, "--ignored", "--nocapture", "--test-threads=1", "--"].map(Into::into).to_vec(),
        set: vec![(ROLE.into(), role.into())],
    }
}

struct Stage {
    role: String,
    key: String,
    args: Vec<String>,
    asked: AtomicU32,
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
    if args.iter().any(|a| a == "--list-devices") {
        say("Available devices:");
        say("  CUDA0: Pretend RTX (12288 MiB, 11000 MiB free)");
        say("  BLAS: Accelerate (0 MiB, 0 MiB free)");
        std::process::exit(0);
    }
    let file = argument(&args, "--model").unwrap_or_default().to_ascii_lowercase();
    let known = ["no-memory", "too-new", "damaged", "silent", "dies"];
    let role = match role.as_str() {
        BY_NAME => known.into_iter().find(|k| file.contains(k)).unwrap_or("good").to_string(),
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
    let port = argument(&args, "--port").expect("the app always says which port").to_string();
    let listener = tokio::net::TcpListener::bind(format!("127.0.0.1:{port}")).await.expect("the port is free");
    let key = std::env::var("LLAMA_API_KEY").unwrap_or_default();
    let stage = Arc::new(Stage { role, key, args, asked: AtomicU32::new(0) });
    let app = axum::Router::new()
        .route("/health", get(health))
        .route("/props", get(props))
        .route("/v1/chat/completions", post(chat))
        .with_state(stage.clone());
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
    let context = argument(&s.args, "--ctx-size").and_then(|n| n.parse().ok()).unwrap_or(32_768);
    Json(json!({
        "default_generation_settings": { "n_ctx": context },
        "total_slots": 1,
        "modalities": { "vision": argument(&s.args, "--mmproj").is_some(), "audio": false },
        "chat_template_caps": {
            "supports_tools": true, "supports_tool_calls": true, "supports_parallel_tool_calls": true,
            "supports_reasoning_effort": true, "reasoning_effort_levels": ["low", "high", "max"], "reasoning_effort_rejected": ["max"]
        },
        "build_info": "b13692-pretend",
    }))
    .into_response()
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
    let model = argument(&s.args, "--alias").unwrap_or("pretend");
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
