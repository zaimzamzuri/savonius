//! The app as a tool server for the user's other programs, such as Claude Code: they hand in jobs, follow them and read the
//! answers. How the protocol goes stands in the crate `mcp`. Here is who may ask, and what the four tools do.
//!
//! A job is a run like any other, and the user sees it in the app. Nobody sits in front of it, so whatever would have to
//! be asked is refused. It works only in the projects of its key, and it never costs anything.

use crate::app::App;
use crate::keys::{Format, Key, Scopes};
use crate::v1;
use axum::body::{Body, HttpBody, to_bytes};
use axum::extract::State;
use axum::http::header::{HOST, ORIGIN, RETRY_AFTER};
use axum::http::{HeaderMap, HeaderName, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, post};
use axum::{Json, Router};
use domain::brand::{VERSION, brand};
use domain::chat::Role;
use domain::clock::{MINUTE, SECOND, local_moment};
use domain::event::RunEvent;
use domain::task::{Mode, RunStatus, TaskStatus};
use engine::card::{PLAN, State as Step, plan_in};
use engine::hub::Listener;
use engine::projects::Project;
use engine::runs::{Ask, Options, Program, Run, RunFilter};
use mcp::serve::{self, Said, Shown};
use mcp::{Me, Tool};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::{Instant, timeout_at};
use tools::permission::PermissionMode;
use tools::short;

/// So large may a message be. A job is given in words.
const MOST: usize = 4 * 1024 * 1024;
/// Some programs give up on a call after a minute.
const LONGEST_WAIT: u64 = 50;
/// So many jobs of one key can be open. A program that hands in one after the other by mistake ends here.
const AT_ONCE: usize = 8;
const LISTED: usize = 20;
/// So many of the last steps are told while a job is at work.
const STEPS: usize = 5;
/// So many changed files are told by name.
const FILES: usize = 50;
/// The word for a job without a project.
const NONE: &str = "none";

struct Inside {
    app: Arc<App>,
    /// Other computers may call, under whatever name this one has in their network.
    network: bool,
}

/// What a tool has to say, or why it did not work, in words for the model that called it.
type Told = Result<String, String>;

pub fn routes(app: Arc<App>, network: bool) -> Router {
    Router::new()
        .route("/mcp", post(receive))
        // Where programs look for a page to sign in when a key is wrong. There is none.
        .route("/.well-known/{*rest}", any(async || StatusCode::NOT_FOUND))
        .with_state(Arc::new(Inside { app, network }))
}

/// Stops the jobs that this key could not hand in any more. None: the key is gone, and with it everybody who could ask
/// for the answers.
pub fn settle(app: &App, key: &str, scopes: Option<&Scopes>) -> store::Result<()> {
    let open = RunFilter { key: Some(key.into()), open: true, limit: Some(500), ..Default::default() };
    for run in app.runs.list(&open)? {
        let may =
            |s: &Scopes| s.format == Format::Mcp && run.project_id.as_ref().is_none_or(|p| s.projects.contains(p));
        if !scopes.is_some_and(may) {
            app.runs.stop(&run.id)?;
        }
    }
    Ok(())
}

