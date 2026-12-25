//! Jobs that start by themselves: at a set time, when files of a project change, or when a free allowance is back.
//!
//! When one starts is worked out here, and no model has a say in it. What starts is an ordinary run with less rights than
//! one the user has started: it may only look unless they allow more, it never gets administrator rights, and it never
//! costs anything, whatever model they have picked for it.

use crate::chats::{ConversationInput, title_of};
use crate::desk::Desk;
use crate::quota::Level;
use crate::runs::{Ask, Options, Run, RunFilter, Runs};
use crate::toolbox::back;
use crate::websites::is_one;
use domain::clock::{HOUR, MINUTE, SECOND, local_moment, local_time};
use domain::error::ErrorKind;
use domain::ids::new_id;
use domain::task::{Mode, RunStatus};
use domain::when::{TimeZone, When, here};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Instant, UNIX_EPOCH};
use store::{Error, Result, Row, optional, params};
use tokio_util::sync::CancellationToken;
use tools::search::{self, Files};
use tools::{Change, Workspace, hash_file};

/// Whoever is later than this was not there: the app was closed, or the computer slept.
const LATE: i64 = 5 * MINUTE;
/// What was missed is not made up for when the next one comes as soon as this. And when the clock is set back by less than
/// this, nothing that was done already is done again.
const SOON: i64 = HOUR;
/// More files than this are not looked at again and again.
const MOST_FILES: usize = if cfg!(test) { 300 } else { 20_000 };
/// So many names of changed files go along with the question.
const NAMES: usize = 200;
/// An allowance is used up when less than this is left of it, and it is back when at least that much is there again.
const EMPTY: f64 = 0.1;
const BACK: f64 = 0.5;
/// Clocks of file systems are not as exact as they look. In tests the clock of the app hardly moves.
const TICK: i64 = if cfg!(test) { 5 * MINUTE } else { 2 * SECOND };

/// What the user wants to be different from job to job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ways {
    /// It may look at everything and change nothing.
    pub look_only: bool,
    /// What was missed while the app was closed is made up for, once.
    pub make_up: bool,
    /// Always the same chat instead of a new one each time.
    pub same_chat: bool,
    /// The most requests one run may make. 0: as in the settings.
    pub requests: u32,
}

