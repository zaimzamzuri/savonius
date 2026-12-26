//! The agents of one run: how one of them does a task, and how a result is taken over in an exact form.

use crate::agent::{Agent, Brief, Control, Diary, Limits, Report, stopped};
use crate::brain::notebook::Notebook;
use crate::brain::{Note, Want};
use crate::card::Folded;
use crate::chats::ConversationInput;
use crate::context::Frame;
use crate::desk::Desk;
use crate::films::Cutter;
use crate::gateway::{Answer, Order, bare_json};
use crate::helpers::{House, Team};
use crate::kits::Role as Part;
use crate::library::Shelves;
use crate::media::Maker;
use crate::projects::Project;
use crate::results::READ_ON;
use crate::router::Job;
use crate::skills::{Book, USE};
use crate::tasks::{Permits, Task, TaskOutput, Tasks};
use crate::toolbox::{Claims, Helper, Offer, Scope, Work};
use domain::chat::{ChatRequest, Message, ResponseFormat};
use domain::error::{ErrorKind, ProviderError};
use domain::event::RunEvent;
use domain::ids::new_id;
use domain::route::Sensitivity;
use domain::task::{Complexity, Mode, TaskKind, TaskStatus};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;
use tools::{Access, Category, Failure, Output, Plan, SideEffect, SkillFiles, Workspace, middle_cut};

pub type Watch = Arc<dyn Fn(TaskStatus) + Send + Sync>;

pub struct Crew {
    pub desk: Arc<Desk>,
    pub tasks: Arc<Tasks>,
    pub permits: Arc<Permits>,
    pub control: Arc<Control>,
    pub run_id: String,
    pub conversation_id: Option<String>,
    pub goal: String,
    pub mode: Mode,
    pub project: Option<Arc<Project>>,
    /// Where the agents work: the project's folder, or a copy of it.
    pub workspace: Option<Workspace>,
    pub copy: bool,
    pub claims: Arc<Claims>,
    /// Privacy and the likes of the project, which every request of the run keeps to.
    pub base: Job,
    pub effort: Option<String>,
    /// Nobody is there to answer questions.
    pub alone: bool,
    /// The user asked through a messenger, so the app itself is not in front of them.
    pub away: bool,
    /// Private notes went along, now or earlier in the conversation. Only the user's own computers read what is said here.
    pub at_home: Arc<AtomicBool>,
    /// The user, or a program from outside, wants answers and nothing else. No agent of the run gets a tool.
    pub answers_only: bool,
    /// It started by itself. The user may read it much later.
    pub planned: bool,
    /// Another program has handed it in as a job and reads the answer.
    pub by_program: bool,
    /// Whatever the rights of the project are, this run changes nothing.
    pub look_only: bool,
    /// Milliseconds a request may wait for an allowance.
    pub wait: i64,
    pub watch: Option<Watch>,
    /// Files the user attached, for every agent to read in.
    pub files: Option<Arc<dyn Helper>>,
    pub skills: Arc<Book>,
    /// How often the user had the finished run done again.
    pub tries: u32,
    pub live: Mutex<HashMap<String, CancellationToken>>,
}

pub fn own(e: store::Error) -> ProviderError {
    ProviderError::not_sent(ErrorKind::UnknownProviderError, e.to_string())
}

/// Nothing is wrong, there is only no allowance left for now.
pub fn waits(e: &ProviderError) -> bool {
    matches!(e.kind, ErrorKind::QuotaExhausted | ErrorKind::RateLimited)
}

/// Keeps the steps of a task for the case that the app is closed.
struct TaskDiary<'a> {
    tasks: &'a Tasks,
    run_id: &'a str,
    task_id: &'a str,
    kept: Mutex<(Vec<Message>, Folded)>,
}

impl TaskDiary<'_> {
    fn keep(&self, change: impl FnOnce(&mut Vec<Message>, &mut Folded)) -> store::Result<()> {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let (turn, folded) = &mut *kept;
        change(turn, folded);
        self.tasks.checkpoint(self.run_id, self.task_id, &json!({ "turn": turn, "folded": folded }))
    }
    fn so_far(&self) -> (Vec<Message>, Folded) {
        self.kept.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Diary for TaskDiary<'_> {
    fn note(&self, message: &Message, _: Option<&Answer>) -> store::Result<()> {
        self.keep(|turn, _| turn.push(message.clone()))
    }
    fn fold(&self, folded: &Folded) -> store::Result<()> {
        self.keep(|_, old| old.clone_from(folded))
    }
}