async fn receive(State(inside): State<Arc<Inside>>, headers: HeaderMap, body: Body) -> Response {
    let key = match enter(&inside, &headers) {
        Ok(key) => Arc::new(key),
        Err(no) => return no,
    };
    // A message is read only when it is clear who sends it.
    let fits = body.size_hint().lower() <= MOST as u64;
    let Some(body) = (if fits { to_bytes(body, MOST).await.ok() } else { None }) else {
        let why = format!("A message may have up to {} MB.", MOST / 1024 / 1024);
        return refuse(StatusCode::PAYLOAD_TOO_LARGE, &why);
    };
    let app = &inside.app;
    let shown = match shown(app, &key) {
        Ok(shown) => shown,
        Err(e) => return refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    let run = |name: String, args: Value| {
        let (app, key) = (app.clone(), key.clone());
        async move {
            let told = match name.as_str() {
                "start_job" => start(&app, &key, &args),
                "check_job" => check(&app, &key, &args).await,
                "stop_job" => stop(&app, &key, &args),
                _ => list(&app, &key),
            };
            let failed = told.is_err();
            Said { text: told.unwrap_or_else(|why| why), failed }
        }
    };
    let answer = serve::answer(header, &body, &shown, run).await;
    let status = StatusCode::from_u16(answer.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    match answer.body {
        Some(body) => (status, Json(body)).into_response(),
        None => status.into_response(),
    }
}

fn refuse(status: StatusCode, why: &str) -> Response {
    (status, Json(serve::refusal(why))).into_response()
}

/// Who asks. Any page in the user's browser can call this address, so the names have to be right before the key counts.
fn enter(inside: &Inside, headers: &HeaderMap) -> Result<Key, Response> {
    let app = &inside.app;
    let text = |name: HeaderName| headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or("");
    let (host, from) = (text(HOST), text(ORIGIN));
    let page = from.split_once("://").map_or(from, |(_, name)| name);
    let ours = v1::is_here(host) || inside.network;
    if !ours || !(from.is_empty() || v1::is_here(page) || page == host) {
        return Err(refuse(StatusCode::FORBIDDEN, "This address answers only to programs on this computer."));
    }
    let key = app.keys.of(headers).map_err(|e| refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()))?;
    let make = "You make one for MCP in the app under Settings > Other programs.";
    let Some(key) = key else {
        let why = format!("Send a key as \"Authorization: Bearer …\". {make}");
        return Err(refuse(StatusCode::UNAUTHORIZED, &why));
    };
    if key.scopes.format != Format::Mcp {
        return Err(refuse(StatusCode::FORBIDDEN, &format!("This key is for asking models. {make}")));
    }
    if let Err(at) = app.keys.enter(&key.id, app.desk.settings.get().api.requests_per_minute) {
        let why = "This key has made too many requests in the last minute. The limit is in the app under Settings > Other programs.";
        let mut no = refuse(StatusCode::TOO_MANY_REQUESTS, why);
        no.headers_mut().insert(RETRY_AFTER, ((at - app.desk.clock.now()) / SECOND).max(1).into());
        return Err(no);
    }
    Ok(key)
}

// What there is ----------------------------------------------------------------------------------

/// The projects of a key, by the names programs use for them.
fn projects(app: &App, key: &Key) -> store::Result<Vec<(String, Project)>> {
    let mut out: Vec<(String, Project)> = vec![];
    for id in &key.scopes.projects {
        let project = match app.desk.projects.get(id) {
            Ok(project) => project,
            // The user has deleted it.
            Err(store::Error::Other(_)) => continue,
            Err(e) => return Err(e),
        };
        let (mut name, mut n) = (project.name.trim().to_string(), 1);
        while name == NONE || out.iter().any(|(known, _)| *known == name) {
            n += 1;
            name = format!("{} ({n})", project.name.trim());
        }
        out.push((name, project));
    }
    Ok(out)
}

fn changes(mode: PermissionMode) -> bool {
    matches!(mode, PermissionMode::WorkspaceWrite | PermissionMode::ApprovedAutomation)
}

/// What can be done in a project when nobody is there to say yes.
fn rights(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::ReadOnly => "it can look at the files and change nothing",
        PermissionMode::AskBeforeWrite => {
            "changes need a yes of the user, whom nobody can ask, so it only looks at the files, and what a team has written is kept for the user in the app"
        }
        PermissionMode::WorkspaceWrite => "it can change files, but hardly start programs",
        PermissionMode::ApprovedAutomation => "it can change files and run the project's own tests, checks and builds",
    }
}

/// The ways to work, and what whoever picks one has to know.
const WAYS: [(Mode, &str); 5] = [
    (Mode::Smart, "one agent, the usual way"),
    (Mode::Coding, "one agent for programming"),
    (Mode::DeepWork, "a team with a plan and a check at the end, for large jobs"),
    (Mode::Consensus, "several models answer the same question, and one works out what they agree on"),
    (Mode::Instant, "one quick answer without tools"),
];