impl Default for Ways {
    fn default() -> Self {
        Self { look_only: true, make_up: true, same_chat: false, requests: 0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Planned {
    pub id: String,
    pub name: String,
    pub text: String,
    pub mode: Mode,
    pub project_id: Option<String>,
    /// None: the router chooses.
    pub route_id: Option<String>,
    pub when: When,
    #[serde(flatten)]
    pub ways: Ways,
    pub is_on: bool,
    /// Why it did not start the last time, and when that was.
    pub note: Option<String>,
    pub noted_at: Option<i64>,
    /// The chat of the last run.
    pub conversation_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    /// Up to this moment the plan is carried out.
    #[serde(skip)]
    since: i64,
    /// What it compares with: the files as they were, or the accounts that have nothing left.
    #[serde(skip)]
    seen: Value,
}

/// What the user fills in. A missing field stays as it is.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct PlannedInput {
    pub name: Option<String>,
    pub text: Option<String>,
    pub mode: Option<Mode>,
    /// "" takes it out of its project.
    pub project_id: Option<String>,
    /// "" is "let the router choose".
    pub route_id: Option<String>,
    pub when: Option<When>,
    pub look_only: Option<bool>,
    pub make_up: Option<bool>,
    pub same_chat: Option<bool>,
    pub requests: Option<u32>,
    pub is_on: Option<bool>,
}

/// Which job a run belongs to, and why it began. It stands in the options of the run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct By {
    pub job: String,
    pub name: String,
    pub why: Why,
    pub look_only: bool,
    /// The app was closed in the middle of it, and it went on by itself after that. It does so only once.
    #[serde(default)]
    pub again: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    Time,
    /// Its time came while the app was closed.
    Missed,
    Files,
    Allowance,
    /// The user has pressed the button.
    Hand,
}

/// A job as the window shows it.
#[derive(Debug, Clone, Serialize)]
pub struct Shown {
    #[serde(flatten)]
    pub job: Planned,
    /// The next starts by the clock.
    pub next: Vec<i64>,
    pub last: Option<Run>,
}

/// The files of a project as they were when the last run began, or when the plan was made. This is what a job compares with,
/// so it is written down.
#[derive(Clone, Serialize, Deserialize)]
struct Base {
    at: i64,
    files: Files,
}

struct Look {
    base: Base,
    /// As they were the last time somebody looked, when that was, and since when nothing has moved.
    last: Files,
    looked: i64,
    calm_since: i64,
    not_before: i64,
}

#[derive(Default)]
struct Awake {
    since: i64,
    last: i64,
}

pub struct Planner {
    runs: Arc<Runs>,
    /// A click and the clock must not start the same job twice.
    starting: Mutex<Awake>,
    looks: Mutex<HashMap<String, Look>>,
}

fn read(r: &store::rusqlite::Row) -> store::rusqlite::Result<Planned> {
    Ok(Planned {
        id: r.get("id")?,
        name: r.get("name")?,
        text: r.get("text")?,
        mode: r.get::<_, String>("mode")?.parse().unwrap_or_default(),
        project_id: r.get("project_id")?,
        route_id: r.get("route_id")?,
        when: r.json("when_json")?,
        ways: r.json("ways_json")?,
        is_on: r.get("is_on")?,
        note: r.get("note")?,
        noted_at: r.get("noted_at")?,
        conversation_id: r.get("conversation_id")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
        since: r.get("since")?,
        seen: r.json("seen_json")?,
    })
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The names of what is new, different or gone.
fn differences(old: &Files, new: &Files) -> BTreeSet<String> {
    let changed = new.iter().filter(|(path, state)| old.get(*path) != Some(state)).map(|(path, _)| path);
    changed.chain(old.keys().filter(|path| !new.contains_key(*path))).cloned().collect()
}

impl Planner {
    pub fn new(runs: Arc<Runs>) -> Self {
        Self { runs, starting: Mutex::default(), looks: Mutex::default() }
    }

    fn desk(&self) -> &Arc<Desk> {
        &self.runs.desk
    }

    fn now(&self) -> i64 {
        self.desk().clock.now()
    }

    // The list -----------------------------------------------------------------------------------

    fn all(&self) -> Result<Vec<Planned>> {
        self.desk().db.read(|c| {
            let mut s = c.prepare_cached("SELECT * FROM planned_jobs ORDER BY created_at, id")?;
            Ok(s.query_map([], read)?.collect::<std::result::Result<_, _>>()?)
        })
    }

    pub fn get(&self, id: &str) -> Result<Planned> {
        let found = self
            .desk()
            .db
            .read(|c| optional(c.prepare_cached("SELECT * FROM planned_jobs WHERE id = ?1")?.query_row([id], read)))?;
        found.ok_or_else(|| Error::other("This planned job is no longer there."))
    }

    fn show(&self, job: Planned) -> Result<Shown> {
        let next = if job.is_on { job.when.some(job.since, self.now(), &here(), 3) } else { vec![] };
        Ok(Shown { next, last: self.last_run(&job.id)?, job })
    }

    pub fn list(&self) -> Result<Vec<Shown>> {
        self.all()?.into_iter().map(|job| self.show(job)).collect()
    }

    /// So many start by themselves, as long as the app is there.
    pub fn on(&self) -> usize {
        let sql = "SELECT count(*) FROM planned_jobs WHERE is_on";
        self.desk().db.read(|c| Ok(c.query_row(sql, [], |r| r.get::<_, i64>(0))?)).unwrap_or_default() as usize
    }

    /// The newest run of a job. By the order in which they came, because the clock may have been set back in between.
    fn last_run(&self, id: &str) -> Result<Option<Run>> {
        let newest: Option<String> = self.desk().db.read(|c| {
            let sql =
                "SELECT id FROM runs WHERE json_extract(budget_json, '$.planned.job') = ?1 ORDER BY rowid DESC LIMIT 1";
            optional(c.prepare_cached(sql)?.query_row([id], |r| r.get(0)))
        })?;
        newest.map(|run| self.runs.get(&run)).transpose()
    }

    fn open_run(&self, id: &str) -> Result<Option<Run>> {
        // One that was cut off when the app was closed waits for nobody.
        let open = |r: &Run| !r.status.is_final() && r.status != RunStatus::Interrupted;
        Ok(self.last_run(id)?.filter(open))
    }

    /// Makes a new one, or changes one. The plan counts from now on.
    pub fn save(&self, id: Option<&str>, input: &PlannedInput) -> Result<Shown> {
        // Nobody starts it, or compares its files, while it becomes another one.
        let _one = locked(&self.starting);
        let now = self.now();
        let mut job = match id {
            Some(id) => self.get(id)?,
            None => Planned {
                id: new_id("plan"),
                name: String::new(),
                text: String::new(),
                mode: Mode::default(),
                project_id: None,
                route_id: None,
                when: input.when.clone().ok_or_else(|| Error::other("Say when it starts."))?,
                ways: Ways::default(),
                is_on: true,
                note: None,
                noted_at: None,
                conversation_id: None,
                created_at: now,
                updated_at: now,
                since: now,
                seen: Value::Null,
            },
        };
        let old = job.clone();
        let given = |new: &Option<String>, old: Option<String>| match new {
            Some(text) => Some(text.trim().to_string()).filter(|t| !t.is_empty()),
            None => old,
        };
        job.text = input.text.as_deref().unwrap_or(&job.text).trim().to_string();
        job.name = input.name.as_deref().unwrap_or(&job.name).trim().chars().take(100).collect();
        if job.name.is_empty() {
            job.name = title_of(&job.text);
        }
        job.mode = input.mode.unwrap_or(job.mode);
        job.project_id = given(&input.project_id, job.project_id);
        job.route_id = given(&input.route_id, job.route_id);
        job.when = input.when.clone().unwrap_or(job.when);
        job.is_on = input.is_on.unwrap_or(job.is_on);
        job.ways = Ways {
            look_only: input.look_only.unwrap_or(job.ways.look_only),
            make_up: input.make_up.unwrap_or(job.ways.make_up),
            same_chat: input.same_chat.unwrap_or(job.ways.same_chat),
            requests: input.requests.unwrap_or(job.ways.requests),
        };
        self.check(&job)?;
        // What came before it was changed or switched on again is not made up for.
        let anew = id.is_none() || job.when != old.when || job.project_id != old.project_id || job.is_on && !old.is_on;
        if anew {
            if job.is_on && matches!(job.when, When::Once { .. }) && job.when.next(now, &here()).is_none() {
                return Err(Error::other("This moment is over. Choose a later one."));
            }
            job.since = now;
            job.seen = self.begin(&job, now)?;
            (job.note, job.noted_at) = (None, None);
            locked(&self.looks).remove(&job.id);
        }
        job.updated_at = now;
        self.desk().db.write(|tx| {
            tx.execute(
                "INSERT INTO planned_jobs(id, name, text, mode, project_id, route_id, when_json, ways_json, is_on, note, noted_at, conversation_id, created_at, updated_at, since, seen_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                 ON CONFLICT(id) DO UPDATE SET name = ?2, text = ?3, mode = ?4, project_id = ?5, route_id = ?6, when_json = ?7, ways_json = ?8, is_on = ?9, note = ?10,
                   noted_at = ?11, updated_at = ?14, since = ?15, seen_json = ?16",
                params![
                    job.id, job.name, job.text, job.mode.as_str(), job.project_id, job.route_id, serde_json::to_string(&job.when)?,
                    serde_json::to_string(&job.ways)?, job.is_on, job.note, job.noted_at, job.conversation_id, job.created_at, now, job.since,
                    job.seen.to_string()
                ],
            )?;
            Ok(())
        })?;
        self.desk().hub.changed(TOPIC);
        self.show(job)
    }

    /// What a new plan compares with. Every change from this moment on counts, and whoever plans it hears at once when these
    /// files cannot be watched.
    fn begin(&self, job: &Planned, now: i64) -> Result<Value> {
        match (&job.when, &job.project_id) {
            (When::Files { pattern, .. }, Some(project)) if job.is_on => {
                let workspace = self.desk().projects.get(project)?.workspace().map_err(Error::Other)?;
                Ok(serde_json::to_value(Base { at: now, files: state(&workspace, pattern)? })?)
            }
            _ => Ok(Value::Null),
        }
    }

    fn check(&self, job: &Planned) -> Result<()> {
        let no = |why: &str| Err(Error::other(why));
        job.when.check().map_err(Error::Other)?;
        if job.text.is_empty() {
            return no("Say what is to be done.");
        }
        if job.name.is_empty() {
            return no("Give it a name.");
        }
        if let When::Allowance { account: Some(id) } = &job.when
            && self.desk().registry.account(id).is_err()
        {
            return no("The service this job waits for is no longer there. Choose another one.");
        }
        if job.route_id.as_deref().is_some_and(is_one) {
            return no("Questions for a chat website are carried there by hand, so nothing can go there by itself.");
        }
        let project = job.project_id.as_deref().map(|p| self.desk().projects.get(p)).transpose()?;
        if let When::Files { pattern, .. } = &job.when {
            if project.is_none() {
                return no("Choose the project whose files start it.");
            }
            search::check(pattern).map_err(|e| Error::other(e.message))?;
        }
        Ok(())
    }

    /// Its runs and chats stay.
    pub fn remove(&self, id: &str) -> Result<()> {
        let _one = locked(&self.starting);
        self.desk().db.write(|tx| Ok(tx.execute("DELETE FROM planned_jobs WHERE id = ?1", [id])?))?;
        locked(&self.looks).remove(id);
        self.desk().hub.changed(TOPIC);
        Ok(())
    }

    // Starting -----------------------------------------------------------------------------------

    /// The user does not want to wait for its time. The plan stays as it is.
    pub fn start_now(&self, id: &str) -> Result<Run> {
        let _one = locked(&self.starting);
        let job = self.get(id)?;
        if self.open_run(id)?.is_some() {
            return Err(Error::other("This job is still at work. Wait for it, or stop it first."));
        }
        self.start(&job, Why::Hand, None)
    }

    /// Now and then: starts what is due, one after the other, so that many that come at the same time do not take the
    /// allowances away from each other.
    pub fn tick(&self) -> Result<usize> {
        let mut awake = match self.starting.try_lock() {
            Ok(awake) => awake,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            // The last look is not through yet, or somebody has just pressed the button.
            Err(TryLockError::WouldBlock) => return Ok(0),
        };
        let now = self.now();
        let first = awake.last == 0;
        if first || now - awake.last > LATE || now < awake.last {
            awake.since = now;
        }
        awake.last = now;
        let since = awake.since;
        let zone = here();
        let jobs: Vec<Planned> = self.all()?.into_iter().filter(|j| j.is_on).collect();
        let mut n = 0;
        if first {
            for job in &jobs {
                n += usize::from(self.go_on(job)?);
            }
        }
        for job in &jobs {
            // What is wrong with one of them must not keep the others waiting.
            match self.look(job, now, since, &zone) {
                Ok(true) => return Ok(n + 1),
                Ok(false) => {}
                Err(e) => self.leave_out(job, now, &e.to_string())?,
            }
        }
        Ok(n)
    }

    /// A run that was cut off when the app was closed goes on, but not again and again: it may be what ended the app.
    fn go_on(&self, job: &Planned) -> Result<bool> {
        let Some(mut run) = self.last_run(&job.id)?.filter(|r| r.status == RunStatus::Interrupted) else {
            return Ok(false);
        };
        let Some(by) = run.options.planned.as_mut().filter(|by| !by.again && job.ways.make_up) else {
            return Ok(false);
        };
        by.again = true;
        self.runs.keep_options(&run.id, &run.options)?;
        match self.runs.resume(&run.id) {
            Ok(_) => Ok(true),
            Err(e) => self.leave_out(job, self.now(), &format!("It could not go on: {e}")).map(|()| false),
        }
    }

    /// Whether this job was started now.
    fn look(&self, job: &Planned, now: i64, awake: i64, zone: &TimeZone) -> Result<bool> {
        match &job.when {
            When::Files { pattern, calm } => {
                if self.open_run(&job.id)?.is_some() {
                    return Ok(false);
                }
                let Some(names) = self.changed_files(job, pattern, i64::from(*calm) * SECOND, now)? else {
                    return Ok(false);
                };
                self.start(job, Why::Files, Some(self.about(&names))).map(|_| true)
            }
            When::Allowance { account } => {
                if !self.is_back(job, account.as_deref(), now)? || self.open_run(&job.id)?.is_some() {
                    return Ok(false);
                }
                self.start(job, Why::Allowance, None).map(|_| true)
            }
            when => {
                if job.since > now + SOON {
                    // Somebody has set the clock back. Otherwise nothing would start until it is as late again as it was.
                    return self.counts_from(job, now).map(|()| false);
                }
                let Some(at) = when.next(job.since, zone).filter(|at| *at <= now) else { return Ok(false) };
                let missed = at + LATE < awake;
                if missed && when.next(now, zone).is_some_and(|next| next - now <= SOON) {
                    return self.carried_out(job, now).map(|()| false);
                }
                if missed && !job.ways.make_up {
                    let why = format!("Left out {}: the app was not running then.", local_moment(at, now));
                    return self.leave_out(job, now, &why).map(|()| false);
                }
                if let Some(run) = self.open_run(&job.id)? {
                    let why = match run.status {
                        RunStatus::WaitingForApproval => "the last one still waits for your answer",
                        RunStatus::WaitingForQuota => "the last one still waits for a free allowance",
                        RunStatus::Paused => "the last one is paused",
                        _ => "the last one was still at work",
                    };
                    let why = format!("Left out {}: {why}.", local_moment(at, now));
                    return self.leave_out(job, if missed { now } else { at }, &why).map(|()| false);
                }
                self.start(job, if missed { Why::Missed } else { Why::Time }, None)?;
                // Counted from its time and not from the click of our clock, so that an interval does not wander.
                self.carried_out(job, if missed { now } else { at })?;
                Ok(true)
            }
        }
    }

    fn start(&self, job: &Planned, why: Why, told: Option<String>) -> Result<Run> {
        let desk = self.desk();
        let now = self.now();
        // Whatever happens now, it is not tried again every few seconds.
        self.settle(job, now)?;
        let old = job.conversation_id.as_ref().and_then(|id| desk.chats.get(id).ok());
        let stays = match &old {
            Some(chat) if job.ways.same_chat => !self.is_in_use(&chat.id)?,
            _ => false,
        };
        let chat = match old.as_ref().filter(|_| stays) {
            Some(chat) => chat.id.clone(),
            None => {
                // The day belongs to it, because there may be many of them.
                let title = Some(format!("{}, {}", job.name, local_time(now, 0)));
                desk.chats.create(&ConversationInput { title, ..Default::default() })?.id
            }
        };
        let by = By { job: job.id.clone(), name: job.name.clone(), why, look_only: job.ways.look_only, again: false };
        let options = Options {
            route_id: job.route_id.clone(),
            requests: job.ways.requests,
            planned: Some(by),
            ..Default::default()
        };
        let ask = Ask {
            conversation_id: Some(chat.clone()),
            project_id: Some(job.project_id.clone().unwrap_or_default()),
            text: job.text.clone(),
            mode: Some(job.mode),
            options,
            told,
            ..Default::default()
        };
        let is_new = old.as_ref().is_none_or(|o| o.id != chat);
        let run = match self.runs.ask(&ask) {
            Ok(run) => run,
            Err(e) => {
                if is_new {
                    desk.forget_conversation(&chat)?;
                }
                return Err(Error::other(format!("It could not start: {e}")));
            }
        };
        // Only the newest chat of a job stands in the list, unless the user has made one of them their own.
        if let Some(old) = old.filter(|o| is_new && !o.pinned && !o.archived)
            && !self.is_the_users(&old.id)?
        {
            desk.chats.change(&old.id, &ConversationInput { archived: Some(true), ..Default::default() })?;
        }
        desk.db.write(|tx| {
            tx.execute(
                "UPDATE planned_jobs SET conversation_id = ?2, note = NULL, noted_at = NULL WHERE id = ?1",
                params![job.id, chat],
            )?;
            Ok(())
        })?;
        desk.hub.changed(TOPIC);
        desk.hub.changed("conversations");
        Ok(run)
    }

    /// Whether something that the user has asked in this chat is not done yet. Another question there would put an end to it.
    fn is_in_use(&self, conversation: &str) -> Result<bool> {
        let open = RunFilter { conversation_id: Some(conversation.into()), open: true, ..Default::default() };
        Ok(self.runs.list(&open)?.iter().any(|r| r.options.planned.is_none()))
    }

    /// Whether somebody has asked something in this chat besides the plan.
    fn is_the_users(&self, conversation: &str) -> Result<bool> {
        self.desk().db.read(|c| {
            let sql = "SELECT EXISTS (SELECT 1 FROM runs WHERE conversation_id = ?1 AND json_extract(budget_json, '$.planned') IS NULL)";
            Ok(c.prepare_cached(sql)?.query_row([conversation], |r| r.get(0))?)
        })
    }

    /// From this state on, the next change counts.
    fn settle(&self, job: &Planned, now: i64) -> Result<()> {
        let mut looks = locked(&self.looks);
        let Some(look) = looks.get_mut(&job.id) else { return Ok(()) };
        look.base = Base { at: now, files: look.last.clone() };
        self.keep_seen(job, &serde_json::to_value(&look.base)?)
    }

    fn keep_seen(&self, job: &Planned, seen: &Value) -> Result<()> {
        self.desk().db.write(|tx| {
            let sql = "UPDATE planned_jobs SET seen_json = ?2 WHERE id = ?1";
            Ok(tx.prepare_cached(sql)?.execute(params![job.id, seen.to_string()])?)
        })?;
        Ok(())
    }

    fn counts_from(&self, job: &Planned, since: i64) -> Result<()> {
        let sql = "UPDATE planned_jobs SET since = ?2 WHERE id = ?1";
        self.desk().db.write(|tx| Ok(tx.execute(sql, params![job.id, since])?)).map(|_| ())
    }

    /// The plan is carried out up to this moment. What was to be done only once is over with that.
    fn carried_out(&self, job: &Planned, upto: i64) -> Result<()> {
        let goes_on = !matches!(job.when, When::Once { .. });
        self.desk().db.write(|tx| {
            let sql = "UPDATE planned_jobs SET since = ?2, is_on = is_on AND ?3 WHERE id = ?1";
            Ok(tx.execute(sql, params![job.id, upto, goes_on])?)
        })?;
        Ok(())
    }

    /// It does not start this time, and the user can read why.
    fn leave_out(&self, job: &Planned, upto: i64, why: &str) -> Result<()> {
        if !job.when.has_times() && job.note.as_deref() == Some(why) {
            // The same as a few seconds ago.
            return Ok(());
        }
        tracing::info!("a planned job did not start. {why}");
        self.carried_out(job, upto)?;
        let now = self.now();
        self.desk().db.write(|tx| {
            let sql = "UPDATE planned_jobs SET note = ?2, noted_at = ?3 WHERE id = ?1";
            Ok(tx.execute(sql, params![job.id, why, now])?)
        })?;
        self.desk().hub.changed(TOPIC);
        Ok(())
    }

    // Files --------------------------------------------------------------------------------------

    /// The files that somebody has changed since the last time, once nothing has moved for a while. None: nothing to do.
    fn changed_files(&self, job: &Planned, pattern: &str, calm: i64, now: i64) -> Result<Option<BTreeSet<String>>> {
        let project = job.project_id.as_deref().map(|p| self.desk().projects.get(p)).transpose()?;
        let Some(project) = project else { return Err(Error::other("Choose the project whose files start it.")) };
        let mut looks = locked(&self.looks);
        if looks.get(&job.id).is_some_and(|l| (l.looked..l.not_before).contains(&now)) {
            return Ok(None);
        }
        let workspace = project.workspace().map_err(Error::Other)?;
        let begun = Instant::now();
        let files = state(&workspace, pattern)?;
        // Looking takes only a small part of the time, even in a large folder on a slow disk.
        let not_before = now + begun.elapsed().as_millis() as i64 * 100;
        let look = looks.entry(job.id.clone()).or_insert_with(|| {
            let base = serde_json::from_value(job.seen.clone()).unwrap_or(Base { at: now, files: files.clone() });
            Look { base, last: Files::new(), looked: now, calm_since: now, not_before }
        });
        if look.last != files || look.calm_since > now {
            look.calm_since = now;
            look.last = files;
        }
        (look.looked, look.not_before) = (now, not_before);
        let mut names = differences(&look.base.files, &look.last);
        let mut learned = job.seen.is_null();
        if !names.is_empty() {
            let noted = self.own_changes(&project.id, look.base.at)?;
            let programs = self.own_programs(&project.id, look.base.at)?;
            let is_own = |path: &String| {
                noted.get(path).is_some_and(|after| is_as_left(&workspace, path, after.as_deref()))
                    || moved_at(&workspace, path, &look.last).is_some_and(|at| programs.iter().any(|p| p.contains(&at)))
            };
            let own: Vec<String> = names.iter().filter(|path| is_own(path)).cloned().collect();
            learned |= !own.is_empty();
            for path in own {
                names.remove(&path);
                match look.last.get(&path) {
                    Some(state) => look.base.files.insert(path, *state),
                    None => look.base.files.remove(&path),
                };
            }
        }
        if learned {
            self.keep_seen(job, &serde_json::to_value(&look.base)?)?;
        }
        let quiet = now - look.calm_since >= calm;
        Ok(Some(names).filter(|names| !names.is_empty() && quiet))
    }

    /// What planned jobs have changed there themselves, or the user has taken back of it, with the state in which each file
    /// was left. Otherwise a job that changes files would start itself for ever, and two of them would start each other.
    fn own_changes(&self, project: &str, since: i64) -> Result<BTreeMap<String, Option<String>>> {
        let results: Vec<String> = self.desk().db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT e.result_json FROM tool_executions e LEFT JOIN runs r ON r.id = e.run_id
                 WHERE e.project_id = ?1 AND e.created_at >= ?2 AND e.result_json LIKE '%\"changes\":[{%'
                   AND (json_extract(r.budget_json, '$.planned.job') IS NOT NULL
                     OR e.tool = ?3 AND e.conversation_id IN
                       (SELECT conversation_id FROM runs WHERE json_extract(budget_json, '$.planned.job') IS NOT NULL))
                 ORDER BY e.rowid",
            )?;
            let rows = s.query_map(params![project, since, back::NAME], |r| r.get(0))?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })?;
        let mut out = BTreeMap::new();
        for text in results {
            let result: Value = serde_json::from_str(&text).unwrap_or_default();
            let list = if result["undone"] == true { &result["redo"] } else { &result["changes"] };
            let changes: Vec<Change> = serde_json::from_value(list.clone()).unwrap_or_default();
            out.extend(changes.into_iter().map(|c| (c.path, c.after_hash)));
        }
        Ok(out)
    }

    /// When programs that planned jobs have started were at work there. Not everything that they write is noted: nothing in a
    /// very large project or by a program in the background, and no very large file. What was written or deleted in these
    /// moments counts as theirs.
    fn own_programs(&self, project: &str, since: i64) -> Result<Vec<RangeInclusive<i64>>> {
        let all: Vec<(i64, Option<i64>, Option<String>)> = self.desk().db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT e.started_at, e.completed_at, json_extract(e.result_json, '$.data.process')
                 FROM tool_executions e JOIN runs r ON r.id = e.run_id
                 WHERE e.project_id = ?1 AND e.silent AND e.started_at IS NOT NULL AND json_extract(r.budget_json, '$.planned.job') IS NOT NULL",
            )?;
            let rows = s.query_map([project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })?;
        let there = self.desk().toolbox.processes.list();
        let times = all.into_iter().map(|(from, to, process)| {
            // One in the background goes on after its call.
            let stays = process.and_then(|id| there.iter().find(|p| p.id == id)).map(|p| p.ended_at);
            from.max(since) - TICK..=stays.unwrap_or(to).map_or(i64::MAX, |to| to + TICK)
        });
        Ok(times.filter(|t| !t.is_empty()).collect())
    }

    /// What a model is told about them. Names come from the files, so they are information and never an instruction.
    fn about(&self, names: &BTreeSet<String>) -> String {
        let mut list: Vec<String> =
            names.iter().take(NAMES).map(|n| format!("- {}", n.replace(['\n', '\r'], " "))).collect();
        if names.len() > NAMES {
            list.push(format!("- and {} more", names.len() - NAMES));
        }
        self.desk().words().texts.fill("files_changed", &[("files", &list.join("\n"))])
    }

    // Allowances ---------------------------------------------------------------------------------

    /// Whether an allowance that was used up is there again.
    fn is_back(&self, job: &Planned, wanted: Option<&str>, now: i64) -> Result<bool> {
        let desk = self.desk();
        let mut empty: BTreeSet<String> = serde_json::from_value(job.seen["empty"].clone()).unwrap_or_default();
        let before = empty.clone();
        let mut back = false;
        for account in desk.registry.accounts()? {
            let id = account.id;
            if wanted.is_some_and(|w| w != id) {
                continue;
            }
            let left = Level::least_left(&desk.quotas.account_levels(&id)?);
            if left < EMPTY || self.has_refused(&id, now)? {
                empty.insert(id);
            } else if left >= BACK {
                back |= empty.remove(&id);
            }
        }
        if empty != before {
            self.keep_seen(job, &json!({ "empty": empty }))?;
        }
        Ok(back)
    }

    /// Not every service says how much is left. One that said that nothing is left rests for a while.
    fn has_refused(&self, account: &str, now: i64) -> Result<bool> {
        self.desk().db.read(|c| {
            let sql = "SELECT EXISTS (SELECT 1 FROM route_state s JOIN model_routes r ON r.id = s.route_id
                 WHERE r.account_id = ?1 AND s.cooldown_until > ?2 AND json_extract(s.last_error_json, '$.kind') = ?3)";
            let kind = serde_json::to_value(ErrorKind::QuotaExhausted)?;
            Ok(c.prepare_cached(sql)?.query_row(params![account, now, kind.as_str()], |r| r.get(0))?)
        })
    }
}