/// For work that simply starts again.
pub struct NoDiary;

impl Diary for NoDiary {
    fn note(&self, _: &Message, _: Option<&Answer>) -> store::Result<()> {
        Ok(())
    }
    fn fold(&self, _: &Folded) -> store::Result<()> {
        Ok(())
    }
}

/// A tool that takes the result of an agent in an exact form.
struct Handover {
    form: Form,
    value: Mutex<Option<Value>>,
    delivered: Arc<AtomicBool>,
}

/// What a result has to look like.
#[derive(Clone)]
pub struct Form {
    pub tool: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    pub schema: Value,
    pub check: Arc<dyn Fn(&Value) -> Result<(), String> + Send + Sync>,
}

impl Helper for Handover {
    fn offers(&self, _: &Scope) -> Vec<Offer> {
        vec![Offer {
            name: self.form.tool.into(),
            title: self.form.title.into(),
            description: self.form.about.into(),
            category: Category::Agents,
            access: Access::Free,
            side_effect: SideEffect::None,
            timeout_ms: 5_000,
            idempotent: true,
            needs_project: false,
            returns: "Nothing. It ends your work.".into(),
            source: "built in".into(),
            input: self.form.schema.clone(),
        }]
    }
    fn plan(&self, _: &str, _: &Value, _: &Scope) -> tools::Result<Plan> {
        Ok(Plan::new(Access::Free, self.form.title))
    }
    fn run<'a>(&'a self, _: &'a str, args: &'a Value, _: &'a Plan, _: &'a Scope) -> Work<'a> {
        Box::pin(async move {
            (self.form.check)(args).map_err(|why| Failure::invalid(format!("This cannot be used: {why}")))?;
            *self.value.lock().unwrap_or_else(|e| e.into_inner()) = Some(args.clone());
            self.delivered.store(true, Ordering::Relaxed);
            Ok(Output::new("Handed over", "Taken."))
        })
    }
}

/// Work whose result has to come in an exact form.
pub struct Exact {
    pub task_id: String,
    pub purpose: &'static str,
    /// What the agent is told about its part.
    pub role: String,
    pub notes: Vec<Note>,
    pub before: Vec<Message>,
    pub question: String,
    /// Groups of tools to look around with.
    pub kits: Vec<String>,
    pub kind: TaskKind,
    pub other_than: Vec<String>,
    pub form: Form,
}

impl Crew {
    pub fn job(&self, kind: TaskKind, complexity: Complexity) -> Job {
        let only = self.control.chosen().map_or_else(|| self.base.only.clone(), |r| r.into_iter().collect());
        let sensitivity = if self.stays_home() { Sensitivity::Home } else { self.base.sensitivity };
        Job { kind, complexity, mode: self.mode, pinned: None, only, sensitivity, ..self.base.clone() }
    }

    pub fn stays_home(&self) -> bool {
        self.at_home.load(Ordering::Relaxed)
    }

    /// Private notes may go along when the user has picked a model on one of their own computers, and nobody else listens.
    fn may_stay_home(&self) -> store::Result<bool> {
        if self.alone || self.away {
            return Ok(false);
        }
        if self.stays_home() {
            return Ok(true);
        }
        let only = self.job(TaskKind::Chat, Complexity::Low).only;
        for route in &only {
            if !self.desk.is_own(route)? {
                return Ok(false);
            }
        }
        Ok(!only.is_empty())
    }

    /// What the Brain knows that fits these words. `fill`: and what else it knows about the project, as far as there is
    /// room. As soon as a private note goes along, the whole conversation stays on the user's own computers.
    pub async fn notes(&self, text: &str, fill: bool) -> Result<Vec<Note>, ProviderError> {
        let want = Want {
            project_id: self.project.as_ref().map(|p| p.id.as_str()),
            text,
            tokens: self.desk.settings.get().brain.tokens,
            at_home: self.may_stay_home().map_err(own)?,
            fill,
            project_only: self.alone,
        };
        let notes = self.desk.notes_that_fit(&want).await.map_err(own)?;
        if notes.iter().any(|n| n.private) && !self.stays_home() {
            if let Some(id) = &self.conversation_id {
                let stays = ConversationInput { at_home: Some(true), ..Default::default() };
                self.desk.chats.change(id, &stays).map_err(own)?;
                self.desk.hub.changed("conversations");
            }
            self.at_home.store(true, Ordering::Relaxed);
        }
        Ok(notes)
    }

