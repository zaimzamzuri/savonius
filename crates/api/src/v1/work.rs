//! Work of the app itself for another program: a team, several opinions, one agent with tools, or a question that the user
//! takes to a website. It is a run like any other, and can be seen in the app.

use super::reply::{Done, Reply};
use super::{No, Read, VIRTUAL, responses};
use crate::answers::{End, Kept};
use crate::app::App;
use crate::events::Lines;
use crate::keys::Key;
use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use domain::chat::{ChatRequest, Finish, Message, Part, Role};
use domain::event::RunEvent;
use domain::task::{AnswerStatus, Mode, RunStatus};
use engine::chats::{ConversationInput, Origin, Stored, title_of};
use engine::hub::{Item, Listener};
use engine::runs::{Ask, Options, Run};
use engine::shelf::Owner;
use engine::websites::{SIGN, Website};
use serde_json::{Value, json};
use std::ops::Range;
use std::sync::Mutex;
use std::time::Duration;

pub struct Work {
    pub mode: Mode,
    /// Only the user can take it there.
    pub site: Option<&'static Website>,
    /// With the whole conversation.
    pub request: ChatRequest,
    /// The answer before this question, and which messages of the conversation lead up to it.
    pub after: Option<(Kept, Range<usize>)>,
}

/// Two programs may go on from the same answer at the same time. Only one of them goes on in the same conversation.
static BEGINNING: Mutex<()> = Mutex::new(());

impl Work {
    /// What only a single model could do. `question` and `form`: how the format calls the fields.
    pub fn check(&self, question: &str, form: &str) -> Read<()> {
        let mode = self.mode.as_str();
        let new = self.after.as_ref().map_or(0, |(_, told)| told.end);
        if !self.request.messages[new..].iter().any(|m| m.role == Role::User) {
            return Err(No::wrong("There is no question from the user.").at(question));
        }
        if !self.request.tools.is_empty() {
            let why = match self.site {
                Some(site) => {
                    format!(
                        "You take the question to {} yourself, and nobody there can use the tools of a program.",
                        site.name
                    )
                }
                None => format!(
                    "\"{VIRTUAL}{mode}\" does the work itself and cannot hand calls of your own tools back. Use \"{VIRTUAL}smart\" or \"{VIRTUAL}coding\" for that."
                ),
            };
            return Err(No::unsupported("tools", why));
        }
        if self.request.response_format.is_some() {
            let who = self.site.map_or_else(|| format!("\"{VIRTUAL}{mode}\""), |site| site.name.clone());
            let why = format!("{who} answers in words, and nobody can promise JSON. Use a single model for that.");
            return Err(No::unsupported(form, why));
        }
        Ok(())
    }
}

/// The conversation in the app that can go on from this answer, because nothing was said there since.
fn goes_on(app: &App, key: &Key, last: &Kept, site: Option<&Website>) -> Option<String> {
    let (id, message) = (last.conversation_id.as_ref()?, last.message_id.as_ref()?);
    let there = app.desk.chats.get(id).ok()?;
    let newest = app.desk.chats.messages(id, None, 1).ok()?.pop()?;
    (newest.id == *message && there.project_id == project(key, site)).then(|| id.clone())
}

/// Nothing of a project goes to a website because a program asks for it.
fn project(key: &Key, site: Option<&Website>) -> Option<String> {
    key.scopes.project_id.clone().filter(|_| site.is_none())
}

/// A new conversation for what a program has asked for, out of the way of the user's own ones.
pub fn place(app: &App, key: &Key, mode: Mode, project_id: Option<String>, text: &str) -> store::Result<String> {
    let input = ConversationInput {
        title: Some(format!("{}: {}", key.name, title_of(text))),
        mode: Some(mode),
        project_id,
        archived: Some(true),
        ..Default::default()
    };
    let id = app.desk.chats.create(&input)?.id;
    app.desk.chats.change(&id, &input)?;
    Ok(id)
}

