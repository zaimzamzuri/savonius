//! One agent at work: asks a model, runs the tools it wants, and goes on until there is an answer or a limit is reached.
//! Every finished step is written down first, so that the work can go on from there after a crash.
//!
//! The work belongs to the app and not to a model. Any step can be done by another one: it gets the same conversation, and
//! a card that says how far everything is. Work that gets longer than a model can hold keeps going the same way: its first
//! steps are put away, and the card stands in for them.

use crate::card::{Card, Folded, Step, finished, own_words, plan_in, question};
use crate::context::{drop_old, fold_at, shorten_old, squeeze, weight, with_card};
use crate::crew::waits;
use crate::desk::Desk;
use crate::gateway::{Answer, Order, Sink};
use crate::halfway::{is_answer, left_open, settled, with_questions};
use crate::kits::MORE;
use crate::priors::rewrites;
use crate::registry::Which;
use crate::results::{has_to_wait, waiting};
use crate::router::{Handover, Job};
use crate::toolbox::{Done, Offer, Scope};
use domain::chat::{ChatRequest, Finish, Message, Part, Role, ToolCall, ToolChoice};
use domain::clock::MINUTE;
use domain::error::{ErrorKind, ProviderError};
use domain::event::RunEvent;
use domain::ids::new_id;
use domain::route::ModelRoute;
use domain::task::{Complexity, ExecutionStatus, Mode, TaskStatus};
use domain::tokens::{estimate_request, estimate_text};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tools::{FailureKind, middle_cut, short};

/// What all agents of one run share: the Stop and Pause buttons, and how much the run may use.
pub struct Control {
    pub cancel: CancellationToken,
    paused: watch::Sender<bool>,
    requests: AtomicU32,
    tokens: AtomicU64,
    /// 0: no limit.
    pub most_requests: u32,
    pub most_tokens: u64,
    /// The run has to end by then.
    pub until: i64,
    /// How often the user has picked a model since the work began, and the last one. None: the app chooses again.
    choice: Mutex<(u32, Option<String>)>,
    needs: Mutex<Option<Needs>>,
}

/// What a model must be able to do that takes over at the next step.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Needs {
    pub tools: bool,
    pub pictures: bool,
    /// Tokens that go along in any case: the instructions, the tools and the question.
    pub least: u32,
}

