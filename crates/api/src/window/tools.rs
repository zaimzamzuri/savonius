//! What models may do on this computer: the tools, the open questions, and what the user decided before.

use super::{Input, Words};
use crate::app::App;
use crate::oops::{Answer, Oops};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use engine::approvals::Verdict;
use engine::toolbox::Offer;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use tools::Category;
use tools::permission::Say;

type Here = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/tools", get(list))
        .route("/tools/{name}", axum::routing::patch(switch))
        .route("/permissions", get(rules).post(add_rule))
        .route("/permissions/{id}", delete(remove_rule))
        .route("/approvals", get(pending))
        .route("/approvals/{id}", get(one))
        .route("/approvals/{id}/resolve", post(resolve))
        .route("/web-search", get(search))
        .route("/web-search/check", post(check_search))
        .route("/web-search/key", post(add_search_key).delete(remove_search_key))
        .route("/admin", post(rights_on))
        .route("/admin/{conversation}", delete(rights_off))
        .route("/processes", get(processes))
        .route("/processes/{id}/stop", post(stop_process))
}

/// Every tool there is, the ones of tool servers included.
pub fn every(app: &App) -> Vec<Offer> {
    let own = tools::specs().iter().map(Offer::from);
    let more = engine::helpers::known(&app.desk.words().kits).into_iter().chain(app.desk.media.tools());
    own.chain(more).chain(engine::films::tools()).chain(app.desk.servers.known()).collect()
}

async fn list(State(app): Here) -> Answer<Json<Value>> {
    let settings = app.desk.settings.get();
    let words = app.desk.words();
    let counts: std::collections::HashMap<String, (i64, i64)> = app.desk.db.read(|c| {
        let mut s = c.prepare("SELECT tool, count(*), sum(status = 'SUCCEEDED') FROM tool_executions GROUP BY 1")?;
        Ok(s.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?.collect::<Result<_, _>>()?)
    })?;
    let browser = tools::browser::find(&settings.tools.browser);
    let all = every(&app);
    // Steps the app takes by itself are not in the list, but they show up in what happened. So do the tools of servers
    // that are switched off now.
    let mut titles: std::collections::BTreeMap<String, String> = app.desk.servers.titles().into_iter().collect();
    titles.extend(all.iter().map(|o| (o.name.clone(), o.title.clone())));
    titles.insert(engine::merge::NAME.into(), engine::merge::TITLE.into());
    titles.insert(engine::toolbox::back::NAME.into(), engine::toolbox::back::TITLE.into());
    let mut groups: Vec<Value> = words.kits.kits.iter().map(|k| json!(k)).collect();
    for server in app.desk.servers.names() {
        let its = all.iter().filter(|o| o.category == Category::Mcp && o.source == server);
        let its: Vec<&String> = its.map(|o| &o.name).collect();
        if !its.is_empty() {
            let about = format!("tools of the server \"{server}\"");
            groups.push(json!({ "id": format!("server {server}"), "about": about, "tools": its }));
        }
    }
    let out: Vec<Value> = all
        .into_iter()
        .map(|offer| {
            let group = match offer.category {
                Category::Mcp => Some(format!("server {}", offer.source)),
                _ => words.kits.kits.iter().find(|k| k.tools.contains(&offer.name)).map(|k| k.id.clone()),
            };
            let (times, good) = counts.get(&offer.name).copied().unwrap_or_default();
            // A tool that cannot work yet says what it is missing.
            let missing = if offer.name == "web_search" && !app.desk.toolbox.searches.ready() {
                Some("Needs a free key from Tavily, or the address of a SearXNG server (Settings > Tools).")
            } else if offer.category == Category::Browser && browser.is_none() {
                Some(tools::browser::NONE)
            } else if offer.name == tools::admin::NAME {
                match app.desk.admin.view().here {
                    "ask" => None,
                    "always" => Some(
                        "Not needed: the app was started as administrator, so everything it runs has these rights.",
                    ),
                    _ => Some("Only on Windows."),
                }
            } else {
                None
            };
            let mut v = json!(offer);
            v["on"] = json!(!settings.tools.off.contains(&offer.name));
            v["group"] = json!(group);
            v["used"] = json!(times);
            v["succeeded"] = json!(good);
            v["missing"] = json!(missing);
            v
        })
        .collect();
    let browser = browser.map(|b| tools::browser::title(&b));
    Ok(Json(json!({ "tools": out, "groups": groups, "titles": titles, "browser": browser })))
}