    pub fn tell(&self, task_id: Option<&str>, event: RunEvent) {
        self.desk.hub.publish(&self.run_id, task_id, event);
    }

    pub fn warn(&self, code: &str, message: &str) {
        self.tell(None, RunEvent::Warning { code: code.into(), message: message.into() });
    }

    /// `depth`: 0 is the agent that talks to the user.
    pub fn scope(self: &Arc<Self>, task: Option<&Task>, cancel: CancellationToken) -> Scope {
        let depth = task.map_or(0, |t| t.depth);
        let mut helpers: Vec<Arc<dyn Helper>> = Vec::new();
        if let Some(project) = self.project.as_ref().filter(|_| self.workspace.is_some()) {
            helpers.push(Arc::new(Shelves { desk: self.desk.clone(), project: project.clone(), changed: self.copy }));
        }
        // What another program asks has nothing to do with the user's notebook.
        if !self.alone {
            helpers.push(Arc::new(Notebook(self.desk.clone())));
        }
        helpers.push(Arc::new(House(self.clone())));
        helpers.extend(self.files.clone());
        helpers.push(self.skills.clone());
        helpers.push(self.desk.servers.clone());
        helpers.push(Arc::new(Maker(self.desk.media.clone())));
        helpers.push(Arc::new(Cutter(self.desk.clone())));
        if depth < self.desk.settings.get().agents.depth {
            helpers.push(Arc::new(Team(self.clone())));
        }
        let watch: Option<Watch> = match task {
            None => self.watch.clone(),
            Some(t) => {
                let (tasks, id, run) = (self.tasks.clone(), t.id.clone(), self.watch.clone());
                Some(Arc::new(move |status| {
                    if let Err(e) = tasks.set(&id, status, None) {
                        tracing::error!("the state of a task could not be written: {e}");
                    }
                    if let Some(run) = &run {
                        run(status);
                    }
                }))
            }
        };
        Scope {
            project: self.project.clone(),
            workspace: self.workspace.clone(),
            conversation_id: self.conversation_id.clone(),
            run_id: Some(self.run_id.clone()),
            task_id: task.map(|t| t.id.clone()),
            only: None,
            helpers,
            skills: (!self.skills.is_empty()).then(|| self.skills.clone() as Arc<dyn SkillFiles>),
            cancel,
            copy: self.copy,
            alone: self.alone,
            away: self.away,
            at_home: self.stays_home(),
            answers_only: self.answers_only,
            planned: self.planned,
            look_only: self.look_only,
            depth,
            claims: Some(self.claims.clone()),
            watch,
        }
    }

    pub fn limits(&self) -> Limits {
        let a = &self.desk.settings.get().agents;
        Limits { model_calls: a.model_calls, tool_calls: a.tool_calls, minutes: a.task_minutes }
    }

    pub fn agent<'a>(&'a self, diary: &'a dyn Diary) -> Agent<'a> {
        Agent { desk: &self.desk, control: &self.control, diary }
    }

    pub fn frame<'a>(&'a self, tools: bool, role: &'a str) -> Frame<'a> {
        Frame {
            mode: self.mode,
            project: self.project.as_deref(),
            workspace: self.workspace.as_ref(),
            copy: self.copy,
            planned: self.planned,
            by_program: self.by_program,
            look_only: self.look_only,
            tools,
            role,
            ..Default::default()
        }
    }

    /// Does one task from start to end and writes down how it went.
    pub async fn perform(self: &Arc<Self>, id: &str) -> Result<TaskOutput, ProviderError> {
        let task = self.tasks.of_run(&self.run_id).map_err(own)?.into_iter().find(|t| t.id == id);
        let task = task.ok_or_else(|| ProviderError::not_sent(ErrorKind::InvalidRequest, "There is no such task."))?;
        let cancel = self.control.cancel.child_token();
        self.live.lock().unwrap_or_else(|e| e.into_inner()).insert(id.into(), cancel.clone());
        let result = self.do_task(&task, cancel).await;
        self.live.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        self.claims.give_back(id);
        self.desk.toolbox.browsers.stop(&self.run_id, id);
        let (status, error) = match &result {
            Ok(out) => {
                self.tasks.keep_output(id, out).map_err(own)?;
                let status = if out.limited.is_some() { TaskStatus::PartiallyCompleted } else { TaskStatus::Completed };
                (status, out.limited.clone())
            }
            Err(e) if e.kind == ErrorKind::Cancelled => (TaskStatus::Cancelled, None),
            Err(e) if waits(e) => (TaskStatus::WaitingForQuota, Some(e.message.clone())),
            Err(e) => (TaskStatus::Failed, Some(e.message.clone())),
        };
        self.end_task(id, status, error.as_deref())?;
        result
    }