impl Control {
    pub fn new(most_requests: u32, most_tokens: u64, until: i64) -> Self {
        Self {
            cancel: CancellationToken::new(),
            paused: watch::Sender::new(false),
            requests: AtomicU32::new(0),
            tokens: AtomicU64::new(0),
            most_requests,
            most_tokens,
            until,
            choice: Mutex::default(),
            needs: Mutex::default(),
        }
    }
    /// From the next step on, another model does the work. None: whichever the app chooses.
    pub fn change_model(&self, route_id: Option<String>) {
        let mut choice = self.choice.lock().unwrap_or_else(|e| e.into_inner());
        *choice = (choice.0 + 1, route_id);
    }
    /// What the user has picked since the work began, if they have.
    pub fn chosen(&self) -> Option<Option<String>> {
        self.newer(&mut 0)
    }
    /// The same, for somebody who already knows about the first `seen` times.
    fn newer(&self, seen: &mut u32) -> Option<Option<String>> {
        let choice = self.choice.lock().unwrap_or_else(|e| e.into_inner());
        let new = choice.0 > *seen;
        *seen = choice.0;
        new.then(|| choice.1.clone())
    }
    /// Ends as soon as the user picks another model while a request only waits for its allowance.
    async fn better_now(&self, seen: u32, waits: &AtomicBool) {
        while !waits.load(Ordering::Relaxed) || self.newer(&mut seen.clone()).is_none() {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
    /// None: nobody has asked a model yet.
    pub fn needs(&self) -> Option<Needs> {
        *self.needs.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn pause(&self, on: bool) {
        self.paused.send_replace(on);
    }
    pub fn is_paused(&self) -> bool {
        *self.paused.borrow()
    }
    /// Counts what was used before the app was closed, too.
    pub fn used(&self, requests: u32, tokens: u64) {
        self.requests.fetch_add(requests, Ordering::Relaxed);
        self.tokens.fetch_add(tokens, Ordering::Relaxed);
    }
    pub fn so_far(&self) -> (u32, u64) {
        (self.requests.load(Ordering::Relaxed), self.tokens.load(Ordering::Relaxed))
    }
    /// The run has only so much left that it has to come to an end.
    pub fn nearly_spent(&self, spare: u32, now: i64) -> bool {
        let (requests, tokens) = self.so_far();
        (self.most_requests > 0 && requests + spare >= self.most_requests)
            || (self.most_tokens > 0 && tokens >= self.most_tokens)
            || now > self.until
    }
    /// Waits as long as the run is paused.
    pub async fn ready(&self, cancel: &CancellationToken) -> Result<(), ProviderError> {
        let mut paused = self.paused.subscribe();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(stopped()),
            _ = paused.wait_for(|p| !p) => Ok(()),
        }
    }
}

pub fn stopped() -> ProviderError {
    ProviderError::not_sent(ErrorKind::Cancelled, "Stopped.")
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub model_calls: u32,
    pub tool_calls: u32,
    pub minutes: u32,
}

/// Which tools go along. None of the fields: all of them, always.
#[derive(Debug, Default, Clone)]
pub struct Pick {
    pub text: String,
    pub mode: Mode,
    /// Groups the model asked for.
    pub opened: BTreeSet<String>,
}

/// One job for one agent.
pub struct Brief {
    pub system: String,
    /// The conversation before the question.
    pub before: Vec<Message>,
    /// It is there in full, because a model has read it like that.
    pub whole: Option<Whole>,
    /// The question, and everything that happened since.
    pub turn: Vec<Message>,
    pub scope: Scope,
    pub job: Job,
    /// What the requests are for, as shown on the Usage page.
    pub purpose: String,
    /// The user does not read along, so a broken answer can be replaced by another one.
    pub quiet: bool,
    pub offers: Vec<Offer>,
    pub pick: Option<Pick>,
    pub limits: Limits,
    /// Tokens a request may have.
    pub room: u32,
    /// Milliseconds a request may wait for an allowance.
    pub wait: i64,
    pub effort: Option<String>,
    /// Set by a tool that takes the result. Then the work is done.
    pub delivered: Option<Arc<AtomicBool>>,
    /// The first steps, if they were put away before.
    pub folded: Folded,
}

/// Where the steps of an agent are written down.
pub trait Diary: Send + Sync {
    fn note(&self, message: &Message, answer: Option<&Answer>) -> store::Result<()>;
    /// The first steps were put away. The messages themselves stay where they are.
    fn fold(&self, folded: &Folded) -> store::Result<()>;
    /// This route has read the conversation before the question and, as `turn`, the work since, exactly like this.
    fn read(&self, _b: &Brief, _offers: &[Offer], _turn: Vec<Message>, _route: &ModelRoute) {}
    /// The usual short version of a conversation that is there in full. `room`: for the instructions and what was said before
    /// the question. `summary`: what stands in from now on for everything up to this message.
    fn anew(&self, _room: u32, _summary: Option<(&str, i64)>) -> store::Result<Option<Anew>> {
        Ok(None)
    }
}

/// Who has read a conversation in full. Everybody else gets the usual short version.
#[derive(Debug, Clone)]
pub struct Whole {
    pub by: String,
    /// So many parts of the question tell what is new since.
    pub parts: usize,
}

/// A conversation as somebody gets it who has read nothing of it yet.
pub struct Anew {
    pub system: String,
    pub before: Vec<Message>,
    /// What the app writes under the question.
    pub asked: Vec<Part>,
    /// There was no room for what was said up to this message.
    pub left_out: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub text: String,
    /// Which model wrote the last answer, as "Model at Provider".
    pub route: String,
    pub route_id: String,
    pub lineage: String,
    pub model_calls: u32,
    pub tool_calls: u32,
    /// It had to stop before it was done, and why.
    pub limited: Option<String>,
    /// The answer broke off.
    pub cut: Option<ProviderError>,
}

/// Notices when a model goes in circles.
#[derive(Default)]
struct Guard {
    seen: HashMap<String, u32>,
    refused: u32,
    /// Calls in a row that could not even be started.
    bad: u32,
    /// It cannot handle the tools, and nobody else may take over.
    clumsy: bool,
    ids: HashSet<String>,
}

impl Guard {
    fn key(call: &ToolCall) -> String {
        let args =
            serde_json::from_str::<Value>(&call.arguments).map_or_else(|_| call.arguments.clone(), |v| v.to_string());
        format!("{} {}", call.name, tools::hash(args.as_bytes()))
    }

    /// The reason why the same thing is not done once more.
    fn stops(&mut self, call: &ToolCall) -> Option<String> {
        // Looking whether something has finished is what these are for.
        let most = if matches!(call.name.as_str(), "inspect_process" | "check_progress") { 12 } else { 2 };
        let count = self.seen.entry(Self::key(call)).or_default();
        *count += 1;
        if *count <= most {
            return None;
        }
        self.refused += 1;
        Some(format!(
            "Not done: you made exactly this call {} times and nothing has changed since. Try something different, or answer with what you know.",
            *count - 1
        ))
    }

    /// There was no room for the result, so it has to be asked for once more.
    fn not_shown(&mut self, call: &ToolCall) {
        if let Some(count) = self.seen.get_mut(&Self::key(call)) {
            *count = count.saturating_sub(1);
        }
    }

    fn after(&mut self, done: &Done, changed: bool) {
        if done.ok() && changed {
            // The world is different now, so asking the same again makes sense.
            self.seen.clear();
        }
        let invalid = done.failure.as_ref().is_some_and(|f| f.kind == FailureKind::Invalid);
        self.bad = if invalid { self.bad + 1 } else { 0 };
    }
}

/// How much one task may still use. As long as its plan moves on it gets all of it again with every step that is done;
/// what ends a long job then is the limit of the whole run.
struct Pace {
    /// Counted from here.
    calls: u32,
    tools: u32,
    until: i64,
    done: usize,
}

/// What went wrong while one step was asked for.
#[derive(Default)]
struct Trouble {
    /// Models that failed. The next try goes without them.
    failed: HashSet<String>,
    /// A provider found the request too long, although it should have fit.
    too_long: bool,
}

/// What is left for the conversation in a request of `room` tokens. Instructions and tools go along every time.
fn left_for(room: u32, fixed: u32, fill: f64) -> u32 {
    ((room as f64 * fill) as u32).min(room.saturating_sub(fixed + room / 20)).max(500)
}

/// How much of the room is still used after the first steps were put away. All that is left has to be read again, so the next
/// time should be far away.
const AFTER_A_CUT: f64 = 0.6;
/// Up to so many tokens nothing is put away only to save some.
const ROOMY: u32 = 8_000;

/// How long it may take to have a model write something down before the next step. On the user's own computers it takes
/// longer to read, and to stop there would make all of that be for nothing.
const NOTES_IN: Duration = Duration::from_secs(90);
const NOTES_AT_HOME: Duration = Duration::from_secs(240);
/// Tokens somebody else reads at most to write them.
const READS: u32 = 16_000;
/// Tokens that all notes about one job may take together.
const NOTES: u32 = 3_000;

/// Small models sometimes write a call down as text when no tool may be used. Every format has other marks for that, but
/// the name of the tool always follows one directly, which it does not do in a sentence.
fn calls_in_words(text: &str, tools: &[String]) -> bool {
    let called = |at: usize, name: &str| {
        let ends = !text[at + name.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_');
        ends && match text[..at].strip_suffix(['"', '\'']) {
            Some(before) => before.trim_end().ends_with([':', '=', '{']),
            None => text[..at].ends_with(['=', ':', '>', ']', '[', '.']),
        }
    };
    tools.iter().any(|name| text.match_indices(name.as_str()).any(|(at, _)| called(at, name)))
}

/// The model on one of the user's own computers that does the next step.
#[derive(Clone, Copy)]
struct Home<'a> {
    id: &'a str,
    /// Instructions and tools. Every request begins with them.
    begins: &'a ChatRequest,
    /// What it was sent for the last step. All of that it still has in front of it.
    last: Option<&'a ChatRequest>,
}

pub struct Agent<'a> {
    pub desk: &'a Arc<Desk>,
    pub control: &'a Arc<Control>,
    pub diary: &'a dyn Diary,
}

impl Agent<'_> {
    pub async fn work(&self, mut b: Brief) -> Result<Report, ProviderError> {
        let desk = self.desk;
        let own = |e: store::Error| ProviderError::not_sent(ErrorKind::UnknownProviderError, e.to_string());
        let mut report = Report::default();
        let mut guard = Guard::default();
        let time = b.limits.minutes as i64 * MINUTE;
        let mut pace = Pace { calls: 0, tools: 0, until: desk.clock.now() + time, done: finished(&plan_in(&b.turn)) };
        // How often the same step was tried with less to read, and what a model could really hold that claims more.
        let (mut smaller, mut most, mut tight) = (0, None, None::<(String, u32)>);
        let trouble: Mutex<Trouble> = Mutex::default();
        let failed = |t: &Mutex<Trouble>| t.lock().unwrap_or_else(|e| e.into_inner()).failed.clone();
        let mut seen = 0;
        let mut wrote = b.job.stay.clone();
        // Who answered last, and what it was sent for that.
        let mut sent: Option<(String, ChatRequest)> = None;
        for m in &b.turn {
            guard.ids.extend(m.tool_calls.iter().map(|c| c.id.clone()));
        }
        // Work that was cut off by a crash: first the calls that have no result yet.
        let open = open_calls(&b.turn);
        if !open.is_empty() {
            self.run_tools(&mut b, open, &mut guard, &mut report, &mut pace, true).await?;
        }
        loop {
            self.control.ready(&b.scope.cancel).await?;
            if b.delivered.as_ref().is_some_and(|d| d.load(Ordering::Relaxed)) {
                return Ok(report);
            }
            let kits = &desk.words().kits;
            let offers = match &b.pick {
                Some(p) => kits.choose(b.offers.clone(), &p.text, p.mode, &p.opened),
                None => b.offers.clone(),
            };
            let done = finished(&plan_in(&b.turn));
            if done > pace.done {
                pace =
                    Pace { calls: report.model_calls, tools: report.tool_calls, until: desk.clock.now() + time, done };
            }
            let limit = if report.model_calls - pace.calls + 1 >= b.limits.model_calls {
                Some("the limit of model calls for one task")
            } else if report.tool_calls - pace.tools >= b.limits.tool_calls && !offers.is_empty() {
                Some("the limit of tool calls for one task")
            } else if desk.clock.now() > pace.until {
                Some("the time for one task")
            } else if self.control.nearly_spent(1, desk.clock.now()) {
                Some("the limit for the whole run")
            } else if guard.refused >= 3 {
                Some("the same steps again and again")
            } else if guard.clumsy {
                Some("tool calls that were wrong again and again")
            } else {
                None
            };
            if limit.is_some() && b.turn.last().is_some_and(is_answer) {
                // There is an answer, and no room to go on with the rest of its plan.
                report.limited = limit.map(str::to_string);
                return Ok(report);
            }
            let last = limit.filter(|_| report.tool_calls > 0 || !offers.is_empty());
            let mut request = ChatRequest {
                messages: vec![Message::system(&b.system)],
                tools: offers.iter().map(Offer::spec).collect(),
                reasoning_effort: b.effort.clone(),
                ..Default::default()
            };
            let fixed = estimate_request(&request);
            let pictures = |m: &Message| m.parts.iter().any(|p| matches!(p, Part::Image { .. }));
            let pictures = b.before.iter().chain(&b.turn).any(pictures);
            let least = fixed + weight(&b.turn[..question(&b.turn)]);
            let main = b.scope.task_id.is_none();
            if main {
                let needs = Needs { tools: !offers.is_empty(), pictures, least };
                *self.control.needs.lock().unwrap_or_else(|e| e.into_inner()) = Some(needs);
            }
            if let Some(route) = self.control.newer(&mut seen) {
                // The user's word counts from here on, also for the small work around it.
                b.job.only = route.iter().cloned().collect();
                b.job.pinned = route.filter(|_| main);
                b.job.exclude.clear();
                guard.bad = 0;
                guard.clumsy = false;
                trouble.lock().unwrap_or_else(|e| e.into_inner()).failed.clear();
            }
            let handover = self.handover(&b, wrote.as_deref().filter(|_| last.is_none())).map_err(own)?;
            let mut job = Job { handover, ..b.job.clone() };
            let alone = job.pinned.is_some() || job.only.len() == 1;
            if !alone {
                job.exclude.extend(failed(&trouble));
            }
            let extra = fixed + job.handover.as_ref().map_or(0, Handover::weight);
            // Allowances may be used up since the last step, and the model that goes on may hold less.
            let home = self.at_home(&job).map_err(own)?;
            let room = |job: &Job| desk.router.room(job, !offers.is_empty(), pictures).map_err(own);
            let its = match &home {
                Some(id) => room(&Job { only: vec![id.clone()], ..job.clone() })?,
                None => None,
            };
            if let Some(room) = its.map_or_else(|| room(&job), |r| Ok(Some(r)))? {
                b.room = left_for(room, extra, desk.settings.get().context.fill);
            }
            let known = tight.as_ref().filter(|t| wrote.as_ref() == Some(&t.0)).map(|t| t.1);
            let most_now = b.room.min(most.or(known).unwrap_or(u32::MAX));
            let home = home.as_ref().filter(|_| its.is_some()).map(|id| Home {
                id,
                begins: &request,
                last: sent.as_ref().filter(|s| s.0 == *id).map(|s| &s.1),
            });
            let waiting = self.fit(&mut b, most_now, home).await.map_err(own)?;
            pace.tools += waiting.len() as u32;
            let calls = b.turn.iter().flat_map(|m| &m.tool_calls);
            calls.filter(|c| waiting.contains(&c.id)).for_each(|c| guard.not_shown(c));
            let ask = |open: &[Step]| {
                let steps: Vec<String> = open.iter().map(|s| format!("- {}", s.text)).collect();
                desk.words().texts.fill("keep_going", &[("steps", &steps.join("\n"))])
            };
            let turn = with_questions(&b.turn, with_card(&b.turn, &b.folded), ask);
            request.messages = vec![Message::system(&b.system)];
            request.messages.extend(b.before.iter().chain(&turn).cloned());
            let size = estimate_request(&request).saturating_sub(fixed);
            let this = request.clone();
            if last.is_some() && report.model_calls > 0 {
                request.messages.push(Message::user(desk.words().texts.fill("last_step", &[])));
                request.tool_choice = ToolChoice::None;
            }
            let mut order = Order::new(request, job.clone(), &b.purpose);
            order.shorter = true;
            order.run_id = b.scope.run_id.clone();
            order.task_id = b.scope.task_id.clone();
            order.conversation_id = b.scope.conversation_id.clone();
            order.wait = b.wait;
            order.quiet = b.quiet;
            order.cancel = b.scope.cancel.clone();
            self.state(&b.scope, TaskStatus::Running);
            let id = new_id("msg");
            self.tell(&b.scope, RunEvent::MessageStarted { message_id: id });
            let answered = b.turn.last().is_some_and(is_answer);
            let end = |report: Report, e: ProviderError| {
                // Only the rest of its plan could not be asked for. The answer is there.
                let stands = answered && e.kind != ErrorKind::Cancelled && !waits(&e);
                if stands { Ok(Report { cut: Some(e), ..report }) } else { Err(e) }
            };
            let mut answer = match self.say(order, &b.scope, &mut report, seen, &trouble).await {
                Ok(Some(answer)) => answer,
                Ok(None) => continue,
                Err(e) if smaller < 3 && e.kind.try_elsewhere() => {
                    smaller += 1;
                    if std::mem::take(&mut trouble.lock().unwrap_or_else(|e| e.into_inner()).too_long) {
                        // A provider may allow less than it says. Once more with less to read.
                        most = Some(size / 2);
                        continue;
                    }
                    if !alone {
                        // Whoever is left may hold less than the one that failed. With less to read the work goes on now.
                        job.exclude.extend(failed(&trouble));
                        let room = room(&job)?.map(|r| left_for(r, extra, desk.settings.get().context.fill));
                        if room.is_some_and(|r| r < size) {
                            continue;
                        }
                    }
                    return end(report, e);
                }
                Err(e) => return end(report, e),
            };
            smaller = 0;
            *trouble.lock().unwrap_or_else(|e| e.into_inner()) = Trouble::default();
            self.diary.read(&b, &offers, turn, &answer.route);
            let route = answer.route.id.clone();
            sent = Some((route.clone(), this));
            if let Some(whole) = &mut b.whole {
                whole.by.clone_from(&route);
            }
            tight = most.take().map(|m| (route.clone(), m)).or(tight.filter(|t| t.0 == route));
            wrote = Some(route);
            let message = &mut answer.response.message;
            if last.is_some() && report.model_calls > 1 {
                // It was told to use no more tools.
                message.tool_calls.clear();
                message.continuation = None;
            }
            own_ids(message, &mut guard.ids);
            report.text = message.text();
            report.route = format!("{} at {}", answer.route.name, answer.route.provider_name);
            report.route_id.clone_from(&answer.route.id);
            report.lineage.clone_from(&answer.route.lineage);
            report.cut.clone_from(&answer.cut);
            b.job.stay = Some(answer.route.id.clone());
            let calls = message.tool_calls.clone();
            self.diary.note(&answer.response.message, Some(&answer)).map_err(own)?;
            b.turn.push(answer.response.message.clone());
            if calls.is_empty() {
                let on = desk.settings.get().agents.keep_going && last.is_none() && answer.cut.is_none();
                if on && left_open(&b.turn).is_some() {
                    let reason = "Its plan still has open steps, so the model is asked to go on.";
                    self.tell(&b.scope, RunEvent::Loading { reason: reason.into() });
                    continue;
                }
                report.limited = last.map(str::to_string);
                return Ok(report);
            }
            if answer.response.finish == Finish::Length {
                self.warn(
                    &b.scope,
                    "long_call",
                    "The model's step was longer than allowed, so it may have to do it in parts.",
                );
            }
            self.run_tools(&mut b, calls, &mut guard, &mut report, &mut pace, false).await?;
            if let Some(text) = settled(&b.turn) {
                report.text = text;
                return Ok(report);
            }
            if guard.bad >= 3 && b.job.pinned.is_some() {
                // The user wants this model and no other, so it answers with what it knows.
                guard.clumsy = true;
            } else if guard.bad >= 3 {
                // This model cannot handle the tools. A stronger one takes over.
                guard.bad = 0;
                b.job.exclude.insert(answer.route.id.clone());
                b.job.stay = None;
                b.job.complexity = Complexity::High;
                let text = format!("{} keeps getting the tools wrong, so another model takes over.", answer.route.name);
                self.warn(&b.scope, "switched", &text);
            }
        }
    }