fn shown(app: &App, key: &Key) -> store::Result<Shown> {
    let (desk, all) = (&app.desk, projects(app, key)?);
    let me = Me { name: brand().slug.clone(), title: brand().name.clone(), version: VERSION.into() };
    let days = desk.settings.get().data.keep_run_days;
    let kept = if days == 0 { String::new() } else { format!(" Jobs are kept for {days} days.") };
    let task = "What has to be done, with everything that somebody has to know for it. Whoever does it sees nothing of your conversation, and nobody can be asked on the way.";
    let after = "The id of an earlier job. This one goes on in the same conversation, so it knows what was said and done there.";
    let mut fields = json!({ "task": { "type": "string", "description": task } });
    if !all.is_empty() {
        let list: Vec<String> =
            all.iter().map(|(name, p)| format!("\"{name}\": {}", rights(p.permission_mode))).collect();
        let one = if all.len() == 1 { "Without this it works there, too. " } else { "" };
        let about =
            format!("Where it works. {}. {one}\"{NONE}\" is for a question that needs no files.", list.join(". "));
        let names: Vec<&str> = all.iter().map(|(name, _)| name.as_str()).chain([NONE]).collect();
        fields["project"] = json!({ "type": "string", "enum": names, "description": about });
    }
    let fixed = key.scopes.model.as_deref();
    if !fixed.is_some_and(|name| name.starts_with(v1::VIRTUAL)) {
        // Several opinions need several models.
        let ways: Vec<_> = WAYS.iter().filter(|(mode, _)| fixed.is_none() || *mode != Mode::Consensus).collect();
        let list: Vec<String> = ways.iter().map(|(mode, about)| format!("\"{}\": {about}", mode.as_str())).collect();
        let names: Vec<&str> = ways.iter().map(|(mode, _)| mode.as_str()).collect();
        fields["way"] =
            json!({ "type": "string", "enum": names, "description": format!("How it works. {}.", list.join(". ")) });
    }
    fields["after"] = json!({ "type": "string", "description": after });
    let object = |required: &[&str], fields: Value| json!({ "type": "object", "required": required, "additionalProperties": false, "properties": fields });
    let job = json!({ "type": "string", "description": "The id of the job." });
    let wait = format!(
        "Wait so long for the end of the job before you answer, at most {LONGEST_WAIT}. 45 is a good choice. Without it the answer comes at once."
    );
    let looks = |name: &str, title: &str, about: String, input: Value| Tool {
        name: name.into(),
        title: title.into(),
        description: about,
        input,
        read_only: true,
        idempotent: true,
        ..Default::default()
    };
    let about = if all.is_empty() {
        "Hands in a question. The answer comes from free models and has no files and no tools to go by, because this key is for no project."
    } else {
        "Hands in a job. Free models and the user's own do it on this computer, with tools of their own, in a project of the user."
    };
    let start = Tool {
        name: "start_job".into(),
        title: "Start a job".into(),
        description: format!(
            "{about} The id comes back at once, and check_job shows how far it is and what came of it."
        ),
        input: object(&["task"], fields),
        destructive: Some(all.iter().any(|(_, p)| changes(p.permission_mode))),
        ..Default::default()
    };
    let check = format!("How far a job is, and its answer when it is over. Ask again until it is.{kept}");
    let stop = Tool {
        name: "stop_job".into(),
        title: "Stop a job".into(),
        description: "Ends a job. What it has done so far stays.".into(),
        input: object(&["job"], json!({ "job": job })),
        destructive: Some(false),
        idempotent: true,
        ..Default::default()
    };
    let tools = vec![
        start,
        looks(
            "check_job",
            "Look at a job",
            check,
            object(
                &["job"],
                json!({ "job": job, "wait_seconds": { "type": "integer", "minimum": 0, "description": wait } }),
            ),
        ),
        stop,
        looks(
            "list_jobs",
            "List the jobs",
            format!("Your newest {LISTED} jobs, also those that are over."),
            object(&[], json!({})),
        ),
    ];
    let instructions = desk.words().texts.fill("job_server", &[("app", &brand().name)]);
    Ok(Shown { me, instructions, tools })
}

// What they do -----------------------------------------------------------------------------------

fn words(e: store::Error) -> String {
    e.to_string()
}

fn is_of(run: &Run, key: &Key) -> bool {
    run.options.program.as_ref().is_some_and(|p| p.key == key.id)
}

/// A job that this key has handed in. Of others nobody here hears anything, not even that they are there.
fn mine(app: &App, key: &Key, args: &Value, field: &str) -> Result<Run, String> {
    let id = args[field].as_str().unwrap_or("").trim();
    match app.runs.get(id) {
        Ok(run) if is_of(&run, key) => Ok(run),
        Ok(_) | Err(store::Error::Other(_)) => {
            Err(format!("There is no job \"{id}\" of yours. list_jobs shows those there are."))
        }
        Err(e) => Err(words(e)),
    }
}

