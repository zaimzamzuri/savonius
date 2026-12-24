//! Lists for the terminal: providers, models, use. And connecting an account.

use crate::args::Args;
use crate::ask::line;
use crate::engine::Engine;
use jiff::{Timestamp, tz::TimeZone};
use serde_json::{Value, json};
use std::io::{IsTerminal, Read};

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// Columns next to each other. The last one is not filled up.
fn table(rows: &[Vec<String>]) {
    let width = |i: usize| rows.iter().filter_map(|r| r.get(i)).map(|c| c.chars().count()).max().unwrap_or(0);
    let widths: Vec<usize> = (0..rows.iter().map(Vec::len).max().unwrap_or(0)).map(width).collect();
    for row in rows {
        let cells = row.iter().zip(&widths).map(|(cell, w)| format!("{cell:<w$}", w = *w));
        println!("  {}", cells.collect::<Vec<_>>().join("  ").trim_end());
    }
}

/// 12345 as "12,345".
fn number(n: f64) -> String {
    let digits = format!("{:.0}", n.abs());
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0.0 { format!("-{out}") } else { out }
}

fn when(ms: &Value) -> String {
    let Some(at) = ms.as_i64().and_then(|ms| Timestamp::from_millisecond(ms).ok()) else { return String::new() };
    at.to_zoned_datetime(TimeZone::system()).strftime("%d %b, %H:%M").to_string()
}

pub async fn providers(engine: &Engine) -> Result<(), String> {
    let all = engine.get("/providers").await?;
    let mut rows = Vec::new();
    for p in list(&all) {
        let state = match list(&p["accounts"]) {
            [] => "-".into(),
            many => {
                let ready: i64 = many.iter().filter_map(|a| a["ready"].as_i64()).sum();
                if ready > 0 { format!("{ready} ready") } else { text(&many[0]["note"]).to_string() }
            }
        };
        rows.push(vec![text(&p["id"]).into(), state, text(&p["class_label"]).into(), text(&p["summary"]).into()]);
    }
    table(&rows);
    println!("\n  connect NAME adds an account. Nothing here is ever paid for.");
    Ok(())
}

pub async fn models(engine: &Engine, args: &Args) -> Result<(), String> {
    let all = engine.get("/models").await?;
    let wanted = args.rest().to_lowercase();
    let mut rows = Vec::new();
    for m in list(&all) {
        let name = format!("{}/{}", text(&m["provider_id"]), text(&m["upstream_id"]));
        let hit = wanted.is_empty() || name.contains(&wanted) || text(&m["name"]).to_lowercase().contains(&wanted);
        let ready = m["ready"] == true;
        if !hit || !(ready || args.has("all")) {
            continue;
        }
        let window = m["caps"]["context"].as_f64().map(|n| format!("{}K", number(n / 1000.0))).unwrap_or_default();
        let state = match (ready, m["left"].as_f64()) {
            (true, Some(left)) => format!("{:.0}% left", left * 100.0),
            (true, None) => "ready".into(),
            (false, _) => text(&m["reasons"][0]).into(),
        };
        rows.push(vec![name, window, state]);
    }
    if rows.is_empty() {
        println!("  Nothing to show. \"models --all\" also lists the ones that cannot answer now, with the reason.");
    }
    table(&rows);
    Ok(())
}

pub async fn usage(engine: &Engine, args: &Args) -> Result<(), String> {
    let days: u32 = match args.value("days") {
        Some(d) => d.parse().ok().filter(|d| (1..=365).contains(d)).ok_or("--days is a number from 1 to 365.")?,
        None => 1,
    };
    let offset = TimeZone::system().to_offset(Timestamp::now()).seconds() / 60;
    let all = engine.get(&format!("/usage?days={days}&offset={offset}")).await?;
    let mut rows = vec![["", "requests", "failed", "tokens in", "tokens out"].map(String::from).to_vec()];
    for p in list(&all["providers"]) {
        let n = |field: &str| number(p[field].as_f64().unwrap_or(0.0));
        rows.push(vec![text(&p["name"]).into(), n("requests"), n("failed"), n("input_tokens"), n("output_tokens")]);
    }
    if rows.len() == 1 {
        println!("  Nothing was used {}.", if days == 1 { "today".into() } else { format!("in {days} days") });
    } else {
        table(&rows);
    }
    let mut left = Vec::new();
    for account in list(&engine.get("/quotas").await?) {
        for l in list(&account["levels"]) {
            let Some(limit) = l["limit"].as_f64() else { continue };
            let rest = l["remaining"].as_f64().unwrap_or(limit);
            if rest >= limit && !args.has("all") {
                continue;
            }
            left.push(vec![
                text(&account["provider"]).into(),
                format!("{} of {}", number(rest), number(limit)),
                format!("{} {}", text(&l["label"]), per(&l["window"])).trim_end().to_string(),
                when(&l["resets_at"]),
            ]);
        }
    }
    if !left.is_empty() {
        println!("\n  Left");
        table(&left);
    }
    Ok(())
}

fn per(window: &Value) -> String {
    match (window.as_str(), window["seconds"].as_i64()) {
        (_, Some(60)) => "a minute".into(),
        (_, Some(s)) if s % 3600 == 0 => format!("in {} h", s / 3600),
        (_, Some(s)) => format!("in {s} s"),
        (Some("total"), _) => "in total".into(),
        (Some("in_flight") | None, _) => String::new(),
        (Some(w), _) => format!("a {w}"),
    }
}