    /// The model on one of the user's own computers that does the next step, as far as anybody can know.
    fn at_home(&self, job: &Job) -> store::Result<Option<String>> {
        Ok(match job.named().or(job.stay.as_ref()) {
            Some(id) if self.desk.settings.get().context.read_once && self.desk.is_own(id)? => Some(id.clone()),
            _ => None,
        })
    }

    /// What another model is told before it carries on. Whoever has only seen the question needs nothing of the kind.
    fn handover(&self, b: &Brief, from: Option<&str>) -> store::Result<Option<Handover>> {
        let Some(from) = from.filter(|_| b.turn.len() > question(&b.turn)) else { return Ok(None) };
        let lines = self.desk.toolbox.lines(b.scope.run_id.as_deref(), b.scope.task_id.as_deref())?;
        let card = Card::of(&b.turn, &[], &lines);
        if card.is_empty() {
            return Ok(None);
        }
        let text = self.desk.words().texts.fill("take_over", &[("card", &card.words((b.room / 8).min(1_000)))]);
        Ok(Some(Handover { from: from.into(), text }))
    }

    /// Makes the work fit into `room` tokens. When it gets tight, the first steps are put away as a whole: a card and notes
    /// stand in for them. Then the oldest part of the conversation before goes. The newest step always stays. Returns its calls
    /// for whose results there was no room.
    ///
    /// `home`: the next step is done by a model on one of the user's own computers. Reading is slow there, but what such a
    /// model has read it keeps, as long as nothing in front of it changes. So nothing does while there is room. Anywhere else
    /// every step costs all of it once more, so there it gets tight at half of the room.
    async fn fit(&self, b: &mut Brief, room: u32, home: Option<Home<'_>>) -> store::Result<Vec<String>> {
        let asked = question(&b.turn);
        let first = b.folded.upto.max(asked);
        let before = |b: &Brief| weight(&b.before);
        let steps = |b: &Brief| weight(&b.turn[first..]);
        let left = |b: &Brief| room.saturating_sub(weight(&b.turn[..asked]) + estimate_text(&b.folded.text));
        let enough = |b: &Brief| if home.is_some() { left(b) } else { left(b).min((left(b) / 2).max(ROOMY)) };
        // The steps get at least half of it, however long the conversation before them is.
        let share = |b: &Brief, all: u32| all - before(b).min(all / 2);
        let fits = |b: &Brief| before(b) + steps(b) <= left(b);
        let tight = |b: &Brief| !fits(b) || (home.is_none() && steps(b) > share(b, enough(b)));
        let most = self.desk.settings.get().context.summarize_above;
        let knows = |w: &Whole| home.filter(|h| h.id == w.by);
        let stays = b.whole.as_ref().is_none_or(|w| knows(w).is_some() && before(b) <= most);
        if stays && !tight(b) {
            return Ok(vec![]);
        }
        let goal = |b: &Brief| (f64::from(enough(b)) * AFTER_A_CUT) as u32;
        if let Some(whole) = b.whole.take() {
            let home = knows(&whole);
            let room = match home {
                Some(_) => goal(b).min(most) / 2,
                None => left(b).saturating_sub(steps(b)),
            };
            self.begin_anew(b, whole.parts, room, home).await?;
        }
        let goal = goal(b);
        if if home.is_some() { before(b) + steps(b) <= goal } else { !tight(b) } {
            return Ok(vec![]);
        }
        if b.folded.silent && fits(b) {
            shorten_old(&mut b.turn[first..]);
            return Ok(vec![]);
        }
        let upto = fold_at(&b.turn, first, share(b, goal));
        if upto > first {
            let found = self.put_away(b, first, upto, home).await?;
            if found.is_none() && home.is_none() && fits(b) {
                b.folded.silent = true;
                shorten_old(&mut b.turn[first..]);
                return Ok(vec![]);
            }
            let found = self.all_notes(b, found.unwrap_or_default(), (room / 4).min(NOTES)).await;
            let (run, task) = (b.scope.run_id.as_deref(), b.scope.task_id.as_deref());
            let text = self.desk.card(&b.turn, upto, run, task, &found, room / 6)?;
            b.folded = Folded { upto, text, found, silent: false };
            self.diary.fold(&b.folded)?;
        }
        let left = left(b);
        let steps = weight(&b.turn[upto..]);
        drop_old(&mut b.before, if home.is_some() { goal.min(left) } else { left }.saturating_sub(steps));
        let left = left.saturating_sub(before(b));
        Ok(squeeze(&mut b.turn[upto..], left))
    }