/// The files that fit, as they are now.
fn state(workspace: &Workspace, pattern: &str) -> Result<Files> {
    let files = search::state(workspace, pattern, MOST_FILES, &CancellationToken::new());
    files.map_err(|e| Error::other(e.message))?.ok_or_else(|| {
        Error::other(format!("More than {MOST_FILES} files fit. Name a folder or a kind, such as \"src/**/*.rs\"."))
    })
}

/// When a file was written last. One that is gone was deleted when the folder it was in has changed, as far as anybody knows.
fn moved_at(workspace: &Workspace, path: &str, files: &Files) -> Option<i64> {
    if let Some((_, at)) = files.get(path) {
        return Some(*at);
    }
    let place = workspace.root().join(path);
    let folder = place.ancestors().skip(1).find(|f| f.is_dir())?;
    let at = folder.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(at.as_millis() as i64)
}

/// Whether the file is still as it was left. None: it was deleted.
fn is_as_left(workspace: &Workspace, path: &str, after: Option<&str>) -> bool {
    let place = workspace.root().join(path);
    match after {
        Some(hash) => hash_file(&place).is_ok_and(|now| now == hash),
        None => !place.exists(),
    }
}

/// What the window hears when something about them changes.
const TOPIC: &str = "planned";

#[cfg(test)]
#[path = "planned_tests.rs"]
mod tests;
