//! Sends a request to the best free route and moves on to the next one when a route fails, as long as nothing was shown yet.

use crate::form::{Form, unreadable};
use crate::local_models::{LocalModels, Ready};
use crate::pcs::{Pcs, Turn};
use crate::quota::{Hold, Outcome, Quotas};
use crate::registry::{Registry, THIS_PC};
use crate::router::{Candidate, Job, Router};
use crate::settings::Shared;
use domain::chat::{
    ChatRequest, ChatResponse, Continuation, Finish, Message, Part, ResponseFormat, Role, ToolCall, Usage,
};
use domain::clock::{MINUTE, SharedClock, local_time};
use domain::cost::{Chooser, CostClass};
use domain::error::{ErrorKind, ProviderError};
use domain::event::{Alert, ProviderEvent, RunEvent};
use domain::ids::new_id;
use domain::names::model_name;
use domain::redact::Redactor;
use domain::route::{ModelRoute, RouteStatus, Sensitivity};
use domain::task::{Complexity, Mode};
use domain::tokens::{estimate_request, estimate_text};
use providers::profile::{Auth, is_own_pc};
use providers::{Call, Client, Timeouts};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use store::{Db, params};
use tokio_util::sync::CancellationToken;

/// Where events go while an answer is being written.
pub type Sink<'a> = &'a (dyn Fn(RunEvent) + Send + Sync);

/// How long a model on the user's own computers may be silent, at least.
const AT_HOME: Duration = Duration::from_secs(15 * 60);

/// One question to a model.
#[derive(Clone)]
pub struct Order {
    pub request: ChatRequest,
    pub job: Job,
    /// What it is for, such as "chat" or "title". Shown on the Usage page.
    pub purpose: String,
    pub run_id: Option<String>,
    pub task_id: Option<String>,
    pub conversation_id: Option<String>,
    /// How long it may wait for an allowance to come back, in milliseconds.
    pub wait: i64,
    /// How often it may be sent, if not as often as the settings say. Whoever sets it wants to know what became of
    /// exactly this route, and not when some model will be free again.
    pub tries: Option<u32>,
    /// Nobody sees the text while it is written, so a broken answer can be replaced by another one.
    pub quiet: bool,
    /// Whoever asks can also ask with less text. So they are told when the models that are left hold less, instead of
    /// waiting for one that holds as much as the one that failed.
    pub shorter: bool,
    pub cancel: CancellationToken,
}