    /// Tells a conversation anew that was there in full, in so many tokens. A model that has all of it in front of it sums
    /// up first what goes.
    async fn begin_anew(&self, b: &mut Brief, parts: usize, room: u32, home: Option<Home<'_>>) -> store::Result<()> {
        let room = room + estimate_text(&b.system);
        let mut anew = self.diary.anew(room, None)?;
        if let (Some(home), Some(upto)) = (home, anew.as_ref().and_then(|a| a.left_out)) {
            let all = match home.last {
                Some(last) if self.keeps(home.id)? => last.clone(),
                // Its steps for this question would be written differently, and they have nothing to do with it.
                _ => {
                    let mut all = home.begins.clone();
                    all.messages.extend(b.before.iter().cloned());
                    all
                }
            };
            let note = |reason: &str| self.tell(&b.scope, RunEvent::Loading { reason: reason.into() });
            note("Summing up the conversation so far, to make room for what comes.");
            let text = self.by_heart(b, home.id, all, 1_500, "summarize_here").await;
            note("");
            if let Some(text) = text.ok().filter(|t| !t.is_empty()) {
                anew = self.diary.anew(room, Some((&text, upto)))?;
            }
        }
        let Some(anew) = anew else { return Ok(()) };
        (b.system, b.before) = (anew.system, anew.before);
        if let Some(question) = b.turn.first_mut() {
            question.parts.truncate(question.parts.len().saturating_sub(parts));
            question.parts.extend(anew.asked);
        }
        Ok(())
    }