fn begin(app: &App, key: &Key, work: &Work) -> Read<Run> {
    let _one = BEGINNING.lock().unwrap_or_else(|e| e.into_inner());
    let (desk, all) = (&app.desk, &work.request.messages);
    let at = all.iter().rposition(|m| m.role == Role::User).unwrap_or_default();
    let same = work.after.as_ref().and_then(|(last, told)| Some((goes_on(app, key, last, work.site)?, told.clone())));
    // What stands there already is not said twice.
    let told = same.as_ref().map_or(0..0, |(_, told)| told.clone());
    let id = match same {
        Some((id, _)) => id,
        None => place(app, key, work.mode, project(key, work.site), &all[at].text())?,
    };
    let mut rules = String::new();
    for (_, m) in all[..at].iter().enumerate().filter(|(i, _)| !told.contains(i)) {
        match m.role {
            Role::System => rules.push_str(&format!("{}\n", m.text())),
            Role::User | Role::Assistant if !m.text().is_empty() => {
                desk.chats.add(&id, &Message { tool_calls: vec![], ..m.clone() }, &Origin::default())?;
            }
            _ => {}
        }
    }
    let mut files = Vec::new();
    for p in &all[at].parts {
        let (name, mime, data) = match p {
            Part::Text { .. } => continue,
            Part::Image { mime, data } => ("picture", mime, data),
            Part::Audio { mime, data } => ("recording", mime, data),
            Part::File { name, mime, data } => (name.as_str(), mime, data),
        };
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).unwrap_or_default();
        files.push(desk.shelf.add(&Owner::default(), name, mime, &bytes)?.id);
    }
    let mut text = all[at].text();
    if !rules.trim().is_empty() {
        text = format!("{text}\n\nKeep to this:\n{}", rules.trim());
    }
    let run = app.runs.ask(&Ask {
        conversation_id: Some(id),
        text,
        files,
        mode: Some(work.mode),
        options: Options {
            alone: true,
            // A key without a project is for answers.
            no_tools: key.scopes.project_id.is_none() || work.site.is_some(),
            route_id: work.site.map(|site| format!("{SIGN}{}", site.id)),
            effort: work.request.reasoning_effort.clone(),
            ..Default::default()
        },
        ..Default::default()
    })?;
    Ok(run)
}

fn deleted() -> No {
    No::new(StatusCode::SERVICE_UNAVAILABLE, "run_failed", "The work for it was deleted in the app.")
}

/// Begins the work, if an earlier request has not done that already.
fn begin_once(app: &App, work: &Work, reply: &Reply) -> Read<Run> {
    let once = reply.once.as_deref();
    if let Some(id) = once.and_then(|o| o.run.as_ref()) {
        return app.runs.get(id).map_err(|e| if matches!(e, store::Error::Other(_)) { deleted() } else { e.into() });
    }
    let run = begin(app, &reply.key, work)?;
    if let Some(once) = once
        && let Err(e) = app.answers.note_run(&once.mark, &run.id)
    {
        // When the same request comes again, it would be done twice.
        let _ = app.runs.stop(&run.id);
        return Err(e.into());
    }
    Ok(run)
}

/// Where an answer comes from, or will come from.
fn routing(run: &Run) -> Value {
    // The user may have let a model answer what was meant for a website.
    let chosen = run.options.route_id.as_deref().and_then(|r| r.strip_prefix(SIGN));
    let site = if run.status.is_final() { run.result["by_hand"].as_str() } else { chosen };
    let mut out = json!({ "run_id": run.id, "status": run.status });
    if let Some(site) = site {
        (out["by_hand"], out["website"]) = (true.into(), site.into());
    }
    out
}

/// What came out of a run that has stopped.
fn outcome(app: &App, run: &Run) -> Read<Done> {
    let failed = |why: String| Err(No::new(StatusCode::SERVICE_UNAVAILABLE, "run_failed", why));
    let finish = match run.status {
        // Where words are missing, a note says why. The report of a team is whole, also when work is left.
        RunStatus::PartiallyCompleted if run.result["note"].is_string() => Finish::Length,
        RunStatus::Completed | RunStatus::PartiallyCompleted => Finish::Stop,
        RunStatus::Cancelled => {
            return Err(No::new(StatusCode::CONFLICT, "cancelled", "The work was stopped in the app."));
        }
        RunStatus::WaitingForQuota => {
            return failed("The free allowances are used up. The work goes on in the app when they are back.".into());
        }
        RunStatus::Interrupted => {
            return failed("The app was closed while it was at work. The work can go on in the app.".into());
        }
        _ => return failed(run.error.clone().unwrap_or_else(|| "The work ended without an answer.".into())),
    };
    let all = app.desk.chats.messages(run.conversation_id.as_deref().unwrap_or_default(), None, 200)?;
    let mine = |m: &&Stored| m.run_id.as_ref() == Some(&run.id);
    let (text, who) = last_words(all.iter().filter(mine).filter(|m| m.message.role == Role::Assistant).collect());
    let mut routing = routing(run);
    (routing["result"], routing["answered_by"]) = (run.result.clone(), json!(who));
    // A run asks many models. What they used together is on the Usage page and not said here.
    let end = End { finish: Some(finish), routing, ..Default::default() };
    Ok(Done { message: Message::assistant(text), end, message_id: all.last().filter(mine).map(|m| m.id.clone()) })
}