/// Where a new job works. None: nowhere, it only answers.
fn whereto(all: &[(String, Project)], asked: Option<&str>, before: Option<&Run>) -> Result<Option<String>, String> {
    let named = asked.map(|name| all.iter().find(|(n, _)| n == name).map(|(_, p)| p.id.clone()));
    match (before, named) {
        (Some(run), named) => {
            if named.is_some_and(|id| id != run.project_id) {
                return Err(
                    "A job that goes on with an earlier one works where that one did. Leave out \"project\".".into()
                );
            }
            if run.project_id.as_ref().is_some_and(|id| !all.iter().any(|(_, p)| p.id == *id)) {
                return Err("The user does not let you work in the project of that job any more.".into());
            }
            Ok(run.project_id.clone())
        }
        (None, Some(id)) => Ok(id),
        (None, None) if all.len() > 1 => {
            let names: Vec<String> = all.iter().map(|(name, _)| format!("\"{name}\"")).collect();
            Err(format!(
                "Say in \"project\" where: {}, or \"{NONE}\" for a question that needs no files.",
                names.join(", ")
            ))
        }
        (None, None) => Ok(all.first().map(|(_, p)| p.id.clone())),
    }
}

/// The conversation of an earlier job, if nobody else has said anything there since.
fn same_place(app: &App, key: &Key, before: &Run) -> Result<String, String> {
    if before.status.is_active() {
        return Err("That job is still at work. Wait for it with check_job, or end it with stop_job.".into());
    }
    let id = before.conversation_id.clone().ok_or("The conversation of that job was deleted.")?;
    let newest = app.desk.chats.messages(&id, None, 1).map_err(words)?.pop();
    let by = newest.and_then(|m| m.run_id).map(|run| app.runs.get(&run)).transpose().map_err(words)?;
    if !by.is_some_and(|run| is_of(&run, key)) {
        return Err("The user has gone on with this conversation in the app. Start a new job without \"after\", and say in it what one has to know.".into());
    }
    Ok(id)
}

fn start(app: &Arc<App>, key: &Key, args: &Value) -> Told {
    let task = args["task"].as_str().unwrap_or("").trim();
    if task.is_empty() {
        return Err("Say in \"task\" what has to be done.".into());
    }
    let all = projects(app, key).map_err(words)?;
    let before = args["after"].is_string().then(|| mine(app, key, args, "after")).transpose()?;
    let project = whereto(&all, args["project"].as_str(), before.as_ref())?;
    let asked = args["way"].as_str().and_then(|way| way.parse::<Mode>().ok()).unwrap_or_default();
    let (mode, only) = match &key.scopes.model {
        None => (asked, vec![]),
        Some(name) => match v1::chosen(app, name)? {
            (Some(mode), _) => (mode, vec![]),
            (None, only) => (asked, only),
        },
    };
    let open = RunFilter { key: Some(key.id.clone()), open: true, limit: Some(AT_ONCE), ..Default::default() };
    if app.runs.list(&open).map_err(words)?.len() >= AT_ONCE {
        return Err(format!(
            "{AT_ONCE} of your jobs are still open, and more are not allowed at once. Wait for one with check_job, or end one with stop_job."
        ));
    }
    let conversation = match &before {
        Some(run) => same_place(app, key, run)?,
        None => v1::place(app, key, mode, project.clone(), task).map_err(words)?,
    };
    let program = Some(Program { key: key.id.clone(), name: key.name.clone() });
    let options = Options { alone: true, no_tools: project.is_none(), program, only, ..Default::default() };
    let ask =
        Ask { conversation_id: Some(conversation), text: task.into(), mode: Some(mode), options, ..Default::default() };
    let run = app.runs.ask(&ask).map_err(words)?;
    let there = all.iter().find(|(_, p)| Some(&p.id) == project.as_ref());
    let there = there.map_or(String::new(), |(name, _)| format!(" in \"{name}\""));
    Ok(format!(
        "The job {} has begun{there}. It goes on also when nobody waits for it. Look for its answer with check_job, \"job\": \"{0}\", \"wait_seconds\": 45.",
        run.id
    ))
}

/// Whether something will come of it without anybody doing anything: now, or when there is free allowance again.
fn goes_on(app: &App, run: &Run) -> bool {
    run.status.is_active() || (run.status == RunStatus::WaitingForQuota && app.desk.settings.get().agents.go_on)
}