    /// Whether the chat format of this model leaves finished steps as they are when something is asked after them.
    fn keeps(&self, id: &str) -> store::Result<bool> {
        let view = self.desk.registry.routes(Which::One(id))?.pop();
        Ok(view.is_some_and(|v| !rewrites(&v.route.family)))
    }

    /// Has a model write down what the steps found out that are about to go. None: it did not work out. The card is right
    /// without it.
    async fn put_away(
        &self,
        b: &Brief,
        from: usize,
        upto: usize,
        home: Option<Home<'_>>,
    ) -> store::Result<Option<String>> {
        let note = |reason: &str| self.tell(&b.scope, RunEvent::Loading { reason: reason.into() });
        note("Putting the first steps away, to make room for the next ones.");
        let mut found = match home.and_then(|h| Some((h.id, h.last?))) {
            Some((id, last)) if self.keeps(id)? => self.by_heart(b, id, last.clone(), 900, "put_away_here").await,
            _ => Ok(String::new()),
        };
        if found.as_ref().map_or_else(|e| *e != ErrorKind::Cancelled, String::is_empty) {
            found = self.ask_somebody_else(b, from, upto).await;
        }
        note("");
        Ok(found.ok().filter(|t| !t.is_empty()))
    }

    /// The notes from before, and these below them. A model that had to copy the old ones each time would lose some sooner or
    /// later. So they are only written anew when all of them take more than `most` tokens.
    async fn all_notes(&self, b: &Brief, new: String, most: u32) -> String {
        let old = &b.folded.found;
        let known: HashSet<&str> = old.lines().map(str::trim).collect();
        let new: Vec<&str> = new.lines().filter(|l| l.trim().is_empty() || !known.contains(l.trim())).collect();
        let all = [old.trim(), new.join("\n").trim()].join("\n").trim().to_string();
        if estimate_text(&all) <= most {
            return all;
        }
        let words = (most / 2).to_string();
        let system = self.desk.words().texts.fill("fewer_notes", &[("goal", &goal_of(b)), ("words", &words)]);
        let request = ChatRequest {
            messages: vec![Message::system(system), Message::user(&all)],
            max_output_tokens: Some(most),
            ..Default::default()
        };
        let fewer = self.write_down(b, request, b.job.small(), None).await;
        fewer.ok().filter(|t| !t.is_empty()).unwrap_or_else(|| middle_cut(&all, most as usize * 4))
    }