impl Order {
    pub fn new(request: ChatRequest, job: Job, purpose: &str) -> Self {
        Self {
            request,
            job,
            purpose: purpose.into(),
            run_id: None,
            task_id: None,
            conversation_id: None,
            wait: 0,
            tries: None,
            quiet: false,
            shorter: false,
            cancel: CancellationToken::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Answer {
    pub request_id: String,
    pub response: ChatResponse,
    pub route: ModelRoute,
    pub why: Value,
    pub attempts: u32,
    pub first_token_ms: Option<i64>,
    pub latency_ms: i64,
    /// The answer broke off after a part of it was already shown.
    pub cut: Option<ProviderError>,
    /// It broke off while it was about to use a tool.
    pub half_call: bool,
}

/// An answer while it is being put together.
#[derive(Default)]
struct Draft {
    text: String,
    calls: Vec<ToolCall>,
    thinking: usize,
    continuation: Option<Value>,
    usage: Usage,
    finish: Option<Finish>,
    model: Option<String>,
    /// When a model on one of the user's computers was ready to begin. The time before that says nothing about its speed.
    begun: Option<i64>,
    first_at: Option<i64>,
    /// Something says that this was not free, or that the next one will not be.
    alert: Option<Alert>,
}

/// A turn at a model on one of the user's computers. It ends with this.
enum AtHome {
    Here(Ready),
    There(Turn),
}

impl AtHome {
    /// Where the model is asked, and with which key.
    fn way(&self) -> (String, String) {
        let (address, key) = match self {
            Self::Here(ready) => (&ready.address, &ready.key),
            Self::There(turn) => (&turn.address, &turn.key),
        };
        (format!("{address}/v1"), key.clone())
    }
    /// Another computer may vanish without a word. For one here the broken connection says enough.
    async fn vanishes(&self) -> String {
        match self {
            Self::Here(_) => std::future::pending().await,
            Self::There(turn) => turn.end().await,
        }
    }
    async fn why_it_ended(&self) -> Option<String> {
        match self {
            Self::Here(ready) => ready.why_it_ended().await,
            Self::There(turn) => turn.why_it_ended().await,
        }
    }
}

/// A request that brought no answer.
struct Lost {
    error: ProviderError,
    usage: Usage,
    /// The provider had started to work on it.
    touched: bool,
    alert: Option<Alert>,
}

pub struct Gateway {
    db: Arc<Db>,
    clock: SharedClock,
    settings: Shared,
    registry: Arc<Registry>,
    quotas: Arc<Quotas>,
    router: Arc<Router>,
    redactor: Arc<Redactor>,
    client: Client,
    local: Arc<LocalModels>,
    pcs: Arc<Pcs>,
    /// Routes that need the steps of a job in another form than usual, as learned since the app was started.
    forms: Mutex<HashMap<String, Form>>,
}

impl Gateway {
    pub fn new(
        db: Arc<Db>,
        clock: SharedClock,
        settings: Shared,
        registry: Arc<Registry>,
        quotas: Arc<Quotas>,
        router: Arc<Router>,
        redactor: Arc<Redactor>,
        client: Client,
        local: Arc<LocalModels>,
        pcs: Arc<Pcs>,
    ) -> Self {
        Self { db, clock, settings, registry, quotas, router, redactor, client, local, pcs, forms: Mutex::default() }
    }

    pub async fn ask(&self, mut order: Order, sink: Sink<'_>) -> Result<Answer, ProviderError> {
        let own = |e: store::Error| ProviderError::not_sent(ErrorKind::UnknownProviderError, e.to_string());
        if self.stays_home(&order).map_err(own)? {
            order.job.sensitivity = Sensitivity::Home;
        }
        let most = order.tries.unwrap_or_else(|| self.settings.get().routing.max_attempts);
        let give_up_at = self.clock.now() + order.wait;
        let mut attempts = 0;
        let mut last: Option<ProviderError> = None;
        let mut told: Option<Option<i64>> = None;
        let mut refused = false;
        loop {
            if order.cancel.is_cancelled() {
                return Err(cancelled());
            }
            order.job.patience = (give_up_at - self.clock.now()).max(0);
            // Without the internet every cloud fails, so the last try is made on the user's own computers.
            order.job.home_now = attempts > 0 && attempts + 1 >= most;
            let decision = self.router.decide(&order.request, &order.job).map_err(own)?;
            let mut chosen: Option<(Candidate, Hold)> = None;
            for candidate in &decision.candidates {
                // Another request may have taken the last of an allowance since it was compared.
                let held = self
                    .quotas
                    .try_hold(&candidate.view.route, &candidate.need, &candidate.view.route.id, 25 * MINUTE)
                    .map_err(own)?;
                if let Ok(hold) = held {
                    chosen = Some((candidate.clone(), hold));
                    break;
                }
            }
            let Some((candidate, hold)) = chosen else {
                let now = self.clock.now();
                // Candidates without a hold mean that somebody else was faster: look again at once.
                let chance =
                    if decision.candidates.is_empty() { decision.next_chance() } else { Some(Some(now + 200)) };
                let worth_it = match chance {
                    Some(None) => now < give_up_at,
                    Some(Some(at)) => at <= give_up_at,
                    None => false,
                };
                // A short pause is better than leaving something out, and a long one is worse.
                let soon = worth_it && chance.flatten().is_none_or(|at| at - now <= MINUTE);
                if order.shorter
                    && !soon
                    && (1..most).contains(&attempts)
                    && decision.rejected.iter().any(|r| r.too_long)
                {
                    let why = "The model that failed held more text than the ones that are left.";
                    return Err(ProviderError::not_sent(ErrorKind::ContextTooLong, why));
                }
                if !worth_it || attempts >= most {
                    // The real error says more than "nothing is left".
                    return Err(last
                        .filter(|_| chance.is_none() || attempts >= most || order.tries.is_some())
                        .unwrap_or_else(|| decision.refusal(now)));
                }
                let at = chance.flatten();
                if told.is_none_or(|t| t.zip(at).is_none_or(|(a, b)| (a - b).abs() > 3_000) && t != at) {
                    let reason = match at {
                        Some(t) if t - now > 60_000 => {
                            format!("Waiting for a free allowance to come back at {}.", local_time(t, now))
                        }
                        Some(_) => "Waiting a moment for a free allowance to come back.".into(),
                        None => "Waiting for another request to finish.".into(),
                    };
                    sink(RunEvent::Waiting { reason, until: at });
                    told = Some(at);
                }
                // Never one long sleep: another request may finish early and give its hold back.
                let pause = at.map_or(400, |t| (t - now).clamp(50, 5_000)) as u64;
                tokio::select! {
                    _ = order.cancel.cancelled() => return Err(cancelled()),
                    _ = tokio::time::sleep(Duration::from_millis(pause)) => {}
                }
                continue;
            };
            attempts += 1;
            told = None;
            let route = candidate.view.route.clone();
            sink(RunEvent::RouteSelected {
                route_id: route.id.clone(),
                provider: route.provider_name.clone(),
                model: route.name.clone(),
                why: candidate.why.clone(),
            });
            let why = decision.summary(&candidate);
            match self.attempt(&order, &candidate, &hold, &why, sink).await {
                Ok(mut answer) => {
                    answer.attempts = attempts;
                    return Ok(answer);
                }
                Err(error) => {
                    if error.kind == ErrorKind::Cancelled {
                        return Err(error);
                    }
                    sink(RunEvent::RouteFailed {
                        route_id: route.id.clone(),
                        kind: error.kind,
                        message: error.message.clone(),
                    });
                    if attempts < most && self.other_form(&route.id, &order.request, &error) {
                        last = Some(error);
                        continue;
                    }
                    // An outage only rests the route, so that a single route gets another try after its pause.
                    if !error.kind.try_again() && !matches!(error.kind, ErrorKind::RateLimited) {
                        order.job.exclude.insert(route.id.clone());
                    }
                    // This app writes its requests itself, so a refusal says more about the provider than about the request,
                    // and one other model is asked. Another program has to know what was wrong with its own.
                    let once = error.kind == ErrorKind::InvalidRequest && !refused && order.purpose != "api";
                    refused |= once;
                    if !(error.kind.try_elsewhere() || once) || attempts >= most {
                        return Err(error);
                    }
                    last = Some(error);
                }
            }
        }
    }

    /// A conversation that has used private notes never leaves the user's computers, whoever asks in its name.
    fn stays_home(&self, order: &Order) -> store::Result<bool> {
        let Some(id) = &order.conversation_id else { return Ok(false) };
        let sql = "SELECT at_home FROM conversations WHERE id = ?1";
        self.db.read(|c| Ok(store::optional(c.prepare_cached(sql)?.query_row([id], |r| r.get(0)))?.unwrap_or(false)))
    }

    /// Has the steps of a job written down in another way for a server that could not read them. False: that is not it.
    fn other_form(&self, route_id: &str, request: &ChatRequest, error: &ProviderError) -> bool {
        if error.kind != ErrorKind::InvalidRequest || !unreadable(request, error, false) {
            return false;
        }
        let mut forms = self.forms.lock().unwrap_or_else(|e| e.into_inner());
        let next = Form::after(forms.get(route_id).copied(), error);
        match next {
            Some(form) => forms.insert(route_id.into(), form),
            // It was about something else, so nothing was learned.
            None => forms.remove(route_id),
        };
        tracing::info!(route = %route_id, "refuses the steps as they are; next: {next:?}");
        next.is_some()
    }

    fn form(&self, route_id: &str) -> Option<Form> {
        self.forms.lock().unwrap_or_else(|e| e.into_inner()).get(route_id).copied()
    }

    /// Exactly what would be sent to the best route for this order, without the key. Nothing is sent and nothing is held.
    pub fn preview(&self, order: &Order) -> Result<Value, ProviderError> {
        let own = |e: store::Error| ProviderError::not_sent(ErrorKind::UnknownProviderError, e.to_string());
        let decision = self.router.decide(&order.request, &order.job).map_err(own)?;
        let Some(candidate) = decision.candidates.first() else {
            return Err(decision.refusal(self.clock.now()));
        };
        let route = &candidate.view.route;
        let endpoint = self.registry.endpoint(&route.provider_id).map_err(own)?;
        let request = prepare(&order.request, &order.job, candidate, self.form(&route.id));
        let call =
            Call { endpoint: &endpoint, key: None, model: &route.upstream_id, request: &request, extra: &route.extra };
        let to = match route.provider_id.as_str() {
            THIS_PC => "llama.cpp on this computer".into(),
            id if is_own_pc(id) => format!("llama.cpp on {}", route.provider_name),
            _ => endpoint.base_url.clone(),
        };
        Ok(json!({ "to": to, "model": route.upstream_id, "body": self.redactor.clean_json(&providers::body(&call)) }))
    }

    fn timeouts(&self, route: &ModelRoute) -> Timeouts {
        let network = &self.settings.get().network;
        // At home nobody stands in a queue. A model there first has to be loaded, and it reads a long text in silence.
        let least = if route.class == CostClass::OwnComputer { AT_HOME } else { Duration::ZERO };
        Timeouts {
            first: Duration::from_secs(network.first_answer_seconds as u64).max(least),
            idle: Duration::from_secs(network.silence_seconds as u64).max(least),
            ..Timeouts::default()
        }
    }

    async fn attempt(
        &self,
        order: &Order,
        candidate: &Candidate,
        hold: &Hold,
        why: &Value,
        sink: Sink<'_>,
    ) -> Result<Answer, ProviderError> {
        let route = &candidate.view.route;
        let started = self.clock.now();
        let request_id = new_id("req");
        let request = prepare(&order.request, &order.job, candidate, self.form(&route.id));
        let words = self.settings.get().data.log_words;
        tracing::debug!(request = %request_id, route = %route.id, tokens = estimate_request(&request), "asks");
        if words {
            for m in &request.messages {
                tracing::info!(request = %request_id, "{:?} says: {}", m.role, m.text());
            }
        }
        let mut draft = Draft::default();
        let result = match self.begin(&request_id, order, candidate, why, started) {
            Ok(()) => self.receive(order, route, &request, &mut draft, sink).await,
            Err(e) => Err(ProviderError::not_sent(ErrorKind::UnknownProviderError, e.to_string())),
        };
        let result = result.map_err(|mut e| {
            e.message = self.redactor.clean(&e.message);
            if unreadable(&request, &e, route.class == CostClass::OwnComputer) {
                e.kind = ErrorKind::InvalidRequest;
            }
            e
        });
        let begun = draft.begun.unwrap_or(started);
        let latency_ms = self.clock.now() - begun;
        let first_token_ms = draft.first_at.map(|t| t - begun);
        let calling = !draft.calls.is_empty();
        let whole = self.finish(order, candidate, &request, draft, result);
        let (response, cut, alert) = match whole {
            Ok(done) => done,
            Err(lost) => {
                let Lost { error, usage, touched, alert } = *lost;
                let outcome = if !error.reached {
                    Outcome::NotSent
                } else if touched || error.status.is_none() {
                    // Silence is no refusal: the provider may have read everything and thought about it for minutes.
                    Outcome::Used(&usage)
                } else {
                    Outcome::Rejected
                };
                self.quietly(self.quotas.settle(hold, outcome));
                self.raise(route, alert, sink);
                if error.kind != ErrorKind::Cancelled {
                    self.quietly(self.registry.note_failure(route, &error, !request.tools.is_empty()));
                }
                let status = if error.kind == ErrorKind::Cancelled { "cancelled" } else { "failed" };
                // The provider's own words may quote the question.
                let said = if words { error.message.as_str() } else { "" };
                tracing::info!(request = %request_id, route = %route.id, ms = latency_ms, answer = ?error.status, "{status}, {:?} {said}", error.kind);
                self.quietly(self.end(&request_id, status, &usage, first_token_ms, latency_ms, Some(&error)));
                return Err(error);
            }
        };
        self.quietly(self.quotas.settle(hold, Outcome::Used(&response.usage)));
        self.raise(route, alert, sink);
        let broken = response.message.tool_calls.iter().any(|c| serde_json::from_str::<Value>(&c.arguments).is_err());
        let (status, error) = match &cut {
            Some(e) if e.kind == ErrorKind::Cancelled => ("cancelled", Some(e.clone())),
            Some(e) => {
                self.quietly(self.registry.note_failure(route, e, false));
                ("partial", Some(e.clone()))
            }
            None if broken => (
                "partial",
                Some(ProviderError::new(
                    ErrorKind::InvalidToolCall,
                    "The arguments of a tool call were not valid JSON.",
                )),
            ),
            None => ("succeeded", None),
        };
        if cut.is_none() {
            let calibration = response.usage.input_tokens.map(|n| {
                let mut c = candidate.view.state.calibration;
                c.learn(estimate_request(&request), n);
                c
            });
            self.quietly(self.registry.note_success(&route.id, started, calibration));
        }
        self.quietly(self.end(&request_id, status, &response.usage, first_token_ms, latency_ms, error.as_ref()));
        sink(RunEvent::UsageReported { usage: response.usage });
        let (read, written) = (response.usage.input_tokens, response.usage.output_tokens);
        tracing::debug!(request = %request_id, ms = latency_ms, ?read, ?written, "{status}");
        if words {
            tracing::info!(request = %request_id, "{} answers: {}", route.name, response.message.text());
        }
        Ok(Answer {
            request_id,
            response,
            route: route.clone(),
            why: why.clone(),
            attempts: 1,
            first_token_ms,
            latency_ms,
            half_call: calling && cut.is_some(),
            cut,
        })
    }

    /// Free has to mean free: one sign that it was not, and nothing goes there again until the user has looked at it.
    fn raise(&self, route: &ModelRoute, alert: Option<Alert>, sink: Sink<'_>) {
        let Some(Alert { why, account }) = alert else { return };
        self.quietly(if account {
            self.registry.found_money(&route.account_id, &why)
        } else {
            self.registry.suspend(route, &why)
        });
        let what = if account { "Nothing there is used until you have looked at it." } else { "The model is paused." };
        sink(RunEvent::Warning { code: "charged".into(), message: format!("{why} {what}") });
    }

    /// The model that answered, if it is another one than the one that was asked and its answers could be charged.
    fn other_model(&self, candidate: &Candidate, answered: Option<String>) -> Option<String> {
        let route = &candidate.view.route;
        let family = |name: &str| model_name(name).family;
        let name = answered.filter(|n| !n.trim().is_empty() && !candidate.view.also_called.contains(n))?;
        if family(&name) == route.family {
            return None;
        }
        // Without a key nobody sends a bill, and without money nobody takes any.
        let bills = self.registry.profile(&route.provider_id).is_ok_and(|p| p.auth != Auth::None);
        let free = self.registry.is_free_there(&route.account_id, &family(&name)).unwrap_or(false);
        if bills && candidate.view.could_be_charged() && !free {
            self.quietly(self.registry.note_other_name(&route.id, &name));
            return Some(name);
        }
        None
    }

    /// Sends the request and has the answer read into `draft`. A model on one of the user's computers is loaded first.
    async fn receive(
        &self,
        order: &Order,
        route: &ModelRoute,
        request: &ChatRequest,
        draft: &mut Draft,
        sink: Sink<'_>,
    ) -> Result<(), ProviderError> {
        let own = |e: store::Error| ProviderError::not_sent(ErrorKind::UnknownProviderError, e.to_string());
        let mut endpoint = self.registry.endpoint(&route.provider_id).map_err(own)?;
        let mut key = self.registry.key(&route.account_id).map_err(own)?;
        // Held until the answer is complete, so that the model stays in memory and has the time for it.
        let mut at_home = None;
        if is_own_pc(&route.provider_id) {
            let said = AtomicBool::new(false);
            let told = |why: &str| {
                said.store(true, Ordering::Relaxed);
                sink(RunEvent::Loading { reason: why.into() });
            };
            let model = &route.upstream_id;
            let ready = match route.provider_id.as_str() {
                THIS_PC => AtHome::Here(self.local.ready(model, &order.cancel, &told).await?),
                pc => AtHome::There(self.pcs.ready(pc, model, &order.cancel, &told).await?),
            };
            if said.into_inner() {
                sink(RunEvent::Loading { reason: String::new() });
            }
            let (address, its_key) = ready.way();
            endpoint.base_url = address;
            endpoint.auth = Auth::Bearer;
            key = Some(its_key);
            draft.begun = Some(self.clock.now());
            at_home = Some(ready);
        }
        let client = self.client.with_timeouts(self.timeouts(route));
        let call =
            Call { endpoint: &endpoint, key: key.as_deref(), model: &route.upstream_id, request, extra: &route.extra };
        let result = {
            let gone = async {
                match &at_home {
                    Some(turn) => turn.vanishes().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                biased;
                result = self.read(&client, &call, route, &order.cancel, draft, sink) => result,
                why = gone => Err(ProviderError::new(ErrorKind::LocalModelFailed, why)),
            }
        };
        match (result, at_home) {
            (Err(e), Some(ready)) if e.kind.is_outage() => match ready.why_it_ended().await {
                Some(message) => Err(ProviderError { kind: ErrorKind::LocalModelFailed, message, ..e }),
                None => Err(e),
            },
            (result, _) => result,
        }
    }

    /// Reads the answer piece by piece into `draft`.
    async fn read(
        &self,
        client: &Client,
        call: &Call<'_>,
        route: &ModelRoute,
        cancel: &CancellationToken,
        draft: &mut Draft,
        sink: Sink<'_>,
    ) -> Result<(), ProviderError> {
        let mut stream = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(cancelled()),
            stream = client.chat(call) => stream?,
        };
        loop {
            let event = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(cancelled()),
                event = stream.next() => event,
            };
            let Some(event) = event else { return Ok(()) };
            let event = event?;
            if !matches!(event, ProviderEvent::Accepted { .. } | ProviderEvent::Model(_)) && draft.first_at.is_none() {
                draft.first_at = Some(self.clock.now());
            }
            match event {
                ProviderEvent::Accepted { report, alarm } => {
                    self.quietly(self.quotas.report(route, &report));
                    draft.alert = alarm;
                }
                ProviderEvent::Model(name) => draft.model = Some(name),
                ProviderEvent::Text(text) => {
                    draft.text.push_str(&text);
                    sink(RunEvent::TextDelta { text });
                }
                ProviderEvent::Thinking { chars } => {
                    draft.thinking += chars;
                    sink(RunEvent::Thinking { chars });
                }
                ProviderEvent::ToolStart { id, name, .. } => {
                    sink(RunEvent::ToolCallStarted { call_id: id.clone(), name: name.clone() });
                    draft.calls.push(ToolCall { id, name, arguments: String::new() });
                }
                ProviderEvent::ToolArguments { index, delta } => {
                    if let Some(call) = draft.calls.get_mut(index) {
                        call.arguments.push_str(&delta);
                        sink(RunEvent::ToolArgumentDelta { call_id: call.id.clone(), delta });
                    }
                }
                ProviderEvent::Continuation(data) => draft.continuation = Some(data),
                ProviderEvent::Usage(usage) => draft.usage.merge(usage),
                ProviderEvent::Finish(finish) => draft.finish = Some(finish),
            }
        }
    }

    /// Decides whether what arrived is an answer. An error comes with the usage and whether the provider did any work.
    fn finish(
        &self,
        order: &Order,
        candidate: &Candidate,
        request: &ChatRequest,
        mut draft: Draft,
        result: Result<(), ProviderError>,
    ) -> Result<(ChatResponse, Option<ProviderError>, Option<Alert>), Box<Lost>> {
        let route = &candidate.view.route;
        let touched = draft.first_at.is_some();
        let shown = !order.quiet && !draft.text.trim().is_empty();
        let paid = draft.usage.cost_usd.filter(|c| *c > 0.0);
        let sign = |why: String| Alert { why, account: false };
        if draft.alert.is_none() {
            draft.alert =
                paid.map(|usd| sign(format!("{} reports a price of ${usd} for this answer.", route.provider_name)));
        }
        if draft.alert.is_none()
            && let Some(name) = self.other_model(candidate, draft.model.clone())
        {
            let why =
                format!("{} let {name} answer instead of {}, which may cost money.", route.provider_name, route.name);
            draft.alert = Some(sign(why));
        }
        if draft.alert.is_some() && self.agreed_to_pay(order, candidate) {
            draft.alert = None;
        }
        if touched && !draft.usage.is_known() && result.is_err() {
            // The provider never got to say what it used. Guess on the high side, but not the whole plan for three words.
            let written = estimate_text(&draft.text) as u64
                + draft.calls.iter().map(|c| estimate_text(&c.arguments) as u64).sum::<u64>()
                + draft.thinking as u64 / 3;
            draft.usage.input_tokens = draft.usage.input_tokens.or(Some(candidate.input as u64));
            draft.usage.output_tokens =
                draft.usage.output_tokens.or(Some((written * 2 + 400).min(candidate.max_output as u64)));
        }
        let finish = draft.finish.unwrap_or(Finish::Unknown);
        let empty = draft.text.trim().is_empty() && draft.calls.is_empty();
        let error = match result {
            Err(e) => Some(e),
            Ok(()) if empty && finish == Finish::Refused => {
                Some(ProviderError::new(ErrorKind::Refused, "The model declined to answer."))
            }
            Ok(()) if empty && finish == Finish::Length => Some(ProviderError::new(
                ErrorKind::EmptyAnswer,
                "The model used its whole answer for thinking and wrote nothing.",
            )),
            Ok(()) if empty => Some(ProviderError::new(ErrorKind::EmptyAnswer, "The model sent an empty answer.")),
            Ok(()) => None,
        };
        if let Some(e) = &error
            && !shown
        {
            return Err(Box::new(Lost { error: e.clone(), usage: draft.usage, touched, alert: draft.alert }));
        }
        if error.is_some() {
            // Half a tool call must never run.
            draft.calls.clear();
            draft.continuation = None;
        }
        for call in &mut draft.calls {
            if call.arguments.trim().is_empty() {
                call.arguments = "{}".into();
            }
        }
        let mut message =
            Message::assistant(if request.response_format.is_some() { bare_json(&draft.text) } else { draft.text });
        message.tool_calls = draft.calls;
        message.continuation = draft.continuation.map(|data| Continuation {
            provider: route.provider_id.clone(),
            model: route.upstream_id.clone(),
            data,
        });
        let finish = if message.tool_calls.is_empty() || finish == Finish::Length { finish } else { Finish::ToolCalls };
        let other = draft.model.filter(|m| model_name(m).family != route.family);
        Ok((ChatResponse { message, finish, usage: draft.usage, upstream_model: other }, error, draft.alert))
    }

    /// Who left strict free mode and picked a model by hand that is not proven to be free knows that it may cost money.
    /// Any other charge is a surprise.
    fn agreed_to_pay(&self, order: &Order, candidate: &Candidate) -> bool {
        order.job.pinned.is_some()
            && !self.settings.get().cost.strict_free
            && self.registry.verdict(&candidate.view, Chooser::Router).status != RouteStatus::Eligible
    }

    fn begin(&self, id: &str, order: &Order, candidate: &Candidate, why: &Value, now: i64) -> store::Result<()> {
        let route = &candidate.view.route;
        self.db.write(|tx| {
            tx.prepare_cached(
                "INSERT INTO model_requests(id, run_id, task_id, conversation_id, route_id, provider_id, account_id, upstream_id, canonical_id, purpose, kind, status,
                   simulated, estimated_input, max_output, why_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'running', ?12, ?13, ?14, ?15, ?16)",
            )?
            .execute(params![
                id,
                order.run_id,
                order.task_id,
                order.conversation_id,
                route.id,
                route.provider_id,
                route.account_id,
                route.upstream_id,
                route.canonical_id,
                order.purpose,
                order.job.kind.as_str(),
                route.simulated,
                candidate.input,
                candidate.max_output,
                why.to_string(),
                now
            ])?;
            Ok(())
        })
    }

    fn end(
        &self,
        id: &str,
        status: &str,
        usage: &Usage,
        first: Option<i64>,
        latency: i64,
        error: Option<&ProviderError>,
    ) -> store::Result<()> {
        let known = match (usage.input_tokens, usage.output_tokens) {
            (Some(_), Some(_)) if status == "succeeded" => "reported",
            (None, None) => "unknown",
            _ => "partial",
        };
        self.db.write(|tx| {
            tx.prepare_cached(
                "UPDATE model_requests SET status = ?2, input_tokens = ?3, output_tokens = ?4, reasoning_tokens = ?5, cached_tokens = ?6, request_units = ?7, cost_usd = ?8,
                   usage_status = ?9, first_token_ms = ?10, latency_ms = ?11, error_kind = ?12, error_message = ?13, completed_at = ?14 WHERE id = ?1",
            )?
            .execute(params![
                id,
                status,
                usage.input_tokens.map(|n| n as i64),
                usage.output_tokens.map(|n| n as i64),
                usage.reasoning_tokens.map(|n| n as i64),
                usage.cached_tokens.map(|n| n as i64),
                usage.request_units,
                usage.cost_usd,
                known,
                first,
                latency,
                error.map(|e| serde_json::to_value(e.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()),
                error.map(|e| &e.message),
                self.clock.now()
            ])?;
            Ok(())
        })
    }

    /// Bookkeeping that fails must not take a finished answer away from the user, but it must not go unseen either.
    fn quietly<T>(&self, result: store::Result<T>) {
        if let Err(e) = result {
            tracing::error!("bookkeeping: {e}");
        }
    }

    /// Requests that were running when the app was closed.
    pub fn recover(&self) -> store::Result<usize> {
        self.db.write(|tx| {
            Ok(tx.execute("UPDATE model_requests SET status = 'failed', error_kind = 'stream_interrupted', error_message = 'The app was closed.', completed_at = ?1 WHERE status = 'running'", [self.clock.now()])?)
        })
    }
}

fn cancelled() -> ProviderError {
    ProviderError::new(ErrorKind::Cancelled, "Stopped.")
}

const LEVELS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// The nearest level the model knows; of two equally near ones the lower.
fn nearest(wanted: &str, known: &[String]) -> Option<String> {
    let place = |level: &str| LEVELS.iter().position(|l| *l == level.to_ascii_lowercase());
    let target = place(wanted)? as i64;
    known
        .iter()
        .filter_map(|k| Some(((place(k)? as i64 - target).abs(), place(k)?, k)))
        .min()
        .map(|(_, _, k)| k.clone())
}

/// The request as this one route can take it.
fn prepare(request: &ChatRequest, job: &Job, candidate: &Candidate, form: Option<Form>) -> ChatRequest {
    let route = &candidate.view.route;
    let mut out = request.clone();
    out.max_output_tokens = Some(candidate.max_output);
    let effort = out.reasoning_effort.take().unwrap_or_else(|| {
        let level = match (job.mode, job.complexity) {
            (Mode::Instant, _) => "minimal",
            (_, Complexity::Low) => "low",
            (_, Complexity::Medium) => "medium",
            (_, Complexity::High) => "high",
        };
        level.into()
    });
    out.reasoning_effort = nearest(&effort, &route.caps.reasoning_levels);
    // Small models can think in circles until nothing is left for the answer. At least half of it always is.
    let share = match effort.to_ascii_lowercase().as_str() {
        "none" | "minimal" => 16,
        "low" => 8,
        "medium" => 4,
        _ => 2,
    };
    let thinks = route.caps.reasoning == Some(true) && out.reasoning_effort.as_deref() != Some("none");
    let wanted = out.max_thinking.map(|n| n.min(candidate.max_output / 2));
    out.max_thinking = thinks.then(|| wanted.unwrap_or(candidate.max_output / share));
    if let Some(ResponseFormat::Schema { schema, .. }) = &out.response_format
        && route.caps.structured_output != Some(true)
    {
        // The model only promises to write JSON, so the shape is described in words and checked by whoever asked.
        let words = format!("Answer with one JSON object that fits this JSON Schema, and nothing else:\n{schema}");
        out.response_format = Some(ResponseFormat::Json);
        match out.messages.iter_mut().find(|m| m.role == Role::System) {
            Some(system) => system.parts.push(Part::Text { text: words }),
            None => out.messages.insert(0, Message::system(words)),
        }
    }
    if let Some(h) = job.handover.as_ref().filter(|h| h.from != route.id) {
        out.messages.push(Message::user(&h.text));
    }
    if let Some(form) = form {
        form.write(&mut out.messages, route);
    }
    for field in &route.refuses {
        match field.as_str() {
            "temperature" => out.temperature = None,
            "top_p" => out.top_p = None,
            "stop" => out.stop.clear(),
            "seed" => out.seed = None,
            "reasoning_effort" => out.reasoning_effort = None,
            "response_format" => out.response_format = None,
            _ => {}
        }
    }
    out
}

/// Models like to wrap JSON in a code block or a sentence.
pub fn bare_json(text: &str) -> String {
    let trimmed = text.trim();
    if serde_json::from_str::<Value>(trimmed).is_ok() {
        return trimmed.to_string();
    }
    for (open, close) in [('{', '}'), ('[', ']')] {
        if let (Some(a), Some(b)) = (trimmed.find(open), trimmed.rfind(close))
            && a < b
            && serde_json::from_str::<Value>(&trimmed[a..=b]).is_ok()
        {
            return trimmed[a..=b].to_string();
        }
    }
    text.to_string()
}

#[cfg(test)]
#[path = "gateway_tests.rs"]
mod tests;