async fn check(app: &Arc<App>, key: &Key, args: &Value) -> Told {
    let wait = args["wait_seconds"].as_u64().unwrap_or(0).min(LONGEST_WAIT);
    let until = Instant::now() + Duration::from_secs(wait);
    // Listening starts first, so that its end is not missed.
    let mut hub = Listener::new(&app.desk.hub);
    loop {
        let run = mine(app, key, args, "job")?;
        if !goes_on(app, &run) || Instant::now() >= until {
            return report(app, key, &run).map_err(words);
        }
        // Its state is read again when something has happened to it.
        while let Ok(item) = timeout_at(until, hub.next()).await {
            use RunEvent::{RunCancelled, RunChanged, RunCompleted};
            let news = matches!(item.envelope.event, RunChanged { .. } | RunCompleted { .. } | RunCancelled {});
            if news && item.envelope.run_id == run.id {
                break;
            }
        }
    }
}

fn stop(app: &Arc<App>, key: &Key, args: &Value) -> Told {
    let run = mine(app, key, args, "job")?;
    if run.status.is_final() {
        return Ok(format!("The job {} is over already. check_job shows what came of it.", run.id));
    }
    app.runs.stop(&run.id).map_err(words)?;
    Ok(format!("The job {} ends now.", run.id))
}

fn list(app: &Arc<App>, key: &Key) -> Told {
    let filter = RunFilter { key: Some(key.id.clone()), limit: Some(LISTED), ..Default::default() };
    let runs = app.runs.list(&filter).map_err(words)?;
    if runs.is_empty() {
        return Ok("You have handed in no job yet.".into());
    }
    let lines: Vec<String> =
        runs.iter().map(|run| format!("- {}: {}. {}", run.id, state(app, run), short(&run.objective, 120))).collect();
    Ok(lines.join("\n"))
}

// In words ---------------------------------------------------------------------------------------

