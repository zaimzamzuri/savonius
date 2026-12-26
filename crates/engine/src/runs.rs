//! Runs: every question the user asks is one. Started, watched, stopped, paused, and carried on after a crash.

use crate::agent::Control;
use crate::brain::read_outside;
use crate::chats::{ConversationInput, KEPT, Origin, Stored};
use crate::context::Attachments;
use crate::crew::{Crew, Watch, own, waits};
use crate::desk::Desk;
use crate::errands::{Brought, close_chats, settle, take};
use crate::modes::{Ending, copy_of, remove_copy};
use crate::planned::By;
use crate::projects::Project;
use crate::router::Job;
use crate::skills::{Book, CALLED, call, called_with};
use crate::tasks::{Permits, Tasks};
use crate::toolbox::Scope;
use crate::toolbox::back::Back;
use crate::websites::{is_one, no_website};
use domain::chat::{Finish, Message, Part, Role};
use domain::clock::{DAY, MINUTE, local_time};
use domain::error::{ErrorKind, ProviderError};
use domain::event::RunEvent;
use domain::ids::new_id;
use domain::task::{ErrandStatus, Mode, RunStatus, TaskStatus};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use store::{Error, Result, Row, Transaction, params};
use tools::{Workspace, middle_cut};

/// What the user chose for one run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// This model and no other, or a website such as "web:chatgpt". Consensus takes no notice of it.
    pub route_id: Option<String>,
    pub effort: Option<String>,
    /// Once more with a stronger model, and not with these.
    pub harder: bool,
    pub not_again: Vec<String>,
    pub no_tools: bool,
    /// Nobody is there to answer questions.
    pub alone: bool,
    /// The messenger it was asked through, such as "telegram". Empty: the app itself.
    pub through: String,
    /// The most this run may use. 0: as in the settings.
    pub requests: u32,
    pub tokens: u32,
    /// When a run that ran out of allowance goes on by itself.
    pub resume_at: Option<i64>,
    /// How often the finished run was started again.
    pub tries: u32,
    /// It started by itself, as the user has planned it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub planned: Option<By>,
    /// The program that has handed it in as a job.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<Program>,
    /// Only these models work on it, in the place of `route_id`, because the key of the program names one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<String>,
}

/// Another program of the user, known by the key it came with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Program {
    pub key: String,
    /// What the user called it when it handed in the job. The key may be gone by now.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Run {
    pub id: String,
    pub conversation_id: Option<String>,
    pub project_id: Option<String>,
    pub mode: Mode,
    pub status: RunStatus,
    pub objective: String,
    pub options: Options,
    pub result: Value,
    pub error: Option<String>,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
    pub updated_at: i64,
}

/// A question as the user sends it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Ask {
    /// None: a new conversation.
    pub conversation_id: Option<String>,
    pub project_id: Option<String>,
    pub text: String,
    /// Ids of files that were uploaded before.
    pub files: Vec<String>,
    pub mode: Option<Mode>,
    pub options: Options,
    /// Only when a question is asked again: first the files become what they were before it.
    pub put_back: bool,
    /// What the app itself adds to the question.
    #[serde(skip)]
    pub told: Option<String>,
}