/// The answer as it was written into the conversation, and who wrote it. A model that was asked to go on may have written
/// two in a row.
pub fn last_words(all: Vec<&Stored>) -> (String, Option<&str>) {
    let end = all.iter().rposition(|m| !m.message.text().is_empty()).map_or(0, |i| i + 1);
    let start = all[..end.max(1) - 1].iter().rposition(|m| !m.message.tool_calls.is_empty()).map_or(0, |i| i + 1);
    let words: Vec<String> = all[start..end].iter().map(|m| m.message.text()).filter(|t| !t.is_empty()).collect();
    (words.join("\n\n"), all[..end].last().and_then(|m| m.route_label.as_deref()))
}

/// What a program that reads along has not got yet.
#[derive(Default)]
struct Waiting {
    /// The work was begun by an earlier request, so the beginning was not heard. The whole text comes at the end then.
    late: bool,
    out: String,
    /// Something was said before this step. It gets a paragraph of its own then.
    said: bool,
    gap: bool,
}

impl Waiting {
    /// Only what the run itself says counts, and not its helpers.
    fn hear(&mut self, item: &Item, reply: &mut Reply) {
        if self.late
            || item.envelope.run_id != reply.head.row.run_id.as_deref().unwrap_or_default()
            || item.envelope.task_id.is_some()
        {
            return;
        }
        match &item.envelope.event {
            RunEvent::MessageStarted { .. } => self.gap = self.said,
            RunEvent::TextDelta { text } if reply.stream && !text.is_empty() => {
                let gap = if std::mem::take(&mut self.gap) { "\n\n" } else { "" };
                self.out.push_str(&reply.text(&format!("{gap}{text}")));
                self.said = true;
            }
            _ => {}
        }
    }
}

/// What came of a run, if it has stopped.
fn over(app: &App, id: &str) -> Option<Read<Done>> {
    // Asked before the state, because a run leaves this list only after its last state is written.
    let at_work = app.runs.at_work_ids().iter().any(|at| at == id);
    match app.runs.get(id) {
        Ok(run) => {
            let stands =
                run.status.is_final() || matches!(run.status, RunStatus::WaitingForQuota | RunStatus::Interrupted);
            (stands && !at_work).then(|| outcome(app, &run))
        }
        Err(store::Error::Other(_)) => Some(Err(deleted())),
        Err(e) => Some(Err(e.into())),
    }
}