/// "3 minutes", in the largest unit that fits.
fn long(ms: i64) -> String {
    let (n, unit) = match ms {
        ms if ms < MINUTE => ((ms / SECOND).max(1), "second"),
        ms if ms < 120 * MINUTE => (ms / MINUTE, "minute"),
        ms => (ms / (60 * MINUTE), "hour"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

fn state(app: &App, run: &Run) -> String {
    let now = app.desk.clock.now();
    let since = run.started_at.unwrap_or(run.created_at);
    let took = long(run.completed_at.unwrap_or(now) - since);
    match run.status {
        RunStatus::Completed => format!("done, after {took}"),
        RunStatus::PartiallyCompleted => format!("done in part, after {took}"),
        RunStatus::Failed => format!("failed, after {took}"),
        RunStatus::Cancelled => "stopped".into(),
        RunStatus::Paused => "paused by the user".into(),
        RunStatus::Interrupted => "broken off, because the app was closed".into(),
        RunStatus::WaitingForQuota => {
            let when = run.options.resume_at.map_or(String::new(), |at| format!(", {}", local_moment(at, now)));
            format!("waits until free allowance is back{when}")
        }
        _ => format!("at work for {took}"),
    }
}

/// Everything that whoever has handed it in wants to know.
fn report(app: &App, key: &Key, run: &Run) -> store::Result<String> {
    let desk = &app.desk;
    let all = projects(app, key)?;
    let there = all.iter().find(|(_, p)| Some(&p.id) == run.project_id.as_ref());
    let there = there.map_or(String::new(), |(name, _)| format!(" in \"{name}\""));
    let mut out = vec![format!("The job {}{there}: {}.", run.id, state(app, run))];
    let all = match &run.conversation_id {
        Some(id) => desk.chats.messages(id, None, 200)?,
        None => vec![],
    };
    let own: Vec<_> = all.iter().filter(|m| m.run_id.as_ref() == Some(&run.id)).collect();
    if !run.status.is_final() {
        let plan = match run.mode {
            Mode::DeepWork => tasks(app, run)?,
            _ => plan_in(&own.iter().map(|m| m.message.clone()).collect::<Vec<_>>())
                .iter()
                .map(|s| format!("[{}] {}", mark(s.state), s.text))
                .collect(),
        };
        if !plan.is_empty() {
            out.push(format!("The plan:\n{}", plan.join("\n")));
        }
        let steps = steps(&desk.toolbox.executions(&run.id)?);
        if !steps.is_empty() {
            out.push(format!("The last steps:\n{}", steps.join("\n")));
        }
        let next = match goes_on(app, run) {
            true if run.status.is_active() => "Ask again until it is over.",
            true => "It goes on by itself then, as long as the app is open. Nothing is gained by asking before.",
            false => {
                "The user can let it go on in the app. Or start a new job with \"after\", which knows what was done so far."
            }
        };
        out.push(next.into());
        return Ok(out.join("\n\n"));
    }
    let result = &run.result;
    out.extend(run.error.clone());
    out.extend(result["note"].as_str().map(str::to_string));
    // A team works in a copy. What is not in the project has changed nothing there.
    let applied = result["applied"].as_bool() != Some(false);
    let mut changed: Vec<String> = match result["changed"].as_array() {
        Some(list) => list.iter().filter_map(|c| c["path"].as_str()).map(str::to_string).collect(),
        None if run.mode == Mode::DeepWork => vec![],
        None => desk.toolbox.changed_files(&run.id, None)?,
    };
    if !changed.is_empty() {
        let more = changed.len().saturating_sub(FILES);
        changed.truncate(FILES);
        changed.extend((more > 0).then(|| format!("and {more} more")));
        let list = changed.join("\n");
        out.push(match applied {
            true => format!("Changed files:\n{list}"),
            false => format!("Changed in a copy, but not in the project, because that needs a yes of the user. They find it in the app, as the file changes.patch of this job:\n{list}"),
        });
    }
    match result["tests"].as_bool() {
        Some(true) => out.push("The tests of the project passed.".into()),
        Some(false) => out.push("The tests of the project failed.".into()),
        None => {}
    }
    let said = own.iter().filter(|m| m.message.role == Role::Assistant).copied().collect();
    let (answer, _) = v1::last_words(said);
    if !answer.is_empty() {
        out.push(format!("The answer:\n{answer}"));
    }
    Ok(out.join("\n\n"))
}

fn mark(state: Step) -> &'static str {
    match state {
        Step::Done => "x",
        Step::Doing => ">",
        Step::Todo => " ",
    }
}

/// The parts of a team's work.
fn tasks(app: &App, run: &Run) -> store::Result<Vec<String>> {
    let all = app.runs.tasks.of_run(&run.id)?;
    let line = |t: &engine::tasks::Task| {
        let mark = match t.status {
            TaskStatus::Completed | TaskStatus::PartiallyCompleted => "x",
            TaskStatus::Failed | TaskStatus::Cancelled => "failed",
            s if s.is_active() => ">",
            _ => " ",
        };
        format!("[{mark}] {}", t.title)
    };
    Ok(all.iter().filter(|t| t.parent_task_id.is_none()).map(line).collect())
}

fn steps(all: &[Value]) -> Vec<String> {
    let line = |e: &Value| {
        let what = e["result"]["what"].as_str().or(e["result"]["summary"].as_str()).map(|what| short(what, 200));
        let what = what.unwrap_or_else(|| e["tool"].as_str().unwrap_or("").replace('_', " "));
        match e["error"].as_str() {
            Some(why) => format!("- {what}: {}", short(why, 200)),
            None if e["status"] == "RUNNING" => format!("- {what}: at work"),
            None => format!("- {what}"),
        }
    };
    // The plan is told already.
    let all: Vec<&Value> = all.iter().filter(|e| e["tool"] != PLAN).collect();
    all[all.len().saturating_sub(STEPS)..].iter().map(|e| line(e)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_steps_are_told_in_few_words() {
        for (ms, words) in [
            (0, "1 second"),
            (59_999, "59 seconds"),
            (60_000, "1 minute"),
            (119 * MINUTE, "119 minutes"),
            (120 * MINUTE, "2 hours"),
        ] {
            assert_eq!(long(ms), words);
        }
        let step = |tool: &str, status: &str, result: Value, error: Value| json!({ "tool": tool, "status": status, "result": result, "error": error });
        let mut all: Vec<Value> = (0..4)
            .map(|i| step("read_file", "SUCCEEDED", json!({ "what": format!("Read {i}") }), Value::Null))
            .collect();
        all.push(step(PLAN, "SUCCEEDED", json!({ "what": "Changed the plan" }), Value::Null));
        all.push(step("search_files", "FAILED", json!({ "what": "Search for tea" }), "Nothing \nthere".into()));
        all.push(step("web_search", "SUCCEEDED", json!({ "summary": "9 pages" }), Value::Null));
        all.push(step("run_tests", "RUNNING", Value::Null, Value::Null));
        let told = steps(&all);
        assert_eq!(
            told,
            ["- Read 2", "- Read 3", "- Search for tea: Nothing there", "- 9 pages", "- run tests: at work"]
        );
    }
}
