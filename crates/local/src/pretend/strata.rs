//! The setup of Strata, played. What it is told as the model says how it behaves.

use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

/// Plays its server.
pub const STRATA: &str = "strata";
/// Plays its setup.
pub const SETUP: &str = "strata-setup";
/// So many bytes come for a model, in pieces of this size.
pub const PIECES: u64 = 20;
pub const PIECE: u64 = 1_000;

fn say(event: &str, mut more: Value) {
    more["schema_version"] = json!(1);
    more["event"] = json!(event);
    println!("{more}");
}

fn end(code: i32, settings: Option<&Path>) -> ! {
    say("done", json!({ "exit_code": code, "run_config": settings }));
    std::process::exit(code)
}

pub fn setup(args: &[String]) -> ! {
    let of = |name: &str| super::argument(args, name).unwrap_or_default().to_string();
    let (model, home) = (of("--model"), of("--data-dir"));
    let settings = std::env::var("STRATA_INSTALL_DIR").unwrap_or_default();
    let whole = args.iter().any(|a| a == "--no-start") && of("--output") == "jsonl" && !of("--family").is_empty();
    let around = std::env::var("STRATA_CONTROL_INSTALL").as_deref() == Ok("1")
        && std::env::var("STRATA_UPDATE_FEED").is_ok_and(|f| f.starts_with("https://"))
        && std::env::var("STRATA_COMPONENTS_DIR").is_ok_and(|f| Path::new(&f).is_absolute());
    if !whole || !around || settings.is_empty() {
        eprintln!("called in a strange way: {args:?}");
        std::process::exit(9);
    }
    let home = Path::new(&home);
    let count = std::fs::OpenOptions::new().create(true).append(true).open(home.join("runs.txt"));
    writeln!(count.expect("the folder is there"), "{}", of("--context")).expect("it can be written");
    // The test program has begun a line of its own.
    println!();
    say("step", json!({ "n": 1, "title": "the graphics card" }));
    match model.as_str() {
        "NoCard" => {
            say("error", json!({ "message": "no NVIDIA GPU found", "hint": "use --backend hip", "exit_code": 1 }));
            end(1, None)
        }
        "NoRoom" => {
            let (needed, free) = (30_u64 << 30, 4_u64 << 30);
            say("error", json!({ "message": "full", "kind": "no_space", "needed_bytes": needed, "free_bytes": free }));
            end(1, None)
        }
        "Silent" => {
            eprintln!("Traceback (most recent call last):\nRuntimeError: boom");
            std::process::exit(3)
        }
        _ => {}
    }
    let file = home.join("models").join("big.strata");
    std::fs::create_dir_all(home.join("models")).expect("the folder is there");
    let mut out = std::fs::OpenOptions::new().create(true).append(true).open(&file).expect("it can be written");
    let there = out.metadata().map_or(0, |m| m.len());
    // As the real one: a file that was whole once is not looked at again.
    let whole = home.join("models").join("big.strata.done");
    for piece in if whole.exists() { PIECES..PIECES } else { there / PIECE..PIECES } {
        out.write_all(&vec![7; PIECE as usize]).expect("it can be written");
        let done = (piece + 1) * PIECE;
        say("progress", json!({ "label": "big.strata", "done_bytes": done, "total_bytes": PIECES * PIECE }));
        std::thread::sleep(Duration::from_millis(if model == "Slow" { 60 } else { 2 }));
    }
    std::fs::write(&whole, "today").expect("it can be written");
    say("ok", json!({ "message": "big.strata downloaded" }));
    let name = format!("strata-{}-{}.json", of("--family"), model.to_ascii_lowercase());
    let settings = Path::new(&settings).join(name);
    let text =
        json!({ "exe": "component:strata", "args": ["--max-context", of("--context")], "context": of("--context") });
    std::fs::write(&settings, text.to_string()).expect("it can be written");
    end(0, Some(&settings))
}

/// What the server is told by the settings of the model.
pub fn context(args: &[String]) -> Option<u32> {
    let text = std::fs::read_to_string(super::argument(args, "--profile")?).ok()?;
    serde_json::from_str::<Value>(&text).ok()?["context"].as_str()?.parse().ok()
}