/// How far to go back.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Wish {
    pub files: bool,
    /// Also the files that somebody else has changed since.
    pub others: bool,
    pub chat: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Went {
    /// The step in the ledger with which the files can be brought back again. None: no file was touched.
    pub execution: Option<String>,
    /// The whole conversation as it was before, in the archive.
    pub kept: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct RunFilter {
    pub conversation_id: Option<String>,
    pub project_id: Option<String>,
    /// Only runs that are at work or can go on.
    pub open: bool,
    /// Only those of this planned job.
    pub planned: Option<String>,
    /// Only jobs that were handed in with this key.
    pub key: Option<String>,
    pub before: Option<i64>,
    pub limit: Option<usize>,
}

pub struct Runs {
    pub desk: Arc<Desk>,
    pub tasks: Arc<Tasks>,
    permits: Arc<Permits>,
    live: Mutex<HashMap<String, Arc<Control>>>,
    /// Two clicks at the same moment must not start the same thing twice.
    starting: Mutex<()>,
}

fn read(r: &store::rusqlite::Row) -> store::rusqlite::Result<Run> {
    Ok(Run {
        id: r.get("id")?,
        conversation_id: r.get("conversation_id")?,
        project_id: r.get("project_id")?,
        mode: r.get::<_, String>("mode")?.parse().unwrap_or_default(),
        status: r.get::<_, String>("status")?.parse().unwrap_or(RunStatus::Failed),
        objective: r.get("objective")?,
        options: r.json("budget_json")?,
        result: r
            .get::<_, Option<String>>("result_json")?
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default(),
        error: r.get("error")?,
        created_at: r.get("created_at")?,
        started_at: r.get("started_at")?,
        completed_at: r.get("completed_at")?,
        updated_at: r.get("updated_at")?,
    })
}

/// The only way a run changes its state. Whatever it was waiting for is settled with it.
fn change(tx: &Transaction, id: &str, next: RunStatus, now: i64) -> Result<bool> {
    let old: String = tx.query_row("SELECT status FROM runs WHERE id = ?1", [id], |r| r.get(0))?;
    if !old.parse::<RunStatus>().is_ok_and(|old| old.may_become(next)) {
        return Ok(false);
    }
    tx.execute(
        "UPDATE runs SET status = ?2, updated_at = ?3, started_at = CASE WHEN ?2 = 'RUNNING' THEN coalesce(started_at, ?3) ELSE started_at END,
           completed_at = CASE WHEN ?4 THEN ?3 ELSE NULL END WHERE id = ?1",
        params![id, next.as_str(), now, next.is_final()],
    )?;
    if next.is_final() {
        settle(tx, id, ErrandStatus::Cancelled, now)?;
    }
    Ok(true)
}

impl Runs {
    pub fn new(desk: Arc<Desk>) -> Self {
        let tasks = Arc::new(Tasks::new(desk.db.clone(), desk.clock.clone(), desk.hub.clone()));
        Self { desk, tasks, permits: Arc::default(), live: Mutex::default(), starting: Mutex::default() }
    }

    fn live(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<Control>>> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }

    // Looking ------------------------------------------------------------------------------------

    pub fn get(&self, id: &str) -> Result<Run> {
        let found = self
            .desk
            .db
            .read(|c| store::optional(c.prepare_cached("SELECT * FROM runs WHERE id = ?1")?.query_row([id], read)))?;
        found.ok_or_else(|| Error::other("This run is no longer there."))
    }

    pub fn list(&self, f: &RunFilter) -> Result<Vec<Run>> {
        self.desk.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT * FROM runs WHERE (?1 IS NULL OR conversation_id = ?1) AND (?2 IS NULL OR project_id = ?2) AND (?3 IS NULL OR created_at < ?3)
                   AND (NOT ?4 OR status IN ('CREATED', 'PLANNING', 'RUNNING', 'PAUSED', 'WAITING_FOR_APPROVAL', 'WAITING_FOR_QUOTA', 'WAITING_FOR_ANSWER', 'INTERRUPTED'))
                   AND (?6 IS NULL OR json_extract(budget_json, '$.planned.job') = ?6)
                   AND (?7 IS NULL OR json_extract(budget_json, '$.program.key') = ?7)
                 ORDER BY created_at DESC, rowid DESC LIMIT ?5",
            )?;
            let limit = f.limit.unwrap_or(50).min(500) as i64;
            let which = params![f.conversation_id, f.project_id, f.before, f.open, limit, f.planned, f.key];
            let rows = s.query_map(which, read)?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// Everything there is to know about a run.
    pub fn detail(&self, id: &str) -> Result<Value> {
        // Asked before the state, because a run leaves this list only after its last state is written.
        let at_work = self.live().contains_key(id);
        let run = self.get(id)?;
        let requests: Vec<Value> = self.desk.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT q.id, q.task_id, q.purpose, q.route_id, coalesce(r.name, q.upstream_id), q.provider_id, q.status, q.input_tokens, q.output_tokens, q.latency_ms,
                   q.error_message, q.why_json, q.simulated, q.created_at FROM model_requests q LEFT JOIN model_routes r ON r.id = q.route_id WHERE q.run_id = ?1 ORDER BY q.created_at, q.rowid",
            )?;
            let rows = s.query_map([id], |r| {
                Ok(json!({
                    "id": r.get::<_, String>(0)?, "task_id": r.get::<_, Option<String>>(1)?, "purpose": r.get::<_, String>(2)?, "route_id": r.get::<_, String>(3)?,
                    "model": r.get::<_, String>(4)?, "provider_id": r.get::<_, String>(5)?, "status": r.get::<_, String>(6)?, "input_tokens": r.get::<_, Option<i64>>(7)?,
                    "output_tokens": r.get::<_, Option<i64>>(8)?, "latency_ms": r.get::<_, Option<i64>>(9)?, "error": r.get::<_, Option<String>>(10)?,
                    "why": r.get::<_, Option<String>>(11)?.and_then(|t| serde_json::from_str::<Value>(&t).ok()), "simulated": r.get::<_, bool>(12)?, "created_at": r.get::<_, i64>(13)?
                }))
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })?;
        let copy = copy_of(&self.desk.data, id).is_some_and(|c| c.is_dir());
        Ok(json!({
            "run": run, "tasks": self.tasks.of_run(id)?, "tools": self.desk.toolbox.executions(id)?, "requests": requests,
            "artifacts": self.desk.shelf.of_run(id)?, "events": self.desk.hub.history(id, 0)?, "has_copy": copy, "at_work": at_work,
        }))
    }

    // Starting -----------------------------------------------------------------------------------

    pub fn ask(self: &Arc<Self>, ask: &Ask) -> Result<Run> {
        let _one = self.starting.lock().unwrap_or_else(|e| e.into_inner());
        let desk = &self.desk;
        let text = ask.text.trim();
        if text.is_empty() && ask.files.is_empty() {
            return Err(Error::other("Write something first."));
        }
        let mut parts = if text.is_empty() { vec![] } else { vec![Part::Text { text: text.into() }] };
        for id in &ask.files {
            let a = desk.shelf.get(id)?;
            let (mime, data) = (a.mime, format!("{KEPT}{id}"));
            parts.push(match mime.split('/').next() {
                Some("image") if mime != "image/svg+xml" => Part::Image { mime, data },
                Some("audio") => Part::Audio { mime, data },
                _ => Part::File { name: a.name, mime, data },
            });
        }
        parts.extend(ask.told.iter().map(|text| Part::Text { text: text.clone() }));
        if let Some(id) = &ask.conversation_id {
            self.may_leave_home(id, &ask.options)?;
        }
        self.may_go_by_hand(ask)?;
        // Another program does not know the user's skills, so "/pdf" is an ordinary word there.
        if !ask.options.alone {
            let project = self.project_of(ask)?;
            if let Some(skill) = desk.skills.called(text, project.as_ref())? {
                let scope = Scope {
                    workspace: project.as_ref().and_then(|p| p.workspace().ok()),
                    look_only: ask.options.planned.as_ref().is_some_and(|by| by.look_only),
                    project: project.map(Arc::new),
                    ..Default::default()
                };
                parts.push(call(desk, &skill, &scope)?);
            }
        }
        let conversation = match &ask.conversation_id {
            Some(id) => {
                let old =
                    self.list(&RunFilter { conversation_id: Some(id.clone()), open: true, ..Default::default() })?;
                if old.iter().any(|r| r.status.is_active() || self.live().contains_key(&r.id)) {
                    return Err(Error::other("An answer is still being written here. Stop it first, or wait for it."));
                }
                // An answer that never came is not needed any more. The work of a team is.
                for r in old.iter().filter(|r| r.mode != Mode::DeepWork) {
                    self.stop(&r.id)?;
                }
                let given = |new: &Option<String>| Some(new.clone().unwrap_or_default());
                let input = ConversationInput {
                    mode: ask.mode,
                    route_id: given(&ask.options.route_id),
                    project_id: ask.project_id.clone(),
                    ..Default::default()
                };
                desk.chats.change(id, &input)?
            }
            None => desk.chats.create(&ConversationInput {
                mode: ask.mode,
                route_id: ask.options.route_id.clone(),
                project_id: ask.project_id.clone(),
                ..Default::default()
            })?,
        };
        let outside = match () {
            _ if ask.options.alone => Some("Another program asked for it."),
            _ if !ask.options.through.is_empty() => Some("It was said through a messenger."),
            _ if !ask.files.is_empty() => Some("It comes from a chat with attached files."),
            _ => None,
        };
        if let Some(why) = outside {
            read_outside(&desk.db, &conversation.id, why)?;
        }
        let id = new_id("run");
        let now = desk.clock.now();
        desk.db.write(|tx| {
            tx.execute(
                "INSERT INTO runs(id, conversation_id, project_id, mode, status, objective, budget_json, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, 'CREATED', ?5, ?6, ?7, ?7)",
                params![id, conversation.id, conversation.project_id, conversation.mode.as_str(), text, serde_json::to_string(&ask.options)?, now],
            )?;
            Ok(())
        })?;
        let origin = Origin { run_id: Some(id.clone()), ..Default::default() };
        desk.chats.add(&conversation.id, &Message { parts, ..Message::user("") }, &origin)?;
        desk.hub.changed("conversations");
        let run = self.get(&id)?;
        self.launch(run.clone());
        Ok(run)
    }

    /// A conversation that has used private notes goes on where only the user reads along.
    fn may_leave_home(&self, conversation_id: &str, options: &Options) -> Result<()> {
        if !self.desk.chats.get(conversation_id)?.at_home {
            return Ok(());
        }
        if !options.through.is_empty() {
            let why = "This chat has used private notes, so it stays on your PCs. Go on with it in the app.";
            return Err(Error::other(why));
        }
        match &options.route_id {
            Some(route) if !self.desk.is_own(route)? => Err(Error::other(
                "This chat has used private notes, so only models on your own PCs may read it. Pick one of them, or say in the chat that it may go elsewhere.",
            )),
            _ => Ok(()),
        }
    }

    /// A question for a website is refused before anything of it is written down.
    fn may_go_by_hand(&self, ask: &Ask) -> Result<()> {
        let Some(route) = ask.options.route_id.as_deref().filter(|r| is_one(r)) else { return Ok(()) };
        let old = ask.conversation_id.as_ref().map(|id| self.desk.chats.get(id)).transpose()?;
        let mode = ask.mode.or(old.as_ref().map(|c| c.mode)).unwrap_or_default();
        if mode == Mode::Consensus {
            return Ok(());
        }
        self.desk.website(route, mode, self.project_of(ask)?.as_ref(), &ask.options.through).map(|_| ())
    }

    /// The project a question belongs to: the one that comes with it, or else the one of its conversation.
    fn project_of(&self, ask: &Ask) -> Result<Option<Project>> {
        let project = match (&ask.project_id, &ask.conversation_id) {
            (Some(p), _) => Some(p.clone()).filter(|p| !p.is_empty()),
            (None, Some(id)) => self.desk.chats.get(id)?.project_id,
            (None, None) => None,
        };
        project.map(|p| self.desk.projects.get(&p)).transpose()
    }

    /// Asks a question again, as it was or in other words. What came after it is taken away.
    pub fn ask_again(self: &Arc<Self>, conversation_id: &str, n: i64, change: Ask) -> Result<Run> {
        let all = self.desk.chats.messages(conversation_id, None, usize::MAX >> 1)?;
        // Pressed on an answer, it means the question before it.
        let at = all.iter().rev().find(|m| m.n <= n && m.message.role == Role::User);
        let at = at.ok_or_else(|| Error::other("There is no question to ask again."))?;
        let mut files = change.files;
        let mut text = change.text;
        let mut said =
            at.message.parts.iter().filter_map(|p| if let Part::Text { text } = p { Some(text) } else { None });
        let first = said.next();
        // What the app has told beside it, such as the files that had changed, does not become the user's own words.
        let told = said.next().cloned();
        if text.trim().is_empty() {
            text = first.cloned().unwrap_or_default();
        }
        if files.is_empty() {
            let kept = |p: &Part| match p {
                // It is called anew, by the words as they are then.
                Part::File { mime, .. } if mime == CALLED => None,
                Part::Image { data, .. } | Part::Audio { data, .. } | Part::File { data, .. } => {
                    data.strip_prefix(KEPT).map(str::to_string)
                }
                Part::Text { .. } => None,
            };
            files = at.message.parts.iter().filter_map(kept).collect();
        }
        let mut options = change.options;
        if options.harder {
            options.not_again.extend(all.iter().filter(|m| m.n > at.n).filter_map(|m| m.route_id.clone()));
        }
        self.is_quiet(conversation_id)?;
        self.may_leave_home(conversation_id, &options)?;
        let ask = Ask { conversation_id: Some(conversation_id.into()), text, told, files, options, ..change };
        self.may_go_by_hand(&ask)?;
        if ask.put_back {
            let back = self.way_back(conversation_id, &all, at.n)?;
            if !back.files.is_empty() {
                self.put_back(conversation_id, &back, false)?;
            }
        }
        self.desk.chats.cut_from(conversation_id, at.n)?;
        self.ask(&ask)
    }

    /// While an answer is being written, its files and messages belong to it.
    fn is_quiet(&self, conversation_id: &str) -> Result<()> {
        let open = RunFilter { conversation_id: Some(conversation_id.into()), open: true, ..Default::default() };
        if self.list(&open)?.iter().any(|r| r.status.is_active() || self.live().contains_key(&r.id)) {
            return Err(Error::other("An answer is still being written here. Stop it first, or wait for it."));
        }
        Ok(())
    }

    // Going back -----------------------------------------------------------------------------------

    fn way_back(&self, conversation_id: &str, all: &[Stored], n: i64) -> Result<Back> {
        let project = self.desk.chats.get(conversation_id)?.project_id;
        let workspace = project.and_then(|p| self.desk.projects.get(&p).ok()).and_then(|p| p.workspace().ok());
        self.desk.toolbox.way_back(conversation_id, all, n, workspace.as_ref())
    }

    /// What going back to the time before this message would do.
    pub fn would_go_back(&self, conversation_id: &str, n: i64) -> Result<Back> {
        self.way_back(conversation_id, &self.desk.chats.messages(conversation_id, None, usize::MAX >> 1)?, n)
    }

    fn put_back(&self, conversation_id: &str, back: &Back, others: bool) -> Result<Option<String>> {
        let project = self.desk.chats.get(conversation_id)?.project_id;
        let project = project.ok_or_else(|| Error::other("This conversation has no project any more."))?;
        let workspace = self.desk.projects.get(&project)?.workspace().map_err(Error::Other)?;
        self.desk.toolbox.go_back(conversation_id, back, others, &project, &workspace)
    }

    /// Goes back to the time before this message. The files become what they were then, and the conversation ends there. A
    /// copy of the whole conversation goes to the archive.
    pub fn go_back(&self, conversation_id: &str, n: i64, wish: &Wish) -> Result<Went> {
        self.is_quiet(conversation_id)?;
        let chats = &self.desk.chats;
        let all = chats.messages(conversation_id, None, usize::MAX >> 1)?;
        let back = self.way_back(conversation_id, &all, n)?;
        let mut went = Went::default();
        if wish.files && !back.files.is_empty() {
            went.execution = self.put_back(conversation_id, &back, wish.others)?;
        }
        if wish.chat {
            let title = format!("{} (before you went back)", chats.get(conversation_id)?.title);
            let copy = chats.branch(conversation_id, i64::MAX - 1)?;
            chats.change(
                &copy.id,
                &ConversationInput { title: Some(title), archived: Some(true), ..Default::default() },
            )?;
            went.kept = Some(copy.id);
            // Work that waits for something must not go on with what is no longer said.
            let open = RunFilter { conversation_id: Some(conversation_id.into()), open: true, ..Default::default() };
            for run in self.list(&open)? {
                self.stop(&run.id)?;
            }
            chats.cut_from(conversation_id, n)?;
        }
        self.desk.hub.changed("conversations");
        Ok(went)
    }

    fn launch(self: &Arc<Self>, run: Run) {
        let settings = self.desk.settings.get();
        let own_limit = |own: u32, usual: u32| if own > 0 { own } else { usual };
        let per_project = run.project_id.as_ref().and_then(|p| self.desk.projects.get(p).ok());
        let requests = own_limit(
            run.options.requests,
            own_limit(per_project.map_or(0, |p| p.settings.run_requests), settings.agents.run_requests),
        );
        let tokens = own_limit(run.options.tokens, settings.agents.run_tokens);
        // Every start gets the whole time, because waiting for an allowance can take a day.
        let until = self.desk.clock.now() + settings.agents.run_minutes as i64 * MINUTE;
        let control = Arc::new(Control::new(requests, tokens as u64, until));
        if run.options.tries == 0
            && let Ok((n, t)) = self.used(&run.id)
        {
            control.used(n, t);
        }
        self.live().insert(run.id.clone(), control.clone());
        let me = self.clone();
        tokio::spawn(async move {
            let (inner, id, c) = (me.clone(), run.id.clone(), control.clone());
            let work = tokio::spawn(async move { inner.work(run, c).await });
            let result = work.await.unwrap_or_else(|e| {
                Err(ProviderError::new(ErrorKind::UnknownProviderError, format!("The app made a mistake: {e}")))
            });
            if let Err(e) = me.close(&id, result) {
                tracing::error!("the end of a run could not be written down: {e}");
            }
        });
    }

    fn used(&self, run_id: &str) -> Result<(u32, u64)> {
        self.desk.db.read(|c| {
            Ok(c.query_row(
                "SELECT count(*), coalesce(sum(coalesce(input_tokens, 0) + coalesce(output_tokens, 0)), 0) FROM model_requests WHERE run_id = ?1",
                [run_id],
                |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)),
            )?)
        })
    }

    /// The people and things a run works with.
    fn crew(self: &Arc<Self>, run: &Run, control: Arc<Control>) -> std::result::Result<Arc<Crew>, ProviderError> {
        let desk = &self.desk;
        let settings = desk.settings.get();
        let project = run.project_id.as_ref().map(|p| desk.projects.get(p)).transpose().map_err(own)?.map(Arc::new);
        let workspace: Option<Workspace> = match &project {
            Some(p) => Some(p.workspace().map_err(|e| ProviderError::not_sent(ErrorKind::InvalidRequest, e))?),
            None => None,
        };
        let picked = match no_website(&run.options.route_id) {
            Some(route) => vec![route.clone()],
            None => run.options.only.clone(),
        };
        let base = Job {
            mode: run.mode,
            sensitivity: project.as_ref().map(|p| p.sensitivity).unwrap_or_default(),
            prefer: project.as_ref().map(|p| p.settings.prefer.clone()).unwrap_or_default(),
            avoid: project.as_ref().map(|p| p.settings.avoid.clone()).unwrap_or_default(),
            // Teams, helpers and summaries keep to the model the user picked, but never leave strict free mode for it.
            // Several opinions need several models, and a website is none.
            only: if run.mode == Mode::Consensus { vec![] } else { picked },
            ..Default::default()
        };
        let conversation = run.conversation_id.as_ref().map(|c| desk.chats.get(c)).transpose().map_err(own)?;
        let mine = match (&run.conversation_id, run.mode) {
            (Some(c), Mode::DeepWork | Mode::Consensus) => desk.chats.messages(c, None, 2_000).map_err(own)?,
            _ => vec![],
        };
        let mine = || mine.iter().filter(|m| m.run_id.as_ref() == Some(&run.id)).map(|m| &m.message);
        let mut goal = middle_cut(&run.objective, 6_000);
        if let Some(name) = mine().find_map(called_with) {
            // Whoever gets a part of the work sees neither the question nor what came with it.
            goal.push_str(&desk.words().texts.fill("skill_goal", &[("name", name)]));
        }
        let skills = Book::of(desk, project.as_deref(), run.conversation_id.as_deref(), run.options.alone);
        // Agents have time. Somebody who waits in front of a chat does not.
        let patience = if run.mode == Mode::DeepWork { 10 } else { 1 };
        Ok(Arc::new(Crew {
            desk: desk.clone(),
            tasks: self.tasks.clone(),
            permits: self.permits.clone(),
            control,
            run_id: run.id.clone(),
            conversation_id: run.conversation_id.clone(),
            goal,
            mode: run.mode,
            project,
            workspace,
            copy: false,
            claims: Arc::default(),
            base,
            effort: run.options.effort.clone(),
            alone: run.options.alone,
            away: !run.options.through.is_empty(),
            at_home: Arc::new(AtomicBool::new(conversation.is_some_and(|c| c.at_home))),
            answers_only: run.options.no_tools,
            planned: run.options.planned.is_some(),
            by_program: run.options.program.is_some(),
            look_only: run.options.planned.as_ref().is_some_and(|by| by.look_only),
            wait: settings.routing.max_wait_seconds as i64 * 1_000 * patience,
            watch: Some(self.watch(&run.id)),
            files: Attachments::of(desk, mine(), 0),
            skills: Arc::new(skills.map_err(own)?),
            tries: run.options.tries,
            live: Mutex::default(),
        }))
    }

    /// Shows in the state of the run that it waits for an answer from the user.
    fn watch(self: &Arc<Self>, id: &str) -> Watch {
        let (me, id, waiting) = (Arc::downgrade(self), id.to_string(), Mutex::new(false));
        Arc::new(move |status| {
            let Some(me) = me.upgrade() else { return };
            let mut waiting = waiting.lock().unwrap_or_else(|e| e.into_inner());
            let next = match status {
                TaskStatus::WaitingForApproval if !*waiting => RunStatus::WaitingForApproval,
                TaskStatus::Running if *waiting => {
                    let open = me.desk.approvals.pending().unwrap_or_default();
                    if open.iter().any(|a| a.question.run_id.as_ref() == Some(&id)) {
                        return;
                    }
                    RunStatus::Running
                }
                _ => return,
            };
            *waiting = next == RunStatus::WaitingForApproval;
            let paused = me.live().get(&id).is_some_and(|c| c.is_paused());
            let next = if paused && next == RunStatus::Running { RunStatus::Paused } else { next };
            if let Err(e) = me.set(&id, next, "", None) {
                tracing::error!("the state of a run could not be written: {e}");
            }
        })
    }

    async fn work(self: &Arc<Self>, run: Run, control: Arc<Control>) -> std::result::Result<Ending, ProviderError> {
        self.set(&run.id, RunStatus::Running, "", None).map_err(own)?;
        let event = RunEvent::RunStarted { mode: run.mode.as_str().into(), objective: middle_cut(&run.objective, 400) };
        self.desk.hub.publish(&run.id, None, event);
        let crew = self.crew(&run, control)?;
        if let Some(website) = run.options.route_id.as_deref().filter(|r| is_one(r) && run.mode != Mode::Consensus) {
            return crew.by_hand(website).await;
        }
        match run.mode {
            Mode::DeepWork => crew.deep().await,
            Mode::Consensus => crew.consensus().await,
            _ => crew.solo(&run.options).await,
        }
    }

    fn close(&self, id: &str, mut result: std::result::Result<Ending, ProviderError>) -> Result<()> {
        let hub = &self.desk.hub;
        let browsers = &self.desk.toolbox.browsers;
        let stopped = self.live().get(id).is_some_and(|c| c.cancel.is_cancelled());
        if let Err(e) = &mut result
            && e.kind == ErrorKind::InterventionRequired
            && stopped
        {
            // The user pressed Stop while the last words of the text were written. Nothing waits for them any more.
            *e = crate::agent::stopped();
        }
        if self.get(id).is_ok_and(|r| r.options.planned.is_some() || r.options.program.is_some()) {
            // Nobody sits there who would see its programs or stop them, and the next run would start them once more.
            self.desk.toolbox.processes.stop_all_of(id);
        }
        if result.as_ref().is_err_and(waits) {
            // It goes on later, and so may its tasks in the background.
            browsers.stop(id, "");
        } else {
            // A task that was given away in the background ends with its run. Nobody would see it any more or stop it.
            let control = self.live().get(id).cloned();
            control.inspect(|c| c.cancel.cancel());
            browsers.stop_all_of(id);
        }
        // First the last state, then the way off the list of what is at work. Whoever asks for the list in between waits,
        // so nobody sees a run that is neither at work nor over, and nobody lets one go on that is not quite done.
        let mut live = self.live();
        let news = self.write_end(id, result);
        live.remove(id);
        drop(live);
        for event in news? {
            hub.publish(id, None, event);
        }
        hub.forget(id);
        hub.changed("runs");
        hub.changed("conversations");
        Ok(())
    }

    /// Writes down how it ended, and returns what there is to tell about it.
    fn write_end(&self, id: &str, result: std::result::Result<Ending, ProviderError>) -> Result<Vec<RunEvent>> {
        let leave = |why: Option<&str>| -> Result<()> {
            for t in self.tasks.of_run(id)?.iter().filter(|t| !t.status.is_final()) {
                self.tasks.set(&t.id, TaskStatus::Cancelled, why)?;
            }
            Ok(())
        };
        Ok(match result {
            Ok(end) => {
                leave(Some("There was nothing left for it: the run had to come to an end."))?;
                self.finish(id, end.status, Some(&end.result), None)?;
                vec![RunEvent::RunCompleted { status: end.status.as_str().into() }]
            }
            Err(e) if e.kind == ErrorKind::Cancelled => {
                self.desk.toolbox.processes.stop_all_of(id);
                leave(None)?;
                self.finish(id, RunStatus::Cancelled, None, None)?;
                vec![RunEvent::RunCancelled {}]
            }
            Err(e) if waits(&e) => {
                let mut options = self.get(id)?.options;
                // Not every provider says when. No route rests longer than this after "too many requests".
                let until = e.retry_at.or(Some(self.desk.clock.now() + 10 * MINUTE));
                options.resume_at = until;
                self.keep_options(id, &options)?;
                let next = RunStatus::WaitingForQuota;
                let changed = self.change(id, next)?;
                let event = RunEvent::RunChanged { status: next.as_str().into(), note: e.message, until };
                if changed { vec![event] } else { vec![] }
            }
            Err(e) if e.kind == ErrorKind::InterventionRequired => {
                let next = RunStatus::WaitingForAnswer;
                let changed = self.change(id, next)?;
                let event = RunEvent::RunChanged { status: next.as_str().into(), note: e.message, until: e.retry_at };
                if changed { vec![event] } else { vec![] }
            }
            Err(e) => {
                self.finish(id, RunStatus::Failed, None, Some(&e.message))?;
                vec![
                    RunEvent::Error { kind: e.kind, message: e.message, advice: e.kind.advice().into() },
                    RunEvent::RunCompleted { status: RunStatus::Failed.as_str().into() },
                ]
            }
        })
    }

    pub(crate) fn keep_options(&self, id: &str, options: &Options) -> Result<()> {
        self.desk.db.write(|tx| {
            tx.execute("UPDATE runs SET budget_json = ?2 WHERE id = ?1", params![id, serde_json::to_string(options)?])?;
            Ok(())
        })
    }

    fn change(&self, id: &str, next: RunStatus) -> Result<bool> {
        let now = self.desk.clock.now();
        self.desk.db.write(|tx| change(tx, id, next, now))
    }

    fn set(&self, id: &str, next: RunStatus, note: &str, until: Option<i64>) -> Result<()> {
        if self.change(id, next)? {
            let event = RunEvent::RunChanged { status: next.as_str().into(), note: note.into(), until };
            self.desk.hub.publish(id, None, event);
            self.desk.hub.changed("runs");
        }
        Ok(())
    }

    fn finish(&self, id: &str, status: RunStatus, result: Option<&Value>, error: Option<&str>) -> Result<()> {
        self.change(id, status)?;
        self.desk.db.write(|tx| {
            tx.execute(
                "UPDATE runs SET result_json = coalesce(?2, result_json), error = ?3 WHERE id = ?1",
                params![id, result.map(Value::to_string), error],
            )?;
            Ok(())
        })
    }

    // Buttons ------------------------------------------------------------------------------------

    pub fn stop(&self, id: &str) -> Result<()> {
        let control = self.live().get(id).cloned();
        if let Some(control) = control {
            control.cancel.cancel();
            // Somebody who paused and then stops must not wait for the pause to end.
            control.pause(false);
            return Ok(());
        }
        let run = self.get(id)?;
        if run.status.is_final() {
            return Ok(());
        }
        for t in self.tasks.of_run(id)? {
            self.tasks.set(&t.id, TaskStatus::Cancelled, None)?;
        }
        self.finish(id, RunStatus::Cancelled, None, None)?;
        self.desk.hub.publish(id, None, RunEvent::RunCancelled {});
        self.desk.hub.changed("runs");
        Ok(())
    }

    /// The step that is being done is finished, then nothing more happens until it goes on.
    pub fn pause(&self, id: &str) -> Result<()> {
        let control = self.live().get(id).cloned();
        let control = control.ok_or_else(|| Error::other("This run is not at work."))?;
        control.pause(true);
        self.set(id, RunStatus::Paused, "", None)
    }

    pub fn resume(self: &Arc<Self>, id: &str) -> Result<Run> {
        let _one = self.starting.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(control) = self.live().get(id).cloned() {
            control.pause(false);
            self.set(id, RunStatus::Running, "", None)?;
            return self.get(id);
        }
        let mut run = self.get(id)?;
        if !run.status.can_resume() {
            return Err(Error::other("This run is over. Ask again to start a new one."));
        }
        if let Some(c) = &run.conversation_id
            && !self.desk.chats.has_run(c, id)?
        {
            let why = "The question of this run was taken back, so there is nothing to go on with. Ask it again.";
            return Err(Error::other(why));
        }
        if run.status == RunStatus::PartiallyCompleted {
            run.options.tries += 1;
            if let Some(c) =
                run.conversation_id.as_ref().filter(|_| run.mode != Mode::DeepWork && run.mode != Mode::Consensus)
            {
                let origin = Origin { run_id: Some(run.id.clone()), ..Default::default() };
                self.desk.chats.add(c, &Message::user("Go on."), &origin)?;
            }
        }
        run.options.resume_at = None;
        self.keep_options(id, &run.options)?;
        self.tasks.requeue(id)?;
        self.launch(run);
        self.get(id)
    }

    /// Another model carries on from the next step. None: the one that suits best. When it could not, nothing is changed,
    /// and the error says why. Whoever waits for the allowance of the old one goes on at once.
    pub fn change_model(self: &Arc<Self>, id: &str, route_id: Option<&str>) -> Result<Run> {
        let mut run = self.get(id)?;
        if run.status.is_final() && !run.status.can_resume() {
            return Err(Error::other("This run is over. The next question goes to the model you pick."));
        }
        if run.mode == Mode::Consensus {
            return Err(Error::other("Several models answer here, each on its own. Stop it first to ask only one."));
        }
        let control = self.live().get(id).cloned();
        if let Some(route) = route_id.filter(|r| is_one(r)) {
            self.may_take_over_by_hand(&run, route, control.is_some())?;
        } else if let Some(route) = route_id {
            let needs = control.as_ref().and_then(|c| c.needs());
            // Before the first request nobody knows yet, so it is only looked at whether it can be asked at all.
            let around = match &run.conversation_id {
                Some(c) => self.desk.job_around(&self.desk.chats.get(c)?)?.sensitivity,
                None => Default::default(),
            };
            if let Some(why) = self.desk.router.cannot_take_over(route, around, needs.unwrap_or_default())? {
                return Err(Error::other(why));
            }
        }
        run.options.route_id = route_id.map(str::to_string);
        self.keep_options(id, &run.options)?;
        if let Some(c) = &run.conversation_id {
            let route_id = Some(run.options.route_id.clone().unwrap_or_default());
            self.desk.chats.change(c, &ConversationInput { route_id, ..Default::default() })?;
            self.desk.hub.changed("conversations");
        }
        match control {
            Some(control) => control.change_model(run.options.route_id),
            None if matches!(run.status, RunStatus::WaitingForQuota | RunStatus::WaitingForAnswer) => {
                // The text was for somebody else.
                let now = self.desk.clock.now();
                self.desk.db.write(|tx| settle(tx, id, ErrandStatus::Cancelled, now))?;
                return self.resume(id);
            }
            None => {}
        }
        self.get(id)
    }

    /// A website gets the whole question and nothing half done, because it cannot carry on with the tools of the app.
    fn may_take_over_by_hand(&self, run: &Run, route: &str, at_work: bool) -> Result<()> {
        let id = run.conversation_id.as_ref().ok_or_else(|| Error::other("This run belongs to no conversation."))?;
        self.may_leave_home(id, &Options { route_id: Some(route.into()), ..run.options.clone() })?;
        let project = run.project_id.as_ref().map(|p| self.desk.projects.get(p)).transpose()?;
        self.desk.website(route, run.mode, project.as_ref(), &run.options.through)?;
        let mine = self.desk.chats.messages(id, None, usize::MAX >> 1)?;
        let begun = mine.iter().any(|m| m.run_id.as_ref() == Some(&run.id) && m.message.role != Role::User);
        if at_work || begun {
            let why = "A model has already begun with this question. Stop it and ask again to take the question to a website.";
            return Err(Error::other(why));
        }
        Ok(())
    }

    // By hand --------------------------------------------------------------------------------------

    /// The answer that the user brings back from a website. Brought twice, it is still one answer.
    pub fn bring(&self, errand_id: &str, brought: &Brought) -> Result<Run> {
        let _one = self.starting.lock().unwrap_or_else(|e| e.into_inner());
        let desk = &self.desk;
        let e = desk.errands.get(errand_id)?;
        let Some(answer) = desk.errands.check(&e, brought)? else { return self.get(&e.run_id) };
        if self.live().contains_key(&e.run_id) {
            return Err(Error::conflict("The text is still being written. Wait a moment."));
        }
        let now = desk.clock.now();
        let status = if answer.partial { RunStatus::PartiallyCompleted } else { RunStatus::Completed };
        let note = answer.partial.then_some("You said that the answer broke off there.");
        let result = json!({ "requests": 0, "tokens": 0, "by_hand": e.website, "note": note });
        let message_id = desk.db.write(|tx| {
            let message_id = take(tx, &e, &answer, now)?;
            if !change(tx, &e.run_id, status, now)? {
                return Err(Error::conflict("This question was given up in the meantime. Ask it again."));
            }
            tx.execute(
                "UPDATE runs SET result_json = ?2, error = NULL WHERE id = ?1",
                params![e.run_id, result.to_string()],
            )?;
            Ok(message_id)
        })?;
        let finish = if answer.partial { Finish::Length } else { Finish::Stop };
        for event in [
            RunEvent::MessageCompleted { message_id, finish },
            RunEvent::RunCompleted { status: status.as_str().into() },
        ] {
            desk.hub.publish(&e.run_id, None, event);
        }
        desk.hub.forget(&e.run_id);
        desk.hub.changed("runs");
        desk.hub.changed("conversations");
        self.get(&e.run_id)
    }

    /// The user wants to begin a new chat there, with everything that matters from here.
    pub fn begin_anew(self: &Arc<Self>, errand_id: &str) -> Result<Run> {
        let _one = self.starting.lock().unwrap_or_else(|e| e.into_inner());
        let e = self.desk.errands.get(errand_id)?;
        if e.status != ErrandStatus::Open || self.live().contains_key(&e.run_id) {
            return Err(Error::conflict("This text is not waiting any more."));
        }
        // It begins a new one as it is.
        if e.web_chat_id.is_some() {
            let now = self.desk.clock.now();
            self.desk.db.write(|tx| {
                close_chats(tx, &e, "You wanted a new one.")?;
                settle(tx, &e.run_id, ErrandStatus::Cancelled, now)
            })?;
            self.launch(self.get(&e.run_id)?);
        }
        self.get(&e.run_id)
    }

    /// Texts that nobody has brought an answer to in time.
    fn give_up(&self) -> Result<usize> {
        let now = self.desk.clock.now();
        let mut n = 0;
        for e in self.desk.errands.open()?.into_iter().filter(|e| e.expires_at <= now) {
            if self.live().contains_key(&e.run_id) {
                continue;
            }
            let name = crate::websites::find(&e.website).map_or("the website", |w| w.name.as_str());
            let hours = (e.expires_at - e.created_at) / domain::clock::HOUR;
            let why = format!(
                "No answer from {name} was brought here within {hours} hours. Ask again to get a new text, or pick another model."
            );
            // In one go, or the run would wait for ever after a crash in between.
            self.desk.db.write(|tx| {
                settle(tx, &e.run_id, ErrandStatus::Expired, now)?;
                change(tx, &e.run_id, RunStatus::Failed, now)?;
                tx.execute("UPDATE runs SET error = ?2 WHERE id = ?1", params![e.run_id, why])?;
                Ok(())
            })?;
            let status = RunStatus::Failed.as_str().into();
            self.desk.hub.publish(&e.run_id, None, RunEvent::RunCompleted { status });
            self.desk.hub.changed("runs");
            self.desk.hub.changed("conversations");
            n += 1;
        }
        Ok(n)
    }

    /// Does one failed task again and carries on from there.
    pub fn retry_task(self: &Arc<Self>, task_id: &str) -> Result<Run> {
        let task = self.tasks.get(task_id)?;
        if self.live().contains_key(&task.run_id) {
            return Err(Error::other("The run is still at work. Wait until it is done, or stop it first."));
        }
        self.resume(&task.run_id)
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        if self.live().contains_key(id) {
            return Err(Error::other("Stop the run first."));
        }
        self.desk.db.write(|tx| {
            tx.execute("DELETE FROM runs WHERE id = ?1", [id])?;
            Ok(())
        })?;
        remove_copy(&self.desk.data, id);
        self.desk.shelf.sweep()?;
        Ok(())
    }

    pub fn at_work(&self) -> usize {
        self.live().len()
    }
    pub fn at_work_ids(&self) -> Vec<String> {
        self.live().keys().cloned().collect()
    }

    // Housekeeping -------------------------------------------------------------------------------

    /// After the app was closed: nothing is at work any more, whatever the notes say.
    pub fn recover(&self) -> Result<usize> {
        let open = self.list(&RunFilter { open: true, limit: Some(500), ..Default::default() })?;
        let mut n = 0;
        for run in open.iter().filter(|r| r.status.is_active()) {
            for t in self.tasks.of_run(&run.id)?.iter().filter(|t| t.status.is_active()) {
                self.tasks.set(&t.id, TaskStatus::Queued, None)?;
            }
            self.set(&run.id, RunStatus::Interrupted, "The app was closed while this was at work.", None)?;
            n += 1;
        }
        // The app was closed while an old text was put away for a new one.
        for run in open.iter().filter(|r| r.status == RunStatus::WaitingForAnswer) {
            if self.desk.errands.open_of(&run.id)?.is_none() {
                self.set(&run.id, RunStatus::Interrupted, "The app was closed while this was at work.", None)?;
                n += 1;
            }
        }
        Ok(n)
    }

    /// Now and then: goes on with runs whose allowance is back, and gives up what has waited too long for the user.
    pub fn tick(self: &Arc<Self>) -> Result<usize> {
        self.give_up()?;
        if !self.desk.settings.get().agents.go_on {
            return Ok(0);
        }
        let now = self.desk.clock.now();
        let mut n = 0;
        for run in self.list(&RunFilter { open: true, limit: Some(200), ..Default::default() })? {
            if run.status == RunStatus::WaitingForQuota && run.options.resume_at.is_some_and(|t| t <= now) {
                tracing::info!(
                    "run {} goes on, its allowance came back at {}",
                    run.id,
                    local_time(run.options.resume_at.unwrap_or(now), now)
                );
                self.resume(&run.id)?;
                n += 1;
            }
        }
        Ok(n)
    }

    /// Copies of runs that ended a week ago or are gone.
    pub fn sweep_copies(&self) -> Result<usize> {
        let mut n = 0;
        for entry in std::fs::read_dir(self.desk.data.join("copies")).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let id = name.trim_end_matches(".json");
            let old = match self.get(id) {
                Ok(run) => {
                    run.status.is_final() && run.completed_at.is_some_and(|t| t < self.desk.clock.now() - 7 * DAY)
                }
                Err(_) => true,
            };
            if old {
                remove_copy(&self.desk.data, id);
                n += 1;
            }
        }
        Ok(n)
    }
}

#[cfg(test)]
#[path = "runs_tests.rs"]
mod tests;