    /// Asks the model that has `all` in front of it to write something down about that. It only has to read this one line.
    async fn by_heart(
        &self,
        b: &Brief,
        id: &str,
        mut all: ChatRequest,
        most: u32,
        what: &str,
    ) -> Result<String, ErrorKind> {
        all.messages.push(Message::user(self.desk.words().texts.fill(what, &[])));
        all.tool_choice = ToolChoice::None;
        all.max_output_tokens = Some(most);
        // With the same effort as its steps, because some formats begin with that. It only gets less time for it.
        all.max_thinking = Some(most / 8);
        let tools: Vec<String> = all.tools.iter().map(|t| t.name.clone()).collect();
        // In another form it would have to be read from the start, so there is no second try.
        let text = self.write_down(b, all, Job { only: vec![id.into()], ..b.job.clone() }, Some(1)).await?;
        Ok(if calls_in_words(&text, &tools) { String::new() } else { text })
    }

    /// The same by a small model that knows nothing of it. It is told what the job is, and it gets the steps in full if there
    /// is room for that, because what matters can stand in the middle of a result.
    async fn ask_somebody_else(&self, b: &Brief, from: usize, upto: usize) -> Result<String, ErrorKind> {
        let job = b.job.small();
        let Ok(Some(room)) = self.desk.router.room(&job, false, false) else { return Ok(String::new()) };
        let system = self.desk.words().texts.fill("put_away", &[("goal", &goal_of(b))]);
        let room = room.min(READS).saturating_sub(estimate_text(&system));
        let steps = self.steps(b, from, upto);
        let mut most = 24_000;
        let text = loop {
            let text = in_words(&b.folded.found, &steps, most);
            if estimate_text(&text) <= room {
                break text;
            }
            if most < 400 {
                break middle_cut(&text, room as usize * 2);
            }
            most /= 2;
        };
        let request = ChatRequest {
            messages: vec![Message::system(system), Message::user(text)],
            max_output_tokens: Some(900),
            ..Default::default()
        };
        self.write_down(b, request, job, None).await
    }

    /// These steps, with what the tools said as it was before it got shorter to make room.
    fn steps(&self, b: &Brief, from: usize, upto: usize) -> Vec<Message> {
        let mut steps = b.turn[from..upto].to_vec();
        let calls: Vec<ToolCall> = steps.iter().flat_map(|m| m.tool_calls.clone()).collect();
        for m in steps.iter_mut().filter(|m| m.role == Role::Tool && !has_to_wait(m)) {
            let Some(call) = calls.iter().find(|c| Some(&c.id) == m.tool_call_id.as_ref()) else { continue };
            let known = self.desk.toolbox.recall(call, &b.scope).ok().flatten();
            if let Some(done) = known.filter(|d| d.text.len() > m.text().len()) {
                m.parts = vec![Part::Text { text: done.text }];
            }
        }
        steps
    }

    /// One quiet request beside the work. When its time is over, what is there by then counts.
    async fn write_down(
        &self,
        b: &Brief,
        request: ChatRequest,
        job: Job,
        tries: Option<u32>,
    ) -> Result<String, ErrorKind> {
        let mut order = Order::new(request, job, "summary");
        order.tries = tries;
        order.run_id.clone_from(&b.scope.run_id);
        order.task_id.clone_from(&b.scope.task_id);
        order.conversation_id.clone_from(&b.scope.conversation_id);
        order.quiet = true;
        // It ends by itself, so that what it holds of the allowances is given back in order.
        order.cancel = b.scope.cancel.child_token();
        let (cancel, over) = (order.cancel.clone(), CancellationToken::new());
        let _bell = over.clone().drop_guard();
        let at_home = Arc::new(AtomicBool::new(false));
        let near = at_home.clone();
        tokio::spawn(async move {
            let time = async {
                tokio::time::sleep(NOTES_IN).await;
                if near.load(Ordering::Relaxed) {
                    tokio::time::sleep(NOTES_AT_HOME - NOTES_IN).await;
                }
            };
            tokio::select! {
                _ = over.cancelled() => {}
                _ = time => cancel.cancel(),
            }
        });
        let watch = |event: RunEvent| {
            if let RunEvent::RouteSelected { route_id, .. } = event {
                at_home.store(self.desk.is_own(&route_id).unwrap_or(false), Ordering::Relaxed);
            }
        };
        match self.desk.gateway.ask(order, &watch).await {
            Ok(answer) => {
                let usage = answer.response.usage;
                let tokens = usage.input_tokens.unwrap_or(0) + usage.output_tokens.unwrap_or(0);
                self.control.used(answer.attempts, tokens);
                Ok(answer.response.message.text().trim().to_string())
            }
            Err(e) => {
                tracing::info!("nothing was written down: {:?}", e.kind);
                Err(e.kind)
            }
        }
    }

