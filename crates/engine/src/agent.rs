//! One agent at work: asks a model, runs the tools it wants, and goes on until there is an answer or a limit is reached.
//! Every finished step is written down first, so that the work can go on from there after a crash.

use crate::context::{shorten, tighten, weight};
use crate::desk::Desk;
use crate::gateway::{Answer, Order, Sink};
use crate::kits::MORE;
use crate::router::Job;
use crate::toolbox::{Done, Offer, Scope};
use domain::chat::{ChatRequest, Finish, Message, Part, Role, ToolCall, ToolChoice};
use domain::clock::MINUTE;
use domain::error::{ErrorKind, ProviderError};
use domain::event::RunEvent;
use domain::ids::new_id;
use domain::task::{Complexity, ExecutionStatus, Mode, TaskStatus};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tools::FailureKind;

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
        }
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
#[derive(Default, Clone)]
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
}

/// Where the steps of an agent are written down.
pub trait Diary: Send + Sync {
    fn note(&self, message: &Message, answer: Option<&Answer>) -> store::Result<()>;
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

    fn after(&mut self, done: &Done, changed: bool) {
        if done.ok() && changed {
            // The world is different now, so asking the same again makes sense.
            self.seen.clear();
        }
        let invalid = done.failure.as_ref().is_some_and(|f| f.kind == FailureKind::Invalid);
        self.bad = if invalid { self.bad + 1 } else { 0 };
    }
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
        let mut deadline = desk.clock.now() + b.limits.minutes as i64 * MINUTE;
        let (mut smaller, mut most) = (0, u32::MAX);
        for m in &b.turn {
            guard.ids.extend(m.tool_calls.iter().map(|c| c.id.clone()));
        }
        // Work that was cut off by a crash: first the calls that have no result yet.
        let open = open_calls(&b.turn);
        if !open.is_empty() {
            self.run_tools(&mut b, open, &mut guard, &mut report, &mut deadline, true).await?;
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
            let limit = if report.model_calls + 1 >= b.limits.model_calls {
                Some("the limit of model calls for one task")
            } else if report.tool_calls >= b.limits.tool_calls && !offers.is_empty() {
                Some("the limit of tool calls for one task")
            } else if desk.clock.now() > deadline {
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
            let last = limit.filter(|_| report.tool_calls > 0 || !offers.is_empty());
            // Allowances may be used up since the last step, and the model that goes on may hold less.
            let pictures = |m: &Message| m.parts.iter().any(|p| matches!(p, Part::Image { .. }));
            let pictures = b.before.iter().chain(&b.turn).any(pictures);
            if let Some(room) = desk.router.room(&b.job, !offers.is_empty(), pictures).map_err(own)? {
                b.room = (room as f64 * desk.settings.get().context.fill) as u32;
            }
            tighten(&mut b.before, &mut b.turn, b.room.min(most));
            let mut request = ChatRequest {
                messages: Vec::with_capacity(b.before.len() + b.turn.len() + 2),
                tools: offers.iter().map(Offer::spec).collect(),
                reasoning_effort: b.effort.clone(),
                ..Default::default()
            };
            request.messages.push(Message::system(&b.system));
            request.messages.extend(b.before.iter().chain(&b.turn).cloned());
            if last.is_some() && report.model_calls > 0 {
                request.messages.push(Message::user(desk.words().texts.fill("last_step", &[])));
                request.tool_choice = ToolChoice::None;
            }
            let mut order = Order::new(request, b.job.clone(), &b.purpose);
            order.run_id = b.scope.run_id.clone();
            order.task_id = b.scope.task_id.clone();
            order.conversation_id = b.scope.conversation_id.clone();
            order.wait = b.wait;
            order.quiet = b.quiet;
            order.cancel = b.scope.cancel.clone();
            self.state(&b.scope, TaskStatus::Running);
            let id = new_id("msg");
            self.tell(&b.scope, RunEvent::MessageStarted { message_id: id });
            let mut answer = match self.say(order, &b.scope, &mut report).await {
                Ok(answer) => answer,
                Err(e) if e.kind == ErrorKind::ContextTooLong && smaller < 2 => {
                    // The provider allows less than it says. Once more with less to read.
                    smaller += 1;
                    most = (weight(&b.before) + weight(&b.turn)) / 2;
                    let upto = b.turn.len().saturating_sub(1);
                    b.turn[..upto].iter_mut().filter(|m| m.role == Role::Tool).for_each(|m| shorten(m, 800));
                    continue;
                }
                Err(e) => return Err(e),
            };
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
            self.run_tools(&mut b, calls, &mut guard, &mut report, &mut deadline, false).await?;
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

    /// Asks for one answer and has it finished when it was cut off for length or by a lost connection.
    async fn say(&self, mut order: Order, scope: &Scope, report: &mut Report) -> Result<Answer, ProviderError> {
        let asked = order.request.messages.clone();
        let watch = |event: RunEvent| {
            match &event {
                RunEvent::Waiting { .. } => self.state(scope, TaskStatus::WaitingForQuota),
                RunEvent::RouteSelected { .. } => self.state(scope, TaskStatus::Running),
                _ => {}
            }
            self.tell(scope, event);
        };
        let sink: Sink = &watch;
        let mut whole: Option<Answer> = None;
        for round in 0..4 {
            let result = self.desk.gateway.ask(order.clone(), sink).await;
            let mut answer = match (result, whole.take()) {
                (Ok(answer), None) => answer,
                (Ok(next), Some(first)) => join(first, next),
                (Err(e), Some(first)) => return Ok(Answer { cut: Some(e), ..first }),
                (Err(e), None) => return Err(e),
            };
            report.model_calls += 1;
            let usage = answer.response.usage;
            let tokens = usage.input_tokens.unwrap_or(0) + usage.output_tokens.unwrap_or(0);
            self.control.used(answer.attempts, tokens);
            let text = answer.response.message.text();
            let lost = answer.cut.as_ref().is_some_and(|e| e.kind != ErrorKind::Cancelled);
            let more = (answer.response.finish == Finish::Length || lost)
                && answer.response.message.tool_calls.is_empty()
                && !text.trim().is_empty()
                && round < 3
                && !self.control.nearly_spent(0, self.desk.clock.now());
            if !more {
                return Ok(answer);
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
            // Only words are missing, and a tool would start something new.
            order.request.tool_choice = ToolChoice::None;
            whole = Some(answer);
        }
        whole.ok_or_else(stopped)
    }

    async fn run_tools(
        &self,
        b: &mut Brief,
        calls: Vec<ToolCall>,
        guard: &mut Guard,
        report: &mut Report,
        deadline: &mut i64,
        again: bool,
    ) -> Result<(), ProviderError> {
        self.state(&b.scope, TaskStatus::WaitingForTool);
        let own = |e: store::Error| ProviderError::not_sent(ErrorKind::UnknownProviderError, e.to_string());
        let offer = |name: &str| b.offers.iter().find(|o| o.name == name);
        // Reading can happen at the same time. Everything else waits for what came before it.
        let together = |c: &ToolCall| offer(&c.name).is_some_and(Offer::side_by_side);
        let mut results: Vec<(ToolCall, String)> = Vec::new();
        let mut opened: Vec<String> = Vec::new();
        let mut at = 0;
        while at < calls.len() {
            let mut end = at + 1;
            while end < calls.len() && end - at < 8 && together(&calls[at]) && together(&calls[end]) {
                end += 1;
            }
            let mut texts: Vec<Option<String>> = vec![None; end - at];
            let mut set: JoinSet<(usize, Done)> = JoinSet::new();
            for (i, call) in calls[at..end].iter().enumerate() {
                if again && let Some(done) = self.desk.toolbox.recall(call, &b.scope).map_err(own)? {
                    texts[i] = Some(done.text);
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
                } else if report.tool_calls >= b.limits.tool_calls {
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
                *deadline += done.waited;
                texts[i] = Some(told(&done));
            }
            for (call, text) in calls[at..end].iter().zip(texts) {
                results.push((call.clone(), text.unwrap_or_else(|| "Error: the tool broke down.".into())));
            }
            at = end;
        }
        if let Some(pick) = &mut b.pick {
            pick.opened.extend(opened);
        }
        for (call, text) in results {
            let message = Message::tool(&call, text);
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
