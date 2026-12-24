//! Copies of everything, and the way back.

use crate::args::Args;
use crate::engine::Engine;
use api::app::{App, Plain};
use api::{StartError, backup};
use domain::brand::brand;
use domain::clock::{Clock, SystemClock, local_moment, local_time};
use serde_json::json;
use std::path::Path;
use std::sync::Arc;

fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1_000)),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

fn chats(n: i64) -> String {
    if n == 1 { "1 chat".into() } else { format!("{n} chats") }
}

pub async fn backup(engine: &Engine) -> Result<(), String> {
    let made = engine.post("/backup", &json!({})).await?;
    println!(
        "{}\n{}. Your API keys are not in it: they stay in the credential manager of this computer.",
        made["path"].as_str().unwrap_or_default(),
        size(made["size"].as_u64().unwrap_or(0))
    );
    Ok(())
}

pub async fn list(engine: &Engine) -> Result<(), String> {
    let all = engine.get("/backups").await?;
    let items = all["items"].as_array().cloned().unwrap_or_default();
    if items.is_empty() {
        println!("There is none yet. The word \"backup\" makes one.");
    }
    for b in items {
        let why = match b["why"].as_str().unwrap_or_default() {
            "itself" => "made by the app",
            "before" => "made before another one was brought back",
            "update" => "made by an update",
            _ => "made by you",
        };
        println!(
            "{:<13} {:>9}  {:>10}  {}\n              {}",
            local_time(b["made_at"].as_i64().unwrap_or(0), SystemClock.now()),
            size(b["size"].as_u64().unwrap_or(0)),
            chats(b["conversations"].as_i64().unwrap_or(0)),
            b["problem"].as_str().unwrap_or(if b["ours"] == true { why } else { "from elsewhere" }),
            b["path"].as_str().unwrap_or_default(),
        );
    }
    Ok(())
}

/// What to do when the data itself cannot be read.
pub fn damaged(data: &Path, e: &StartError) -> String {
    let slug = &brand().slug;
    match backup::newest_good(data) {
        Some(b) => format!(
            "{e}\nThis brings back the backup from {}. The damaged files are kept in a folder of their own.\n\n  {slug} restore \"{}\"",
            local_moment(b.made_at, SystemClock.now()),
            b.path.display()
        ),
        None => format!("{e}\nIf you have a backup, this brings it back:\n\n  {slug} restore FILE"),
    }
}

pub async fn restore(data: &Path, args: &Args) -> Result<(), String> {
    let file = args.rest();
    if file.is_empty() {
        return Err("After \"restore\" comes the file. The word \"backups\" shows those there are.".into());
    }
    let file = std::path::absolute(&file).map_err(|e| format!("{file}: {e}"))?;
    let name = &brand().name;
    if let Some(engine) = Engine::open(data).await? {
        let answer = engine.post("/backups/restore", &json!({ "path": file })).await?;
        println!(
            "{}",
            match answer["restarts"].as_bool() {
                Some(true) => format!("{name} starts again now, with this backup."),
                _ => format!("Close {name} and start it again. The backup comes back at that start."),
            }
        );
        return Ok(());
    }
    // Nothing is open, and on a new computer there is nothing at all yet.
    let kept = if data.join("app.db").exists() { " What was here before is kept as a backup too." } else { "" };
    std::fs::create_dir_all(data).map_err(|e| format!("{}: {e}", data.display()))?;
    let found = backup::plan(data, &file).map_err(|e| e.to_string())?;
    let app = App::usual(data.into(), Arc::new(Plain), args.has("verbose")).await.map_err(|e| e.to_string())?;
    app.close();
    match &app.back {
        Some(Err(why)) => return Err(why.clone()),
        Some(Ok(back)) if !back.left_out.is_empty() => {
            println!("The backup is back, with {}.{kept}", chats(found.conversations));
            println!("{name} did not make this file on this computer. So this is asked again or left out:");
            back.left_out.iter().for_each(|what| println!("- {what}"));
        }
        _ => println!("The backup is back, with {}.{kept}", chats(found.conversations)),
    }
    let accounts = app.desk.registry.accounts().unwrap_or_default();
    for a in accounts.iter().filter(|a| a.status == "FAILED") {
        println!("{}: {}", a.label, a.note.as_deref().unwrap_or_default());
    }
    Ok(())
}