    /// Asks for one answer and has it finished when it was cut off for length or by a lost connection. None: the user has
    /// picked another model while this one still had to wait.
    async fn say(
        &self,
        mut order: Order,
        scope: &Scope,
        report: &mut Report,
        seen: u32,
        trouble: &Mutex<Trouble>,
    ) -> Result<Option<Answer>, ProviderError> {
        let asked = order.request.messages.clone();
        let waits = AtomicBool::new(false);
        let watch = |event: RunEvent| {
            match &event {
                RunEvent::Waiting { .. } => {
                    waits.store(true, Ordering::Relaxed);
                    self.state(scope, TaskStatus::WaitingForQuota);
                }
                RunEvent::RouteSelected { .. } => {
                    waits.store(false, Ordering::Relaxed);
                    self.state(scope, TaskStatus::Running);
                }
                RunEvent::RouteFailed { route_id, kind, .. } => {
                    let mut trouble = trouble.lock().unwrap_or_else(|e| e.into_inner());
                    if *kind == ErrorKind::ContextTooLong {
                        trouble.too_long = true;
                    } else {
                        trouble.failed.insert(route_id.clone());
                    }
                }
                _ => {}
            }
            self.tell(scope, event);
        };
        let sink: Sink = &watch;
        let mut whole: Option<Answer> = None;
        let (choice, handover) = (order.request.tool_choice.clone(), order.job.handover.clone());
        for round in 0..4 {
            let result = tokio::select! {
                result = self.desk.gateway.ask(order.clone(), sink) => result,
                _ = self.control.better_now(seen, &waits) => return Ok(None),
            };
            let mut answer = match (result, whole.take()) {
                (Ok(answer), None) => answer,
                (Ok(next), Some(first)) => join(first, next),
                (Err(e), Some(first)) => return Ok(Some(Answer { cut: Some(e), ..first })),
                (Err(e), None) => return Err(e),
            };
            report.model_calls += 1;
            let usage = answer.response.usage;
            let tokens = usage.input_tokens.unwrap_or(0) + usage.output_tokens.unwrap_or(0);
            self.control.used(answer.attempts, tokens);
            let text = answer.response.message.text();
            let lost = answer.cut.as_ref().is_some_and(|e| e.kind != ErrorKind::Cancelled);
            if lost && answer.half_call && round < 3 && !self.control.nearly_spent(0, self.desk.clock.now()) {
                // It was about to do something. Words alone cannot be carried on from there, so the whole step is done again.
                // By whom, the pause says that the route gets for this.
                self.tell(scope, RunEvent::MessageStarted { message_id: new_id("msg") });
                order.request.messages.clone_from(&asked);
                order.request.tool_choice.clone_from(&choice);
                order.job.handover.clone_from(&handover);
                continue;
            }
            let more = (answer.response.finish == Finish::Length || lost)
                && answer.response.message.tool_calls.is_empty()
                && !text.trim().is_empty()
                && round < 3
                && !self.control.nearly_spent(0, self.desk.clock.now());
            if !more {
                return Ok(Some(answer));
            }
            if lost {
                // Another model goes on from here. One that was picked by hand gets a pause and another try.
                if order.job.pinned.is_none() {
                    order.job.exclude.insert(answer.route.id.clone());
                }
                answer.cut = None;
            } else {
                order.job.stay = Some(answer.route.id.clone());
            }
            order.request.messages.clone_from(&asked);
            order.request.messages.push(Message::assistant(text));
            order.request.messages.push(Message::user(self.desk.words().texts.fill("go_on", &[])));
            if let Some(handover) = &mut order.job.handover {
                handover.from.clone_from(&answer.route.id);
            }
            whole = Some(answer);
        }
        whole.map(Some).ok_or_else(stopped)
    }

    async fn run_tools(
        &self,
        b: &mut Brief,
        calls: Vec<ToolCall>,
        guard: &mut Guard,
        report: &mut Report,
        pace: &mut Pace,
        again: bool,
    ) -> Result<(), ProviderError> {
        self.state(&b.scope, TaskStatus::WaitingForTool);
        let own = |e: store::Error| ProviderError::not_sent(ErrorKind::UnknownProviderError, e.to_string());
        let offer = |name: &str| b.offers.iter().find(|o| o.name == name);
        // Reading can happen at the same time. Everything else waits for what came before it.
        let together = |c: &ToolCall| offer(&c.name).is_some_and(Offer::side_by_side);
        let mut results: Vec<Message> = Vec::new();
        let mut opened: Vec<String> = Vec::new();
        let mut at = 0;
        while at < calls.len() {
            let mut end = at + 1;
            while end < calls.len() && end - at < 8 && together(&calls[at]) && together(&calls[end]) {
                end += 1;
            }
            let mut texts: Vec<Option<String>> = vec![None; end - at];
            let mut names: Vec<Option<String>> = vec![None; end - at];
            let mut set: JoinSet<(usize, Done)> = JoinSet::new();
            for (i, call) in calls[at..end].iter().enumerate() {
                if again && let Some(done) = self.desk.toolbox.recall(call, &b.scope).map_err(own)? {
                    (texts[i], names[i]) = (Some(done.text), done.kept_as);
                    continue;
                }
                if b.scope.cancel.is_cancelled() {
                    texts[i] = Some("Not done: the user stopped the work here.".into());
                } else if call.name == MORE {
                    let group = serde_json::from_str::<Value>(&call.arguments).unwrap_or_default()["group"]
                        .as_str()
                        .unwrap_or("")
                        .to_string();
                    texts[i] = Some(format!("The tools of the group \"{group}\" are there from the next step on."));
                    opened.push(group);
                } else if report.tool_calls - pace.tools >= b.limits.tool_calls {
                    texts[i] = Some("Not done: the limit of tool calls for this task is reached.".into());
                } else if let Some(why) = guard.stops(call) {
                    texts[i] = Some(why);
                } else {
                    report.tool_calls += 1;
                    let (toolbox, call, scope) = (self.desk.toolbox.clone(), call.clone(), b.scope.clone());
                    set.spawn(async move { (i, toolbox.call(&call, &scope).await) });
                }
            }
            while let Some(result) = set.join_next().await {
                let Ok((i, done)) = result else { continue };
                let changed = offer(&calls[at + i].name).is_some_and(Offer::changes_something);
                guard.after(&done, changed);
                // The user's time to answer is not the agent's.
                pace.until += done.waited;
                (texts[i], names[i]) = (Some(told(&done)), done.kept_as);
            }
            for ((call, text), kept_as) in calls[at..end].iter().zip(texts).zip(names) {
                let text = text.unwrap_or_else(|| "Error: the tool broke down.".into());
                results.push(Message { kept_as, ..Message::tool(call, text) });
            }
            at = end;
        }
        if let Some(pick) = &mut b.pick {
            pick.opened.extend(opened);
        }
        for message in results {
            self.diary.note(&message, None).map_err(own)?;
            b.turn.push(message);
        }
        self.state(&b.scope, TaskStatus::Running);
        Ok(())
    }

