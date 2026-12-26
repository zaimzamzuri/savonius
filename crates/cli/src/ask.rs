//! One question, one answer, in the terminal. The answer goes to the standard output, everything else beside it, so that
//! a script gets only the answer.

use crate::args::Args;
use crate::engine::Engine;
use serde_json::{Value, json};
use std::io::{IsTerminal, Read, Write};
use std::path::Path;

/// The terminal, and whether the last line on it is finished.
struct Screen {
    live: bool,
    open_line: bool,
    said: bool,
}

impl Screen {
    fn answer(&mut self, text: &str) {
        if !self.live || text.is_empty() {
            return;
        }
        print!("{text}");
        let _ = std::io::stdout().flush();
        self.open_line = !text.ends_with('\n');
        self.said = true;
    }
    fn note(&mut self, text: &str) {
        if self.open_line {
            println!();
            self.open_line = false;
        }
        eprintln!("{text}");
    }
}

/// Reads one line from the person at the terminal. None: nobody is there.
pub async fn line(question: &str) -> Option<String> {
    if !std::io::stdin().is_terminal() {
        return None;
    }
    eprint!("{question} ");
    let _ = std::io::stderr().flush();
    tokio::task::spawn_blocking(|| {
        let mut text = String::new();
        std::io::stdin().read_line(&mut text).ok().filter(|n| *n > 0).map(|_| text.trim().to_string())
    })
    .await
    .ok()?
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

/// A project by its name, or by a folder. A folder that is not a project yet becomes one.
async fn project(engine: &Engine, wanted: &str) -> Result<Value, String> {
    let all = engine.get("/projects").await?;
    let folder = Path::new(wanted).canonicalize().ok().filter(|p| p.is_dir());
    let found = all.as_array().into_iter().flatten().find(|p| match &folder {
        Some(folder) => Path::new(text(&p["root"])).canonicalize().is_ok_and(|root| root == *folder),
        None => text(&p["name"]).eq_ignore_ascii_case(wanted) || p["id"] == wanted,
    });
    match (found, folder) {
        (Some(p), _) => Ok(p["id"].clone()),
        (None, Some(_)) => Ok(engine.post("/projects", &json!({ "root": wanted })).await?["id"].clone()),
        (None, None) => Err(format!("There is no project and no folder called \"{wanted}\".")),
    }
}

/// A model by the name people use for it.
async fn route(engine: &Engine, wanted: &str) -> Result<Value, String> {
    let all = engine.get("/models").await?;
    let w = wanted.to_lowercase();
    let names = |m: &Value| {
        let upstream = text(&m["upstream_id"]).to_lowercase();
        let provider = text(&m["provider_id"]);
        [text(&m["id"]).to_lowercase(), format!("{provider}/{upstream}"), text(&m["name"]).to_lowercase(), upstream]
    };
    let all: Vec<&Value> = all.as_array().into_iter().flatten().collect();
    let mut hits: Vec<&&Value> = all.iter().filter(|m| names(m).contains(&w)).collect();
    if hits.is_empty() {
        hits = all.iter().filter(|m| names(m).iter().any(|n| n.contains(&w))).collect();
    }
    match hits.as_slice() {
        [one] => Ok(one["id"].clone()),
        [] => Err(format!("No connected account has a free model called \"{wanted}\". \"models\" shows them all.")),
        many => {
            let list: Vec<String> =
                many.iter().map(|m| format!("  {}/{}", text(&m["provider_id"]), text(&m["upstream_id"]))).collect();
            Err(format!("\"{wanted}\" fits several models. Which one?\n{}", list.join("\n")))
        }
    }
}

/// All of a question, as the window shows it: what would be done, with what, where, and why that is asked.
fn question(a: &Value) -> String {
    let d = &a["details"];
    let (title, summary) = (text(&a["title"]), text(&a["summary"]));
    let list = |key: &str| d[key].as_array().cloned().unwrap_or_default();
    let mut out = vec![title.to_string()];
    if summary != title {
        out.push(summary.into());
    }
    for (name, value) in d["arguments"].as_object().into_iter().flatten() {
        out.push(format!("  {name}: {}", value.as_str().map_or_else(|| value.to_string(), str::to_string)));
    }
    out.extend(
        ["line", "sql", "url"].map(|key| text(&d[key])).iter().filter(|t| !t.is_empty()).map(|t| format!("  {t}")),
    );
    if !matches!(text(&d["folder"]), "" | ".") {
        out.push(format!("In the folder {}.", text(&d["folder"])));
    }
    if d["background"] == true {
        out.push(
            "It keeps running after this job, until you stop it under Tools, stop the job, or close the app.".into(),
        );
    }
    for file in list("runs") {
        out.push(format!("  It runs {}, a file of your project:", text(&file["path"])));
        out.push(file["text"].as_str().unwrap_or("  (not a text, so it cannot be shown)").into());
        if file["cut"] == true {
            out.push(
                "  It is long, so only its beginning and its end are shown. Open the file to read all of it.".into(),
            );
        }
    }
    if d["windows_asks"] == true {
        out.push("After your yes Windows asks you as well.".into());
    }
    out.extend(list("steps").iter().enumerate().map(|(i, s)| format!("  {}. {}", i + 1, text(s))));
    if d["agree"] == true {
        out.push("If the page asks something in a box, the answer is OK.".into());
    }
    out.push(text(&d["diff"]).into());
    for file in list("files") {
        let kind = Some(text(&file["kind"])).filter(|k| !matches!(*k, "" | "changed")).map(|k| format!(" ({k})"));
        out.push(format!("  {}{}", file.as_str().unwrap_or(text(&file["path"])), kind.unwrap_or_default()));
        out.push(text(&file["diff"]).into());
    }
    for task in list("tasks") {
        let named = Some(text(&task["title"])).filter(|t| !t.is_empty()).unwrap_or(text(&task["key"]));
        out.push(format!("  - {named} ({}): {}", text(&task["role"]), text(&task["objective"])));
    }
    let conflicts: Vec<String> = list("conflicts").iter().map(|c| text(c).to_string()).collect();
    if !conflicts.is_empty() {
        out.push(format!("You changed these files yourself in the meantime: {}", conflicts.join(", ")));
    }
    out.push(text(&a["why"]).into());
    out.retain(|line| !line.trim().is_empty());
    out.join("\n")
}

async fn decide(engine: &Engine, screen: &mut Screen, id: &str) -> Result<(), String> {
    let a = engine.get(&format!("/approvals/{id}")).await?;
    if text(&a["state"]) != "pending" {
        return Ok(());
    }
    screen.note(&format!("\n{}", question(&a)));
    let keep = a["can_remember"] == true;
    let ask = if keep { "Allow it? [y]es, yes for this [c]onversation, or [n]o:" } else { "Allow it? [y]es or [n]o:" };
    let verdict = match line(ask).await.map(|l| l.to_lowercase()) {
        Some(l) if l.starts_with('y') => json!({ "yes": true }),
        Some(l) if keep && l.starts_with('c') => json!({ "yes": true, "remember": "conversation" }),
        Some(_) => json!({ "yes": false }),
        None => {
            screen.note("Nobody is at the terminal to allow it, so the answer is no.");
            json!({ "yes": false, "note": "Nobody could be asked." })
        }
    };
    engine.post(&format!("/approvals/{id}/resolve"), &verdict).await.map(|_| ())
}

/// The code this program ends with: 0 done, 1 failed, 2 partly done, 3 waiting for an allowance.
pub async fn ask(engine: &Engine, args: &Args, usual_mode: &str) -> Result<u8, String> {
    let mut question = args.rest();
    if question.is_empty() || question == "-" {
        question.clear();
        if std::io::stdin().is_terminal() {
            return Err("What is the question? Write it behind the command, in quotes.".into());
        }
        std::io::stdin().read_to_string(&mut question).map_err(|e| e.to_string())?;
    }
    let mut options = json!({});
    if let Some(model) = args.value("model") {
        if args.value("mode") == Some("consensus") {
            return Err("Consensus always asks several models. Leave out --model, or choose another mode.".into());
        }
        options["route_id"] = route(engine, model).await?;
    }
    let project = match args.value("project") {
        Some(p) => project(engine, p).await?,
        None => Value::Null,
    };
    let mut events = engine.events().await?;
    let mode = args.value("mode").unwrap_or(usual_mode);
    let order = json!({ "text": question, "mode": mode, "project_id": project, "options": options });
    let run = engine.post("/ask", &order).await?;
    let id = text(&run["id"]).to_string();
    let as_json = args.has("json");
    let mut screen = Screen { live: std::io::stdout().is_terminal() && !as_json, open_line: false, said: false };
    let mut told_to_end = std::pin::pin!(crate::told_to_end());
    let status = loop {
        let event = tokio::select! {
            event = events.next() => event.ok_or("The engine has ended.")?,
            () = &mut told_to_end => {
                engine.post(&format!("/runs/{id}/cancel"), &json!({})).await?;
                screen.note("Stopped.");
                return Ok(1);
            }
        };
        if event["run_id"] != id.as_str() {
            continue;
        }
        if as_json {
            println!("{event}");
        }
        let main = event["task_id"].is_null();
        match text(&event["type"]) {
            "text_delta" if main => screen.answer(text(&event["text"])),
            "message_started" if main && screen.said => screen.answer("\n\n"),
            "route_failed" if main => {
                screen.note(&format!("  ({}: {})", text(&event["kind"]), text(&event["message"])))
            }
            "tool_execution_started" => screen.note(&format!("  > {}", text(&event["summary"]))),
            "tool_execution_completed" if event["status"] != "SUCCEEDED" => {
                screen.note(&format!("  ! {}", text(&event["summary"])));
            }
            "task_changed" if !main => {
                let status = text(&event["status"]).to_lowercase().replace('_', " ");
                screen.note(&format!("  [{status}] {}", text(&event["title"])));
            }
            "warning" => screen.note(&format!("  {}", text(&event["message"]))),
            "error" => screen.note(&format!("{}\n{}", text(&event["message"]), text(&event["advice"]))),
            "approval_requested" => decide(engine, &mut screen, text(&event["approval_id"])).await?,
            "run_changed" if text(&event["status"]).starts_with("WAITING_FOR_Q") => {
                screen.note(text(&event["note"]));
                break "WAITING".to_string();
            }
            "run_completed" => break text(&event["status"]).to_string(),
            "run_cancelled" => break "CANCELLED".to_string(),
            _ => {}
        }
    };
    if !screen.said && !as_json {
        let path = format!("/conversations/{}", text(&run["conversation_id"]));
        let talk = engine.get(&path).await?;
        let last = talk["messages"].as_array().and_then(|m| m.iter().rfind(|m| m["role"] == "assistant")).cloned();
        let parts = last.unwrap_or_default()["parts"].as_array().cloned().unwrap_or_default();
        let answer: String = parts.iter().filter(|p| p["type"] == "text").map(|p| text(&p["text"])).collect();
        if !answer.is_empty() {
            println!("{answer}");
        }
    } else if screen.open_line {
        println!();
    }
    Ok(match status.as_str() {
        "COMPLETED" => 0,
        "PARTIALLY_COMPLETED" => 2,
        "WAITING" => 3,
        _ => 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_in_the_terminal_leaves_nothing_out() {
        let all = question(&json!({
            "title": "Run a program", "summary": "Run npm test", "why": "Runs a program on your computer.",
            "details": {
                "line": "npm test -- --all", "folder": "shop", "background": true, "sql": "DELETE FROM a", "url": "https://a.example/x",
                "arguments": { "to": "mia@a.example", "copies": 2 }, "steps": ["type \"a\" into 1", "click the button \"Buy\""], "agree": true,
                "runs": [{ "path": "do.cmd", "text": "net stop x", "cut": true }, { "path": "a.exe", "text": null }], "windows_asks": true,
                "diff": "+one", "files": ["plain.txt", { "path": "b.rs", "kind": "new", "diff": "+two" }], "conflicts": ["c.rs"],
                "tasks": [{ "key": "k", "title": "Look", "role": "coder", "objective": "Read it" }]
            }
        }));
        for part in [
            "Run a program",
            "Run npm test",
            "Runs a program on your computer.",
            "npm test -- --all",
            "In the folder shop.",
            "It keeps running",
            "DELETE FROM a",
            "https://a.example/x",
            "to: mia@a.example",
            "copies: 2",
            "1. type \"a\" into 1",
            "2. click the button \"Buy\"",
            "the answer is OK",
            "do.cmd, a file of your project",
            "net stop x",
            "Open the file to read all of it",
            "not a text",
            "Windows asks you as well",
            "+one",
            "plain.txt",
            "b.rs (new)",
            "+two",
            "meantime: c.rs",
            "Look (coder): Read it",
        ] {
            assert!(all.contains(part), "{part} is not in:\n{all}");
        }
        assert_eq!(question(&json!({ "title": "Start?", "summary": "Start?", "why": "" })), "Start?");
    }
}