    /// A state that is refused here would leave the task open for ever, so it is not passed over in silence.
    pub fn end_task(&self, id: &str, status: TaskStatus, error: Option<&str>) -> Result<(), ProviderError> {
        if !self.tasks.set(id, status, error).map_err(own)? {
            let now = self.tasks.get(id).map_err(own)?.status;
            if now != status {
                tracing::error!("task {id} is {now} and could not become {status}");
            }
        }
        Ok(())
    }

    async fn do_task(self: &Arc<Self>, task: &Task, cancel: CancellationToken) -> Result<TaskOutput, ProviderError> {
        let desk = &self.desk;
        let agents = desk.settings.get().agents.clone();
        let words = desk.words();
        let role = words.kits.role(&task.role).cloned().unwrap_or_else(|| fallback(&task.role));
        let place = self.project.as_ref().map_or_else(|| self.run_id.clone(), |p| p.id.clone());
        let _permit = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(stopped()),
            permit = self.permits.enter(&place, task.depth, agents.workers, agents.per_project) => permit,
        };
        self.tasks.set(&task.id, TaskStatus::Running, None).map_err(own)?;
        let notes = self.notes(&task.objective, false).await?;
        let job = self.job(role.kind, role.hard);
        let mut scope = self.scope(Some(task), cancel);
        let mut names = words.kits.tools(&role.kits);
        names.extend(["read_attachment", USE, READ_ON].map(String::from));
        let project = self.project.as_ref().map(|p| p.id.as_str());
        names.extend(desk.servers.called_for(project, &format!("{}\n{}", self.goal, task.objective)));
        scope.only = Some(names);
        let mut offers = desk.toolbox.offers(&scope);
        let mut room = desk.router.room(&job, !offers.is_empty(), false).map_err(own)?;
        if room.is_none() && !offers.is_empty() {
            if role.writes && self.workspace.is_some() {
                return Err(ProviderError::not_sent(
                    ErrorKind::UnsupportedCapability,
                    "This task changes files, and none of your free models can use tools right now.",
                ));
            }
            offers.clear();
            room = desk.router.room(&job, false, false).map_err(own)?;
        }
        let part = words.texts.fill("worker", &[("role", &role.title), ("duty", &role.duty), ("goal", &self.goal)]);
        let skills = self.skills.list(&offers);
        let system = desk.system(&Frame { skills, notes: &notes, ..self.frame(!offers.is_empty(), &part) });
        let start = || Message::user(self.task_text(task).unwrap_or_else(|_| task.objective.clone()));
        let kept = self.tasks.last_checkpoint(&self.run_id, &task.id).map_err(own)?;
        let folded = kept.as_ref().and_then(|k| serde_json::from_value(k["folded"].clone()).ok()).unwrap_or_default();
        let turn: Vec<Message> = kept
            .and_then(|k| serde_json::from_value(k["turn"].clone()).ok())
            .filter(|t: &Vec<Message>| !t.is_empty())
            .unwrap_or_else(|| vec![start()]);
        let kept = Mutex::new((turn, folded));
        let diary = TaskDiary { tasks: &self.tasks, run_id: &self.run_id, task_id: &task.id, kept };
        let brief = |(turn, folded): (Vec<Message>, Folded)| Brief {
            system: system.clone(),
            before: vec![],
            whole: None,
            turn,
            scope: scope.clone(),
            job: job.clone(),
            purpose: "task".into(),
            quiet: true,
            offers: offers.clone(),
            pick: None,
            limits: self.limits(),
            room: self.fill(room),
            wait: self.wait,
            effort: self.effort.clone(),
            delivered: None,
            folded,
        };
        let mut report = self.agent(&diary).work(brief(diary.so_far())).await?;
        self.tasks.set(&task.id, TaskStatus::Validating, None).map_err(own)?;
        let missing = self.missing(task)?;
        if !missing.is_empty() && report.limited.is_none() {
            // What the engine can see for itself needs no second model.
            self.tasks.set(&task.id, TaskStatus::Running, None).map_err(own)?;
            let text = words.texts.fill("files_missing", &[("files", &missing.join(", "))]);
            diary.note(&Message::user(text), None).map_err(own)?;
            let first = report;
            report = self.agent(&diary).work(brief(diary.so_far())).await?;
            report.model_calls += first.model_calls;
            report.tool_calls += first.tool_calls;
            self.tasks.set(&task.id, TaskStatus::Validating, None).map_err(own)?;
        }
        let files = desk.toolbox.changed_files(&self.run_id, Some(&task.id)).map_err(own)?;
        Ok(output(report, files))
    }

    /// The part of a model's window that a request may fill.
    pub fn fill(&self, room: Option<u32>) -> u32 {
        (room.unwrap_or(8_000) as f64 * self.desk.settings.get().context.fill) as u32
    }

    /// Files the task promised that are nowhere to be seen. What it took away itself is meant to be gone.
    fn missing(&self, task: &Task) -> Result<Vec<String>, ProviderError> {
        let Some(w) = self.workspace.as_ref().filter(|_| task.spec.writes) else { return Ok(vec![]) };
        let mut out: Vec<String> = task.spec.files.iter().filter(|f| w.existing(f).is_err()).cloned().collect();
        if !out.is_empty() {
            let touched = self.desk.toolbox.changed_files(&self.run_id, Some(&task.id)).map_err(own)?;
            out.retain(|f| !touched.contains(f));
        }
        Ok(out)
    }

    /// The files a model named, written the way the project writes them: "./a.txt" and "a.txt" are one file.
    pub fn names(&self, files: &[String]) -> Vec<String> {
        let Some(w) = &self.workspace else { return files.to_vec() };
        files.iter().map(|f| w.target(f).map_or_else(|_| f.clone(), |p| w.show(&p))).collect()
    }

    /// The task in words, with what the tasks before it have found out.
    fn task_text(&self, task: &Task) -> store::Result<String> {
        let all = self.tasks.of_run(&self.run_id)?;
        let mut before = String::new();
        for (id, _) in &task.depends_on {
            let Some(t) = all.iter().find(|t| t.id == *id) else { continue };
            let report = match (&t.output, &t.error) {
                (Some(o), _) => middle_cut(&o.report, 6_000),
                (None, Some(e)) => format!("(It failed: {e})"),
                _ => continue,
            };
            before.push_str(&format!("\n## {}\n{report}\n", t.title));
        }
        if !before.is_empty() {
            before = format!("\nReports of the tasks before yours:{before}");
        }
        let checks = if task.spec.done_when.is_empty() {
            "The objective is reached.".to_string()
        } else {
            task.spec.done_when.iter().map(|d| format!("- {d}")).collect::<Vec<_>>().join("\n")
        };
        let files = if task.spec.files.is_empty() {
            String::new()
        } else {
            format!("\nFiles of your task: {}", task.spec.files.join(", "))
        };
        let values = [
            ("title", task.title.as_str()),
            ("objective", &task.objective),
            ("done_when", &checks),
            ("files", &files),
            ("before", &before),
        ];
        Ok(self.desk.words().texts.fill("task", &values))
    }

    /// Lets an agent look around and hand its result over in an exact form. A model without tools writes it as JSON.
    pub async fn exact(self: &Arc<Self>, e: Exact) -> Result<(Value, Report), ProviderError> {
        let desk = &self.desk;
        let words = desk.words();
        let task = self.tasks.get(&e.task_id).map_err(own)?;
        let mut job = self.job(e.kind, Complexity::High);
        job.other_than = e.other_than;
        let handover = Arc::new(Handover { form: e.form.clone(), value: Mutex::default(), delivered: Arc::default() });
        let mut last = Report::default();
        if let Some(room) = desk.router.room(&job, true, false).map_err(own)? {
            let mut scope = self.scope(Some(&task), self.control.cancel.clone());
            let mut names = words.kits.tools(&e.kits);
            names.extend([e.form.tool, "read_attachment", USE, READ_ON].map(String::from));
            scope.only = Some(names);
            scope.helpers.push(handover.clone());
            let offers = desk.toolbox.offers(&scope);
            let role = format!("{}\nWhen you are ready, hand it over with the tool {}.", e.role, e.form.tool);
            let brief = Brief {
                system: desk.system(&Frame {
                    skills: self.skills.list(&offers),
                    notes: &e.notes,
                    ..self.frame(true, &role)
                }),
                before: e.before.clone(),
                whole: None,
                turn: vec![Message::user(&e.question)],
                scope,
                job: job.clone(),
                purpose: e.purpose.into(),
                quiet: true,
                offers,
                pick: None,
                limits: Limits { model_calls: 10, tool_calls: 16, ..self.limits() },
                room: self.fill(Some(room)),
                wait: self.wait,
                effort: self.effort.clone(),
                delivered: Some(handover.delivered.clone()),
                folded: Folded::default(),
            };
            last = self.agent(&NoDiary).work(brief).await?;
            if let Some(value) = handover.value.lock().unwrap_or_else(|e| e.into_inner()).take() {
                return Ok((value, last));
            }
            // Some write it down instead of using the tool.
            if let Ok(value) = tools::parse(&e.form.schema, &bare_json(&last.text))
                && (e.form.check)(&value).is_ok()
            {
                return Ok((value, last));
            }
        }
        let mut request = ChatRequest {
            messages: vec![Message::system(desk.system(&Frame { notes: &e.notes, ..self.frame(false, &e.role) }))],
            response_format: Some(ResponseFormat::Schema { name: e.form.tool.into(), schema: e.form.schema.clone() }),
            reasoning_effort: self.effort.clone(),
            ..Default::default()
        };
        request.messages.extend(e.before);
        request.messages.push(Message::user(e.question));
        let mut why = String::new();
        for _ in 0..3 {
            self.control.ready(&self.control.cancel).await?;
            let mut order = Order::new(request.clone(), job.clone(), e.purpose);
            order.run_id = Some(self.run_id.clone());
            order.task_id = Some(e.task_id.clone());
            order.conversation_id.clone_from(&self.conversation_id);
            order.quiet = true;
            order.wait = self.wait;
            order.cancel = self.control.cancel.clone();
            let sink = |event| self.tell(Some(&e.task_id), event);
            let answer = desk.gateway.ask(order, &sink).await?;
            self.control.used(answer.attempts, answer.response.usage.output_tokens.unwrap_or(0));
            last.model_calls += 1;
            last.route = format!("{} at {}", answer.route.name, answer.route.provider_name);
            last.lineage.clone_from(&answer.route.lineage);
            let text = answer.response.message.text();
            let result = tools::parse(&e.form.schema, &text).map_err(|f| f.message);
            match result.and_then(|v| (e.form.check)(&v).map(|()| v)) {
                Ok(value) => return Ok((value, last)),
                Err(problem) => {
                    request.messages.push(Message::assistant(text));
                    request.messages.push(Message::user(words.texts.fill("again", &[("why", &problem)])));
                    why = problem;
                }
            }
        }
        Err(ProviderError::new(
            ErrorKind::InvalidToolCall,
            format!("No model wrote this in a form that can be used: {why}"),
        ))
    }

    pub fn stop_task(&self, id: &str) -> bool {
        let live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        live.get(id).map(CancellationToken::cancel).is_some()
    }
}

pub fn output(report: Report, files: Vec<String>) -> TaskOutput {
    TaskOutput {
        report: report.text,
        route: report.route,
        lineage: report.lineage,
        files,
        model_calls: report.model_calls,
        tool_calls: report.tool_calls,
        limited: report.limited.map(|why| format!("It reached {why}.")).or(report.cut.map(|e| e.message)),
    }
}

/// A role that is no longer in the user's list.
fn fallback(id: &str) -> Part {
    Part {
        id: id.into(),
        title: id.into(),
        kind: TaskKind::Reasoning,
        hard: Complexity::High,
        kits: vec!["look".into()],
        writes: false,
        duty: "You do the task you are given.".into(),
    }
}

/// A new name for work inside of a run.
pub fn key(what: &str) -> String {
    let id = new_id(what);
    id.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().fold(format!("{what}-"), |mut s, c| {
        s.push(c);
        s
    })
}