    fn state(&self, scope: &Scope, status: TaskStatus) {
        if let Some(watch) = &scope.watch {
            watch(status);
        }
    }

    fn tell(&self, scope: &Scope, event: RunEvent) {
        self.desk.hub.publish(scope.run_id.as_deref().unwrap_or(""), scope.task_id.as_deref(), event);
    }

    fn warn(&self, scope: &Scope, code: &str, message: &str) {
        self.tell(scope, RunEvent::Warning { code: code.into(), message: message.into() });
    }
}

/// What the user wants, for somebody who only writes notes about the way there.
fn goal_of(b: &Brief) -> String {
    let said: Vec<String> = b.turn[..question(&b.turn)].iter().map(own_words).collect();
    middle_cut(&said.join("\n"), 3_000)
}

/// Steps of an agent for somebody who was not there. No result is longer than `most` letters.
fn in_words(before: &str, steps: &[Message], most: usize) -> String {
    let mut text = match before {
        "" => String::new(),
        notes => format!("Notes from before:\n{notes}\n\nThe steps after them:\n"),
    };
    // Nothing about what nobody has seen, or somebody writes down that there is nothing in it.
    let waits = waiting(steps);
    for m in steps.iter().filter(|m| !has_to_wait(m)) {
        let words = m.text();
        let said = middle_cut(words.trim(), most);
        match m.role {
            Role::Tool => {
                text.push_str(&format!("{} said: {said}\n\n", m.tool_name.as_deref().unwrap_or("The tool")));
            }
            Role::User => text.push_str(&format!("The user: {said}\n\n")),
            _ if !said.is_empty() => text.push_str(&format!("The assistant: {said}\n\n")),
            _ => {}
        }
        for c in m.tool_calls.iter().filter(|c| !waits.contains_key(c.id.as_str())) {
            text.push_str(&format!("The assistant used {} with {}\n", c.name, short(&c.arguments, 300)));
        }
    }
    text
}

/// The result as the model gets it.
fn told(done: &Done) -> String {
    match (&done.output, done.status) {
        (Some(o), ExecutionStatus::Succeeded) if o.exit_code.is_some_and(|c| c != 0) => {
            format!(
                "The program ended with the code {}, which usually means that something failed.\n{}",
                o.exit_code.unwrap_or(0),
                done.text
            )
        }
        _ if done.text.trim().is_empty() => "Done.".into(),
        _ => done.text.clone(),
    }
}

/// Calls of the last answer that have no result yet.
fn open_calls(turn: &[Message]) -> Vec<ToolCall> {
    let Some(at) = turn.iter().rposition(|m| !m.tool_calls.is_empty()) else { return vec![] };
    let answered: Vec<&String> = turn[at..].iter().filter_map(|m| m.tool_call_id.as_ref()).collect();
    turn[at].tool_calls.iter().filter(|c| !answered.contains(&&c.id)).cloned().collect()
}

/// Some providers count their calls from zero in every answer. Here each call needs a name of its own.
fn own_ids(message: &mut Message, known: &mut HashSet<String>) {
    for call in &mut message.tool_calls {
        if call.id.is_empty() || !known.insert(call.id.clone()) {
            let new = new_id("call");
            let signatures = message.continuation.as_mut().and_then(|c| c.data.get_mut("signatures"));
            if let Some(Value::Object(map)) = signatures
                && let Some(signature) = map.remove(&call.id)
            {
                map.insert(new.clone(), signature);
            }
            known.insert(new.clone());
            call.id = new;
        }
    }
}

/// The second half of an answer behind the first. Models like to repeat the last words.
fn join(first: Answer, next: Answer) -> Answer {
    let (a, b) = (first.response.message.text(), next.response.message.text());
    let mut same = 0;
    for (at, _) in b.char_indices().skip(8).take(300) {
        if a.ends_with(&b[..at]) {
            same = at;
        }
    }
    let mut out = next;
    let mut usage = first.response.usage;
    let add = |x: Option<u64>, y: Option<u64>| {
        if x.is_none() && y.is_none() { None } else { Some(x.unwrap_or(0) + y.unwrap_or(0)) }
    };
    usage.input_tokens = add(usage.input_tokens, out.response.usage.input_tokens);
    usage.output_tokens = add(usage.output_tokens, out.response.usage.output_tokens);
    out.response.usage = usage;
    out.first_token_ms = first.first_token_ms;
    out.latency_ms += first.latency_ms;
    out.response.message.parts = vec![Part::Text { text: format!("{a}{}", &b[same..]) }];
    out.response.message.continuation = None;
    out
}

#[cfg(test)]
#[path = "agent_tests.rs"]
mod tests;