/// What the web is searched with, and what is left of the free searches.
async fn search(State(app): Here) -> Answer<Json<Value>> {
    Ok(Json(app.desk.toolbox.searches.state()?))
}

async fn check_search(State(app): Here) -> Answer<Json<Value>> {
    app.desk.toolbox.searches.check(true).await.map_err(Oops::bad)?;
    search(State(app)).await
}

#[derive(Deserialize)]
struct SearchKey {
    key: String,
}

async fn add_search_key(State(app): Here, Input(k): Input<SearchKey>) -> Answer<Json<Value>> {
    app.desk.toolbox.searches.connect(&k.key).await.map_err(Oops::bad)?;
    search(State(app)).await
}

async fn remove_search_key(State(app): Here) -> Answer<StatusCode> {
    app.desk.toolbox.searches.disconnect()?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Switch {
    on: bool,
}

async fn switch(State(app): Here, Path(name): Path<String>, Input(s): Input<Switch>) -> Answer<StatusCode> {
    app.desk.settings.change(|all| {
        all.tools.off.retain(|t| *t != name);
        if !s.on {
            all.tools.off.push(name);
        }
    })?;
    app.desk.hub.changed("settings");
    app.desk.hub.changed("tools");
    Ok(StatusCode::NO_CONTENT)
}

async fn rules(State(app): Here) -> Answer<Json<Value>> {
    Ok(Json(json!(app.desk.approvals.all_rules()?)))
}

#[derive(Deserialize)]
struct NewRule {
    tool: String,
    #[serde(default)]
    subject: Option<String>,
    say: Say,
    #[serde(default)]
    project_id: Option<String>,
}

async fn add_rule(State(app): Here, Input(r): Input<NewRule>) -> Answer<StatusCode> {
    let given = |t: Option<String>| t.filter(|t| !t.trim().is_empty());
    let rule = tools::permission::Rule { tool: r.tool, subject: given(r.subject), say: r.say };
    app.desk.approvals.add_rule(&rule, given(r.project_id).as_deref(), None, None)?;
    app.desk.hub.changed("permissions");
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_rule(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.approvals.remove_rule(&id)?;
    app.desk.hub.changed("permissions");
    Ok(StatusCode::NO_CONTENT)
}

async fn pending(State(app): Here) -> Answer<Json<Value>> {
    Ok(Json(json!(app.desk.approvals.pending()?)))
}

async fn one(State(app): Here, Path(id): Path<String>) -> Answer<Json<Value>> {
    Ok(Json(json!(app.desk.approvals.get(&id)?)))
}

async fn resolve(State(app): Here, Path(id): Path<String>, Input(v): Input<Verdict>) -> Answer<StatusCode> {
    app.desk.approvals.resolve(&id, v)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Chat {
    conversation_id: String,
}

/// Administrator rights for one conversation. It comes back when the user has answered Windows.
async fn rights_on(State(app): Here, Input(c): Input<Chat>) -> Answer<StatusCode> {
    if app.desk.chats.get(&c.conversation_id)?.project_id.is_none() {
        return Err(Oops::bad("Agents only run programs in a project. Choose one for this chat first."));
    }
    let admin = app.desk.admin.clone();
    // On its own: the answer to Windows counts, also when the page has been closed in the meantime.
    let work = tokio::spawn(async move { admin.begin(&c.conversation_id).await.map(drop) });
    let no = |why: String| Oops::new(StatusCode::CONFLICT, "refused", why);
    work.await.map_err(|e| no(e.to_string()))?.map_err(|f| no(f.message))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn rights_off(State(app): Here, Path(conversation): Path<String>) -> StatusCode {
    app.desk.admin.end(&conversation, "the user switched them off");
    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
struct Look {
    id: Option<String>,
}

/// Programs that agents left running in the background.
async fn processes(State(app): Here, Words(q): Words<Look>) -> Json<Value> {
    let all = &app.desk.toolbox.processes;
    match q.id {
        Some(id) => Json(json!(all.look(&id, 64 * 1024))),
        None => Json(json!(all.list())),
    }
}

async fn stop_process(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.desk.toolbox.processes.stop(&id).await;
    app.desk.hub.changed("processes");
    Ok(StatusCode::NO_CONTENT)
}