/// Small real questions to the connected providers. The code it ends with: 0 all is well, 2 something is not.
pub async fn try_out(engine: &Engine, args: &Args) -> Result<u8, String> {
    let all = engine.get("/providers").await?;
    let wanted = args.rest().to_lowercase();
    let meant = |p: &Value| wanted.is_empty() || [text(&p["id"]), &text(&p["name"]).to_lowercase()].contains(&&*wanted);
    let mine = list(&all).iter().filter(|p| p["simulated"] != true && meant(p));
    let mine: Vec<(&Value, &Value)> = mine.flat_map(|p| list(&p["accounts"]).iter().map(move |a| (p, a))).collect();
    if mine.is_empty() {
        println!("  No account is connected that could be tried. connect NAME adds one.");
        return Ok(0);
    }
    let mut code = 0;
    for (p, a) in mine {
        let (name, label) = (text(&p["name"]), text(&a["label"]));
        println!("  {name}{}", if label == name { String::new() } else { format!(", {label}") });
        let mut rows = Vec::new();
        match engine.post("/providers/prove", &json!({ "account_id": a["id"] })).await {
            Ok(proof) => {
                for s in list(&proof["steps"]) {
                    let mark = match s["ok"].as_bool() {
                        Some(true) => "good",
                        Some(false) => "BAD",
                        None => "-",
                    };
                    rows.push(vec![
                        format!("  {mark}"),
                        text(&s["what"]).into(),
                        text(&s["model"]).into(),
                        text(&s["note"]).into(),
                    ]);
                }
            }
            Err(e) => rows.push(vec!["  BAD".into(), e.replace('\n', " ")]),
        }
        code = if rows.iter().any(|r| r[0].ends_with("BAD")) { 2 } else { code };
        table(&rows);
    }
    Ok(code)
}

async fn sure(question: &str) -> Option<bool> {
    line(&format!("{question} [y/n]")).await.map(|l| l.to_lowercase().starts_with('y'))
}

pub async fn connect(engine: &Engine, args: &Args) -> Result<(), String> {
    let all = engine.get("/providers").await?;
    let wanted = args.rest().to_lowercase();
    let known = list(&all);
    let Some(p) = known.iter().find(|p| text(&p["id"]) == wanted || text(&p["name"]).to_lowercase() == wanted) else {
        let ids: Vec<&str> = known.iter().map(|p| text(&p["id"])).collect();
        return Err(format!("Which provider? Write one of these behind the command: {}", ids.join(", ")));
    };
    let present = std::io::stdin().is_terminal();
    eprintln!("{}: {}", text(&p["name"]), text(&p["summary"]));
    for note in list(&p["notes"]).iter().chain([&p["overage_note"], &p["privacy"]["note"]]) {
        if !text(note).is_empty() {
            eprintln!("  - {}", text(note));
        }
    }
    if p["own"] == true {
        eprintln!("  - This provider did not come with the app. Everything goes to {}", text(&p["base_url"]));
    }
    let plans = list(&p["tiers"]);
    let mut plan = plans.iter().find(|t| args.value("plan").is_some_and(|id| t["id"] == id));
    if let (None, Some(id)) = (plan, args.value("plan")) {
        return Err(format!("{} has no plan \"{id}\".", text(&p["name"])));
    }
    if plan.is_none() && plans.len() > 1 && present {
        eprintln!("\nWhat does the account have?");
        for (i, t) in plans.iter().enumerate() {
            eprintln!("  {}  {} {}", i + 1, text(&t["label"]), text(&t["unlock"]));
        }
        let n = line("Number (Enter for 1):").await.and_then(|l| l.parse::<usize>().ok()).unwrap_or(1);
        plan = Some(plans.get(n.wrapping_sub(1)).ok_or("There is no plan with this number.")?);
    }
    let mut input = json!({ "provider_id": p["id"], "tier": plan.or(plans.first()).map(|t| &t["id"]), "label": args.value("label") });
    if plan.or(plans.first()).is_none_or(|t| t["asks_money"] != false) {
        input["funded"] = json!(sure("Is there money or a card on this account?").await);
    }
    if p["overage"]["kind"] == "setting" {
        let setting = text(&p["overage"]["setting"]);
        if sure(&format!("Is \"{setting}\" switched off in the account?")).await == Some(true) {
            input["settings_off"] = json!([setting]);
        }
    }
    if p["needs_key"] == true {
        let key = if present {
            eprintln!("\nThe key is made here: {}", text(&p["key_url"]));
            rpassword::prompt_password("Key (it stays hidden): ").map_err(|e| e.to_string())?
        } else {
            let mut key = String::new();
            std::io::stdin().read_to_string(&mut key).map_err(|e| e.to_string())?;
            key
        };
        input["key"] = json!(key.trim());
    }
    let made = engine.post("/providers/connect", &input).await?;
    let report = &made["report"];
    let count = |name: &str| report[name].as_i64().unwrap_or(0);
    println!("{} is connected: {} models, {} of them free.", text(&p["name"]), count("models"), count("free"));
    if count("free") == 0 {
        println!("None of them can be used now. \"models --all\" shows why.");
    }
    Ok(())
}