/// Whoever asked waits for the end, or reads along.
pub async fn run(work: Work, mut reply: Reply) -> Read<Response> {
    let app = reply.app.clone();
    // Listening starts first, so that nothing the run does is missed.
    let mut hub = Listener::new(&app.desk.hub);
    let run = begin_once(&app, &work, &reply)?;
    let row = &mut reply.head.row;
    (row.run_id, row.conversation_id) = (Some(run.id.clone()), run.conversation_id.clone());
    let (lines, response) = Lines::new();
    let (tell, told) = tokio::sync::oneshot::channel::<Read<Response>>();
    let stream = reply.stream;
    tokio::spawn(async move {
        let mut tell = Some(tell);
        let late = reply.once.as_ref().is_some_and(|o| o.run.is_some());
        let mut waiting = Waiting { late, ..Default::default() };
        if stream {
            waiting.out.push_str(&reply.begin());
        }
        // Work that was begun earlier may be over already, and then nothing more is heard of it.
        let mut look = true;
        let result = loop {
            if std::mem::take(&mut look)
                && let Some(result) = over(&app, &run.id)
            {
                break result;
            }
            let gone = async {
                match &mut tell {
                    _ if stream => lines.closed().await,
                    Some(t) => t.closed().await,
                    None => std::future::pending().await,
                }
            };
            let heard = tokio::select! {
                _ = gone => {
                    // Whoever asked has gone, and nobody else waits for it. What was done by then can be seen in the app.
                    let _ = app.runs.stop(&run.id);
                    return;
                }
                _ = lines.flush(&mut waiting.out), if !waiting.out.is_empty() => continue,
                heard = tokio::time::timeout(Duration::from_secs(10), hub.next()) => heard,
            };
            look = match heard {
                Ok(item) => {
                    waiting.hear(&item, &mut reply);
                    use RunEvent::{TextDelta, Thinking, ToolArgumentDelta};
                    !matches!(item.envelope.event, TextDelta { .. } | Thinking { .. } | ToolArgumentDelta { .. })
                }
                Err(_) => {
                    if stream {
                        waiting.out.push_str(&reply.alive());
                    }
                    true
                }
            };
        };
        // It has said everything by now, but not all of it may have been heard.
        while let Some(item) = hub.ready() {
            waiting.hear(&item, &mut reply);
        }
        if stream {
            let last = match result {
                Ok(_) if hub.lost && !waiting.late => reply.error(&No::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "run_failed",
                    "This computer was too busy, so a part of the answer is missing here. All of it is in the app.",
                )),
                Ok(done) => reply.end(done),
                Err(no) => reply.error(&no),
            };
            lines.send(waiting.out + &last).await;
        } else if let Some(tell) = tell {
            let _ = tell.send(result.map(|done| reply.whole(done)));
        }
    });
    if stream {
        return Ok(response);
    }
    told.await.unwrap_or_else(|_| Err(No::broken("The run ended without an answer.")))
}

/// Nobody waits. The program looks again later, and what is asked for by hand waits for the user until then.
pub fn later(work: Work, mut reply: Reply) -> Read<Response> {
    let app = reply.app.clone();
    let run = begin_once(&app, &work, &reply)?;
    let row = &mut reply.head.row;
    (row.run_id, row.conversation_id, row.background) = (Some(run.id.clone()), run.conversation_id, true);
    if let Err(e) = app.answers.begin(&reply.key, row, reply.once.as_ref().map(|o| &o.mark)) {
        // Nobody could ever ask for it.
        let _ = app.runs.stop(&run.id);
        return Err(e.into());
    }
    let now = settle(&app, row.clone())?;
    Ok(Json(responses::object(&now)).into_response())
}

/// How far the work behind an answer has got. What is over is written down.
pub fn settle(app: &App, mut row: Kept) -> store::Result<Kept> {
    if !row.background || row.status != AnswerStatus::InProgress {
        return Ok(row);
    }
    let id = row.run_id.clone().unwrap_or_default();
    // Asked before the state, because a run leaves this list only after its last state is written.
    let at_work = app.runs.at_work_ids().contains(&id);
    let run = match app.runs.get(&id) {
        Ok(run) => Some(run),
        Err(store::Error::Other(_)) => None,
        Err(e) => return Err(e),
    };
    let now = app.desk.clock.now();
    match run {
        Some(run) if at_work || !(run.status.is_final() || run.status == RunStatus::Interrupted) => {
            row.end.routing = routing(&run);
            let waits = app.desk.errands.open_of(&id)?.map(|e| e.expires_at).or(run.options.resume_at);
            if let Some(until) = waits {
                row.end.routing["waits_until"] = (until / 1_000).into();
            }
            return Ok(row);
        }
        Some(run) => match outcome(app, &run) {
            Ok(done) => row.complete(done.message, done.end, done.message_id, now),
            Err(no) if no.code == "cancelled" => row.cancel(now),
            Err(no) => row.fail(End { routing: routing(&run), ..End::failed(no.code, no.message) }, now),
        },
        None => {
            let no = deleted();
            row.fail(End::failed(no.code, no.message), now);
        }
    }
    app.answers.end(&row, None)?;
    // Somebody else may have been faster, or has deleted it.
    Ok(app.answers.read(&row.id)?.unwrap_or(row))
}

/// Answers in the background whose work is over, although nobody has asked for them.
pub fn settle_all(app: &App) -> store::Result<usize> {
    let mut over = 0;
    for row in app.answers.open()? {
        over += usize::from(settle(app, row)?.status != AnswerStatus::InProgress);
    }
    Ok(over)
}
