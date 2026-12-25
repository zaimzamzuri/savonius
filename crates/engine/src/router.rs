//! Picks the route for a request. First every reason why a route cannot take it, then a score for the rest.
//! No model is asked, the same facts always give the same choice, and every choice can be explained.

use crate::agent::Needs;
use crate::classify::classify;
use crate::priors::prior;
use crate::quota::{Level, Quotas, Refusal, amount};
use crate::registry::{Account, PRACTICE, Registry, RouteView, Which};
use crate::settings::{Pcs, Settings, Shared};
use domain::caps::{Modality, Requirements};
use domain::chat::{ChatRequest, Message, Part, ToolSpec};
use domain::clock::{DAY, MINUTE, SharedClock, local_time};
use domain::cost::{Chooser, CostClass};
use domain::error::{ErrorKind, ProviderError};
use domain::names::model_name;
use domain::quota::{Metric, Need};
use domain::route::Sensitivity;
use domain::task::{Complexity, Mode, TaskKind};
use domain::tokens::{estimate_request, estimate_text};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use store::{Db, Result};

/// Rather wait this long for a free cloud model than load one into the memory of this computer.
const SOON: i64 = MINUTE;
/// Small work in between may use a scarce allowance as long as more than this part of it is left. The rest belongs to the
/// user's questions.
pub const SPARE: f64 = 0.5;

/// What the router has to know about a request besides its words.
#[derive(Debug, Clone, Default)]
pub struct Job {
    pub kind: TaskKind,
    pub complexity: Complexity,
    pub mode: Mode,
    pub sensitivity: Sensitivity,
    /// The user picked exactly this route. Nothing else is used in its place.
    pub pinned: Option<String>,
    /// Only these routes, by the usual rules. For a program that asks for one model by name, and for everything that is
    /// done around a chat whose model the user picked: they may trust that provider and no other.
    pub only: Vec<String>,
    /// Routes that already failed at this request.
    pub exclude: HashSet<String>,
    /// Lines of models that already had their say. Another line is taken if there is one.
    pub other_than: Vec<String>,
    /// Small helper work, such as a title. It never touches a rationed model.
    pub background: bool,
    /// The route that answered the step before. Staying there lets the provider reuse what it has already read.
    pub stay: Option<String>,
    /// Tokens the answer should have room for, as far as the limits allow it at all. Rather wait a minute than get less.
    pub least_output: u32,
    /// Lists of the project, which come before the general ones.
    pub prefer: Vec<String>,
    pub avoid: Vec<String>,
    /// How long it can wait for an allowance to come back, in milliseconds.
    pub patience: i64,
    /// The cloud had its chances with this request. Now the user's own computers come first.
    pub home_now: bool,
    /// What another model than the one that did the work so far is told before it carries on.
    pub handover: Option<Handover>,
}

#[derive(Debug, Clone)]
pub struct Handover {
    /// The route that did the last step.
    pub from: String,
    pub text: String,
}

impl Handover {
    /// Tokens it adds to a request to another route.
    pub fn weight(&self) -> u32 {
        estimate_text(&self.text) + 8
    }
}

impl Job {
    /// Reads kind and difficulty out of the request itself.
    pub fn of(request: &ChatRequest, mode: Mode) -> Self {
        let (mut kind, mut complexity) = classify(request);
        match mode {
            Mode::Instant => complexity = complexity.min(Complexity::Medium),
            Mode::Coding if matches!(kind, TaskKind::Chat | TaskKind::Reasoning) => kind = TaskKind::Coding,
            Mode::DeepWork | Mode::Consensus => complexity = Complexity::High,
            _ => {}
        }
        Self { kind, complexity, mode, ..Default::default() }
    }

    /// The one route that may do this, if there is only one.
    pub fn named(&self) -> Option<&String> {
        self.pinned.as_ref().or(self.only.first().filter(|_| self.only.len() == 1))
    }

    /// A small piece of work around this one, such as a summary. Its words may go exactly where those of this one may.
    pub fn small(&self) -> Self {
        let only: Vec<String> = self.pinned.iter().chain(&self.only).cloned().collect();
        Self {
            kind: TaskKind::Extraction,
            complexity: Complexity::Low,
            mode: Mode::Instant,
            background: only.is_empty(),
            sensitivity: self.sensitivity,
            avoid: self.avoid.clone(),
            only,
            ..Default::default()
        }
    }
}

/// Every side of a route, from 0 to 1.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Parts {
    pub capability: f64,
    pub quota: f64,
    pub reliability: f64,
    pub speed: f64,
    pub context: f64,
}

/// Something that moved the score, with the points it took away or added.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    pub text: String,
    pub points: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Candidate {
    pub view: RouteView,
    pub score: f64,
    pub parts: Parts,
    pub notes: Vec<Note>,
    /// Tokens the request is expected to take.
    pub input: u32,
    /// The most the model may write, so that the request stays inside every allowance.
    pub max_output: u32,
    #[serde(skip)]
    pub need: Need,
    pub why: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Rejected {
    pub route_id: String,
    pub name: String,
    pub provider: String,
    pub reasons: Vec<String>,
    /// It could take the request later without anybody doing anything.
    pub later: bool,
    /// It could take a shorter one.
    pub too_long: bool,
    /// It would be asked if the request wanted something else. All others are out whatever is asked.
    pub unable: bool,
    pub at: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Decision {
    pub kind: TaskKind,
    pub complexity: Complexity,
    /// Best first.
    pub candidates: Vec<Candidate>,
    pub rejected: Vec<Rejected>,
    /// No account is connected at all, not even the practice one.
    pub nothing_connected: bool,
    /// Accounts are there, but none of them has a free model.
    pub nothing_free: bool,
}

impl Decision {
    /// The moment the next route gets free, if one will. Some(None): soon, when another request has finished.
    pub fn next_chance(&self) -> Option<Option<i64>> {
        let later: Vec<Option<i64>> = self.rejected.iter().filter(|r| r.later).map(|r| r.at).collect();
        if later.iter().any(Option::is_none) { Some(None) } else { later.into_iter().min() }
    }

    /// Why nothing can take the request, as an error that tells the user what to do.
    pub fn refusal(&self, now: i64) -> ProviderError {
        if self.nothing_connected {
            return ProviderError::not_sent(
                ErrorKind::AccountNotEligible,
                "No provider is connected yet. Connect one on the Providers page; it takes a free API key.",
            );
        }
        if self.nothing_free {
            return ProviderError::not_sent(
                ErrorKind::AccountNotEligible,
                "None of your providers has a free model right now. The Models page says why. You can connect another one on the Providers page.",
            );
        }
        if let Some(at) = self.next_chance() {
            let soonest = self.rejected.iter().filter(|r| r.later).min_by_key(|r| r.at.unwrap_or(0));
            let who =
                soonest.map(|r| format!("{} at {}: {}", r.name, r.provider, r.reasons.join(" "))).unwrap_or_default();
            let when = at.map_or(String::new(), |t| format!(" It can go on at {}.", local_time(t, now)));
            let mut error = ProviderError::not_sent(
                ErrorKind::QuotaExhausted,
                format!("Every free model that fits is busy or used up right now.{when} The first one back is {who}"),
            );
            error.retry_at = at;
            return error;
        }
        // Whoever asked can do something about the length. So that counts more than what is wrong with the others.
        let long = self.rejected.iter().any(|r| r.too_long);
        let mut count: BTreeMap<&str, usize> = BTreeMap::new();
        for reason in self.rejected.iter().filter(|r| r.too_long || !long).filter_map(|r| r.reasons.first()) {
            *count.entry(reason).or_default() += 1;
        }
        let mut reasons: Vec<(usize, &str)> = count.into_iter().map(|(r, n)| (n, r)).collect();
        reasons.sort_by(|a, b| b.cmp(a));
        let list: Vec<String> = reasons.iter().take(3).map(|(n, r)| format!("{r} ({n}×)")).collect();
        let unable = self.rejected.iter().any(|r| r.unable);
        let message = if let [only] = self.rejected.as_slice() {
            let what = if long || unable { "take this" } else { "be asked now" };
            format!("{} at {} cannot {what}. {}", only.name, only.provider, only.reasons.join(" "))
        } else if long {
            format!(
                "This is too long for all of your free models that could take it. The usual reason: {}",
                list.join("; ")
            )
        } else if unable {
            format!("None of your free models can take this. The usual reason: {}", list.join("; "))
        } else {
            format!("None of your free models can be asked now. The usual reason: {}", list.join("; "))
        };
        let kind = match () {
            _ if long => ErrorKind::ContextTooLong,
            _ if unable => ErrorKind::UnsupportedCapability,
            _ => ErrorKind::AccountNotEligible,
        };
        ProviderError::not_sent(kind, message)
    }

    /// The short version that is kept with the request, for "Why this model?".
    pub fn summary(&self, chosen: &Candidate) -> Value {
        let others: Vec<Value> = self
            .candidates
            .iter()
            .filter(|c| c.view.route.id != chosen.view.route.id)
            .take(6)
            .map(|c| json!({ "name": c.view.route.name, "provider": c.view.route.provider_name, "score": round(c.score) }))
            .collect();
        let left_out: Vec<Value> = self
            .rejected
            .iter()
            .take(12)
            .map(|r| json!({ "name": r.name, "provider": r.provider, "why": r.reasons.first(), "at": r.at }))
            .collect();
        json!({
            "kind": self.kind, "complexity": self.complexity, "why": chosen.why, "score": round(chosen.score),
            "parts": { "capability": round(chosen.parts.capability), "quota": round(chosen.parts.quota), "reliability": round(chosen.parts.reliability),
                       "speed": round(chosen.parts.speed), "context": round(chosen.parts.context) },
            "notes": chosen.notes, "others": others, "left_out": left_out, "left_out_count": self.rejected.len(),
        })
    }
}

fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// How a route did lately.
#[derive(Debug, Clone, Copy, Default)]
struct Record {
    tried: f64,
    good: f64,
    broken_calls: f64,
    timed: f64,
    first_ms: f64,
    tokens_per_second: f64,
}

pub struct Router {
    db: Arc<Db>,
    clock: SharedClock,
    settings: Shared,
    registry: Arc<Registry>,
    quotas: Arc<Quotas>,
}

impl Router {
    pub fn new(
        db: Arc<Db>,
        clock: SharedClock,
        settings: Shared,
        registry: Arc<Registry>,
        quotas: Arc<Quotas>,
    ) -> Self {
        Self { db, clock, settings, registry, quotas }
    }

    pub fn decide(&self, request: &ChatRequest, job: &Job) -> Result<Decision> {
        let settings = self.settings.get();
        let mut out = Decision { kind: job.kind, complexity: job.complexity, ..Default::default() };
        let views = match &job.pinned {
            Some(id) => self.registry.routes(Which::One(id))?,
            None => self.registry.routes(Which::NotPaid)?,
        };
        if views.is_empty() {
            if job.pinned.is_none() {
                let accounts = self.registry.accounts()?;
                // The models on this computer are an account that stays when the last of them is deleted.
                let is_there = |a: &Account| a.id != PRACTICE && self.registry.profile(&a.provider_id).is_ok();
                out.nothing_free = accounts.iter().any(is_there);
                out.nothing_connected = !out.nothing_free;
            } else {
                out.rejected.push(Rejected {
                    route_id: String::new(),
                    name: "The model you chose".into(),
                    provider: "this provider".into(),
                    reasons: vec!["It is no longer in the list. Choose another one or \"Automatic\".".into()],
                    ..Default::default()
                });
            }
            return Ok(out);
        }
        let real = views.iter().any(|v| !v.route.simulated);
        // Somebody asked for exactly this, so lists and habits do not count.
        let named = job.pinned.is_some() || !job.only.is_empty();
        // The user said who does this kind of work.
        let work = if job.background { Pcs::SMALL } else { job.kind.as_str() };
        let place = settings.pcs.work.get(work).filter(|_| !named);
        let guess = estimate_request(request);
        let (records, evidence) = (self.records()?, self.evidence()?);
        let under_way = self.quotas.under_way()?;
        let mut by_wish: Vec<Candidate> = Vec::new();
        // Fine routes that something speaks against. They are used when nothing else is left.
        let mut second_choice: Vec<Candidate> = Vec::new();
        // The user's own computers, unless they are compared with everything else.
        let mut at_home: Vec<Candidate> = Vec::new();
        let when_home = settings.routing.own_computers.as_str();
        for view in views {
            if !job.only.is_empty() && !job.only.contains(&view.route.id) {
                continue;
            }
            let mut no = Rejected {
                route_id: view.route.id.clone(),
                name: view.route.name.clone(),
                provider: view.route.provider_name.clone(),
                ..Default::default()
            };
            let chooser = if job.pinned.is_some() { Chooser::Person } else { Chooser::Router };
            let verdict = self.registry.verdict(&view, chooser);
            // Something is only worth waiting for when time is the only thing in the way.
            let mut lasting = !verdict.reasons.is_empty() && !verdict.later;
            no.at = verdict.at;
            no.reasons = verdict.reasons;
            if job.exclude.contains(&view.route.id) {
                no.reasons.push("Already tried for this request.".into());
                lasting = true;
            }
            let route = &view.route;
            if route.simulated && real && !named {
                no.reasons.push("Practice only answers while no real provider is connected.".into());
                lasting = true;
            }
            let avoided = on_list_of(&settings.routing.avoid, route).or_else(|| on_list_of(&job.avoid, route));
            if !named && avoided.is_some() {
                no.reasons.push("On your list of models to leave alone.".into());
                lasting = true;
            }
            let own = route.class == CostClass::OwnComputer;
            let chosen = place.is_some_and(|p| *p == route.provider_id || *p == route.id);
            if own && !named && !chosen && when_home == "never" {
                no.reasons
                    .push("Your own computers only answer when you pick them (Settings > Choosing models).".into());
                lasting = true;
            }
            if view.asleep && job.background && !chosen {
                no.reasons.push("Not loaded into memory for such a small task.".into());
                lasting = true;
            }
            if let Some(why) = job.sensitivity.refuses(route) {
                no.reasons.push(format!("Privacy: {why}."));
                lasting = true;
            }
            let more = job.handover.as_ref().filter(|h| h.from != route.id).map_or(0, Handover::weight);
            let input = view.state.calibration.apply(guess + more);
            let floor = request.max_output_tokens.unwrap_or(1_024).min(if route.caps.reasoning == Some(true) {
                2_048
            } else {
                1_024
            });
            let needs = Requirements {
                tools: !request.tools.is_empty(),
                structured_output: request.response_format.is_some(),
                modalities: request.modalities(),
                input_tokens: input,
                min_output: floor,
            };
            let able = !lasting
                && Requirements { input_tokens: 0, min_output: 0, ..needs.clone() }.missing(&route.caps).is_empty();
            for missing in needs.missing(&route.caps) {
                no.reasons.push(sentence(&missing));
                no.unable |= !lasting;
                lasting = true;
                no.too_long = able;
            }
            // The rest costs database reads, which are wasted on a route that is out anyway.
            if lasting {
                out.rejected.push(no);
                continue;
            }
            let levels = self.quotas.levels(route)?;
            let max_output = room(&view, request, job, &settings, input, floor, &levels);
            let need = need(request, route.request_weight, input, max_output);
            if let Some(refusal) = self.quotas.check(route, &need)? {
                no.reasons.push(refusal.message().to_string());
                no.at = no.at.max(refusal.at());
                lasting = matches!(refusal, Refusal::Never { .. });
                // More tokens at once than the whole allowance has.
                (no.too_long, no.unable) = (lasting, lasting);
            }
            if !no.reasons.is_empty() {
                no.later = !lasting;
                out.rejected.push(no);
                continue;
            }
            let record = records.get(&route.id).copied().unwrap_or_default();
            let writes = under_way.get(&route.account_id).copied().unwrap_or(0);
            let mut candidate = score(view, job, &settings, input, max_output, need, &levels, record, &evidence);
            if own && writes > 0 {
                // Work that goes on at the same time spreads over the user's computers by this.
                let points = -0.15 * f64::from(writes.min(3));
                candidate.score += points;
                candidate.notes.push(Note { text: "Another answer is being written there.".into(), points });
            }
            let route = &candidate.view.route;
            if let Some(place) = on_list_of(&job.prefer, route).or_else(|| on_list_of(&settings.routing.prefer, route))
            {
                let points = 0.08 / (place + 1) as f64;
                candidate.score += points;
                candidate.notes.push(Note { text: "On your list of favourites.".into(), points });
            }
            if job.stay.as_ref() == Some(&candidate.view.route.id) {
                candidate.score += 0.06;
                candidate.notes.push(Note { text: "Already at work on this.".into(), points: 0.06 });
            }
            let route = &candidate.view.route;
            let scarce = prior(&route.family).scarce && !own;
            let left = Level::least_left(&levels);
            if chosen {
                candidate.why = format!("You chose it for this. {}", candidate.why);
                by_wish.push(candidate);
            } else if scarce && job.background && left <= SPARE {
                out.rejected.push(Rejected { reasons: vec!["Saved for harder tasks.".into()], ..no });
            } else if scarce && job.background {
                candidate.why = format!(
                    "{} It is normally saved for hard tasks, but nothing smaller is free right now and most of its allowance is left.",
                    candidate.why
                );
                second_choice.push(candidate);
            } else if scarce && left <= settings.routing.reserve && job.complexity != Complexity::High && !named {
                candidate.why = format!(
                    "{} It is normally saved for hard tasks, but nothing else is free right now.",
                    candidate.why
                );
                second_choice.push(candidate);
            } else if job.other_than.contains(&route.lineage) {
                candidate.why = format!("{} No other line of models is free right now.", candidate.why);
                second_choice.push(candidate);
            } else if own && when_home != "mixed" {
                at_home.push(candidate);
            } else {
                out.candidates.push(candidate);
            }
        }
        for list in [&mut by_wish, &mut out.candidates, &mut at_home, &mut second_choice] {
            list.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.view.route.id.cmp(&b.view.route.id)));
        }
        let kept_back = |list: Vec<Candidate>, why: &str| -> Vec<Rejected> {
            let no = |c: Candidate| Rejected {
                route_id: c.view.route.id,
                name: c.view.route.name,
                provider: c.view.route.provider_name,
                reasons: vec![why.into()],
                ..Default::default()
            };
            list.into_iter().map(no).collect()
        };
        let soon = self.clock.now() + job.patience.min(SOON);
        let home_first = when_home == "first" || job.home_now;
        if !home_first && !out.candidates.is_empty() {
            out.rejected
                .extend(kept_back(at_home, "Kept back: free cloud models come first (Settings > Choosing models)."));
        } else if !home_first
            && at_home.iter().all(|c| c.view.asleep)
            && out.rejected.iter().any(|r| r.later && r.at.is_some_and(|at| at <= soon))
        {
            // By the time a model is loaded, the cloud would have answered.
            out.rejected.extend(kept_back(at_home, "Not loaded: a free cloud model is back in a moment."));
        } else {
            at_home.append(&mut out.candidates);
            out.candidates = at_home;
        }
        if out.candidates.is_empty() {
            out.candidates = second_choice;
        } else {
            out.rejected.extend(kept_back(second_choice, "Kept back: other models can do this as well."));
        }
        // Everybody else takes over when it cannot do it.
        out.candidates.splice(0..0, by_wish);
        Ok(out)
    }

    /// Why this route could not take over a job with such needs, in words. None: it could. A short pause does not count.
    pub fn cannot_take_over(&self, route_id: &str, sensitivity: Sensitivity, needs: Needs) -> Result<Option<String>> {
        // Some room on top, or it could not do a single step. A letter and a space are a token.
        let mut message = Message::user("a ".repeat(needs.least as usize + 1_000));
        if needs.pictures {
            message.parts.push(Part::Image { mime: "image/png".into(), data: String::new() });
        }
        let tool = ToolSpec { name: "-".into(), description: String::new(), parameters: Value::Null };
        let tools = if needs.tools { vec![tool] } else { vec![] };
        let request = ChatRequest { messages: vec![message], tools, ..Default::default() };
        let decision =
            self.decide(&request, &Job { pinned: Some(route_id.into()), sensitivity, ..Default::default() })?;
        let soon = self.clock.now() + SOON;
        let no = decision.rejected.iter().find(|r| !(r.later && r.at.is_some_and(|at| at <= soon)));
        Ok(no
            .filter(|_| decision.candidates.is_empty())
            .map(|r| format!("{} cannot go on with this. {}", r.name, r.reasons.join(" "))))
    }

    /// The longest request, in tokens as this app guesses them, that one of the free models could take for such a job.
    /// Where the user has said who does it, that one counts, or it would be passed over as soon as the text is longer.
    /// Models that have to rest for longer only count when no other could take it now. None: no model could, however
    /// short it is.
    pub fn room(&self, job: &Job, tools: bool, pictures: bool) -> Result<Option<u32>> {
        let settings = self.settings.get();
        let soon = self.clock.now() + SOON;
        let when_home = settings.routing.own_computers.as_str();
        let views = match &job.pinned {
            Some(id) => self.registry.routes(Which::One(id))?,
            None => self.registry.routes(Which::NotPaid)?,
        };
        let real = views.iter().any(|v| !v.route.simulated);
        let named = job.pinned.is_some() || !job.only.is_empty();
        let work = if job.background { Pcs::SMALL } else { job.kind.as_str() };
        let place = settings.pcs.work.get(work).filter(|_| !named);
        let (mut wish, mut now, mut home, mut later) = (None, None, None, None);
        for view in views.iter().filter(|v| job.only.is_empty() || job.only.contains(&v.route.id)) {
            let route = &view.route;
            let own = route.class == CostClass::OwnComputer;
            let chosen = place.is_some_and(|p| *p == route.provider_id || *p == route.id);
            let chooser = if job.pinned.is_some() { Chooser::Person } else { Chooser::Router };
            let verdict = self.registry.verdict(view, chooser);
            let out = (!verdict.reasons.is_empty() && !verdict.later)
                || job.exclude.contains(&route.id)
                || (view.asleep && job.background && !chosen)
                || (!named
                    && (route.simulated && real
                        || own && !chosen && when_home == "never"
                        || on_list_of(&settings.routing.avoid, route).is_some()
                        || on_list_of(&job.avoid, route).is_some()))
                || job.sensitivity.refuses(route).is_some()
                || (tools && route.caps.tools != Some(true))
                || (pictures && !route.caps.input.contains(&Modality::Image));
            if out {
                continue;
            }
            let window = route.caps.context_window.unwrap_or(32_000);
            // In a small window the answer must not take the place of the question.
            let answer = settings.context.answer_tokens.min(route.caps.max_output.unwrap_or(u32::MAX)).min(window / 4);
            let window = window - answer;
            // A limit per minute or day also limits a single request.
            let limits = route.constraints.iter().filter(|c| c.metric.is_tokens() && c.metric != Metric::TokensOutput);
            let room = limits
                .filter_map(|c| c.limit)
                .fold(window, |room, limit| room.min((limit as u32).saturating_sub(answer.min(limit as u32 / 4))));
            let measure = view.state.calibration.apply(10_000) as f64 / 10_000.0;
            let small = Need { units: route.request_weight, ..Need::tokens(1_000, 500) };
            let rests = match self.quotas.check(route, &small)? {
                None => false,
                Some(Refusal::Later { at, .. }) => at.is_some_and(|at| at > soon),
                Some(Refusal::Never { .. }) => true,
            };
            // One that rests because it failed may fail again, and work that has grown to its size fits nobody else.
            let rests = rests || (verdict.later && (view.state.failures > 0 || verdict.at.is_none_or(|at| at > soon)));
            let most = match () {
                _ if rests => &mut later,
                _ if chosen => &mut wish,
                _ if own && when_home == "last" => &mut home,
                _ => &mut now,
            };
            *most = (*most).max(Some((room as f64 / measure) as u32));
        }
        Ok(wish.or(now).or(home).or(later))
    }

    /// The last two weeks, without what says nothing about the route: used-up allowances, bad requests, the Stop button.
    fn records(&self) -> Result<HashMap<String, Record>> {
        let since = self.clock.now() - 14 * DAY;
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT route_id, count(*), sum(status = 'succeeded'), sum(error_kind IS 'invalid_tool_call'),
                   sum(status = 'succeeded' AND coalesce(latency_ms, 0) > 0),
                   coalesce(avg(CASE WHEN status = 'succeeded' THEN coalesce(first_token_ms, latency_ms) END), 0.0),
                   coalesce(avg(CASE WHEN status = 'succeeded' AND output_tokens > 0 THEN output_tokens * 1000.0 / max(latency_ms - coalesce(first_token_ms, 0), 50) END), 0.0)
                 FROM model_requests WHERE created_at > ?1 AND status IN ('succeeded', 'partial', 'failed')
                   AND coalesce(error_kind, '') NOT IN ('rate_limited', 'quota_exhausted', 'invalid_request', 'context_too_long', 'payment_required', 'paid_route_blocked', 'authentication_failed')
                 GROUP BY route_id",
            )?;
            let rows = s.query_map([since], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Record { tried: r.get(1)?, good: r.get(2)?, broken_calls: r.get(3)?, timed: r.get(4)?, first_ms: r.get(5)?, tokens_per_second: r.get(6)? },
                ))
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// What the tests of the last three months say. Only the newest version of a test counts.
    fn evidence(&self) -> Result<Evidence> {
        let since = self.clock.now() - 90 * DAY;
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT route_id, canonical_id, kind, benchmark_id, benchmark_version, count(*), avg(score) FROM benchmark_results
                 WHERE created_at > ?1 AND simulated = 0 GROUP BY route_id, canonical_id, kind, benchmark_id, benchmark_version",
            )?;
            let rows = s.query_map([since], |r| {
                Ok((
                    (r.get::<_, String>(0)?, model_name(&r.get::<_, String>(1)?).family, r.get::<_, String>(2)?),
                    (r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, f64>(5)?, r.get::<_, f64>(6)?),
                ))
            })?;
            let rows: Vec<_> = rows.collect::<std::result::Result<_, _>>()?;
            let mut newest: HashMap<&str, i64> = HashMap::new();
            for (_, (test, version, ..)) in &rows {
                let known = newest.entry(test).or_default();
                *known = (*known).max(*version);
            }
            let mut out = Evidence::default();
            for ((route, family, kind), (test, version, times, average)) in &rows {
                if newest.get(test.as_str()) != Some(version) {
                    continue;
                }
                // The same question again says a little more, but never as much as another question.
                let weight = (1.0 + (times - 1.0) / 4.0).min(2.0);
                out.routes.entry((route.clone(), kind.clone())).or_default().add(weight, weight * average, 1);
                out.families.entry((family.clone(), kind.clone())).or_default().add(weight, weight * average, 1);
            }
            Ok(out)
        })
    }

    /// The same for many routes and every kind of task, with one look at the results. Give route ids and families.
    pub fn opinions<'a>(&self, routes: impl Iterator<Item = (&'a str, &'a str)>) -> Result<HashMap<String, Value>> {
        let (settings, evidence) = (self.settings.get(), self.evidence()?);
        let of = |route: &str, family: &str| -> Value {
            let marks = TaskKind::ALL.iter().map(|kind| {
                let o = opinion(route, family, *kind, &settings, &evidence);
                let value = json!({ "mark": round(o.mark), "source": o.source, "tests": o.tests, "measured": round(o.measured) });
                (kind.as_str().to_string(), value)
            });
            Value::Object(marks.collect())
        };
        Ok(routes.map(|(r, f)| (r.to_string(), of(r, f))).collect())
    }

    /// What is thought of a route at a kind of task.
    pub fn opinion(&self, route: &str, family: &str, kind: TaskKind) -> Result<Opinion> {
        Ok(opinion(route, family, kind, &self.settings.get(), &self.evidence()?))
    }
}

/// How much some test results count, their sum, and how many tests that were.
#[derive(Debug, Clone, Copy, Default)]
struct Sum {
    weight: f64,
    points: f64,
    tests: u32,
}

impl Sum {
    fn add(&mut self, weight: f64, points: f64, tests: u32) {
        self.weight += weight;
        self.points += points;
        self.tests += tests;
    }
}

/// By route or family, and by kind of task.
#[derive(Default)]
struct Evidence {
    routes: HashMap<(String, String), Sum>,
    families: HashMap<(String, String), Sum>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opinion {
    /// From 0 to 1.
    pub mark: f64,
    pub source: &'static str,
    pub tests: u32,
    /// How much of the mark was measured, from 0 (all guessed) to 1.
    pub measured: f64,
}

pub(crate) fn on_list_of(list: &[String], route: &domain::route::ModelRoute) -> Option<usize> {
    list.iter().position(|x| [&route.provider_id, &route.family, &route.lineage, &route.id].contains(&x))
}

fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    format!("{first}{}.", letters.as_str())
}

/// The most the model may write. Small limits per minute count what may be written as if it were,
/// so asking for too much would keep the request out although it fits.
fn room(
    view: &RouteView,
    request: &ChatRequest,
    job: &Job,
    settings: &Settings,
    input: u32,
    floor: u32,
    levels: &[Level],
) -> u32 {
    let route = &view.route;
    let counted = levels.iter().any(|l| l.metric.is_tokens() && l.metric != Metric::TokensInput);
    let usual = settings.context.answer_tokens;
    let wanted = request.max_output_tokens.unwrap_or(match (counted, job.complexity) {
        // Without a token limit there is no reason to cut an answer short.
        (false, _) => usual.saturating_mul(8),
        (true, Complexity::Low) => usual,
        (true, Complexity::Medium) => usual.saturating_mul(2),
        (true, Complexity::High) => usual.saturating_mul(4),
    });
    let window = route.caps.context_window.unwrap_or(u32::MAX).saturating_sub(input);
    let most = wanted.min(route.caps.max_output.unwrap_or(u32::MAX)).min(window).max(1);
    let fits = |level: &Level, amount: Option<f64>| -> Option<u32> {
        let c = route
            .constraints
            .iter()
            .find(|c| c.metric == level.metric && c.window == level.window && c.scope == level.scope)?;
        let w = c.weights.unwrap_or_default();
        let taken = if level.metric == Metric::TokensTotal { input as f64 * w.input.max(w.cached) } else { 0.0 };
        let amount = amount?;
        (w.output > 0.0).then(|| ((amount - taken) / w.output).max(0.0) as u32)
    };
    let of = |pick: fn(&Level) -> Option<f64>| {
        let limits = levels
            .iter()
            .filter(|l| matches!(l.metric, Metric::TokensTotal | Metric::TokensOutput))
            .filter_map(|l| fits(l, pick(l)));
        limits.fold(most, u32::min)
    };
    // Rather a shorter answer now than a long one in a minute, as long as it is a real answer.
    let (now, best) = (of(|l| l.remaining), of(|l| l.limit));
    let floor = floor.max(job.least_output.min(best)).min(most);
    if now >= floor { now } else { best.max(floor) }
}

fn need(request: &ChatRequest, units: f64, input: u32, output: u32) -> Need {
    let parts = || request.messages.iter().flat_map(|m| &m.parts);
    let images = parts().filter(|p| matches!(p, Part::Image { .. })).count() as f64;
    // Base64 of sound at 64 kbit a second.
    let audio: f64 =
        parts().map(|p| if let Part::Audio { data, .. } = p { data.len() as f64 * 0.75 / 8_000.0 } else { 0.0 }).sum();
    Need { units, images, audio_seconds: audio, ..Need::tokens(input, output) }
}

/// Starts from the guess about the model. What the same model did at other providers moves that start, and what this
/// route did itself takes over from it, the more the more tests there are.
fn opinion(route: &str, family: &str, kind: TaskKind, settings: &Settings, evidence: &Evidence) -> Opinion {
    if let Some(marks) = settings.routing.ratings.get(family)
        && let Some(mark) = marks.get(kind.as_str()).or_else(|| marks.get("all"))
    {
        return Opinion { mark: *mark, source: "your rating", tests: 0, measured: 0.0 };
    }
    let of = |map: &HashMap<(String, String), Sum>, who: &str| {
        map.get(&(who.to_string(), kind.as_str().to_string())).copied().unwrap_or_default()
    };
    let own = of(&evidence.routes, route);
    let all = of(&evidence.families, family);
    let others = Sum {
        weight: (all.weight - own.weight).max(0.0),
        points: (all.points - own.points).max(0.0),
        tests: all.tests.saturating_sub(own.tests),
    };
    let k = settings.routing.guess_weight;
    // The part the older opinion keeps. Without any weight for the guess, the first result already counts in full.
    let keeps = |sum: Sum| if sum.tests == 0 { 1.0 } else { k / (k + sum.weight) };
    let blend = |before: f64, sum: Sum| before * keeps(sum) + (1.0 - keeps(sum)) * sum.points / sum.weight.max(1e-9);
    let (source, tests) = match (own.tests, others.tests) {
        (0, 0) => ("starting guess", 0),
        (0, n) => ("measured at another provider", n),
        (n, _) => ("measured here", n),
    };
    let mark = blend(blend(prior(family).at(kind), others), own).clamp(0.0, 1.0);
    Opinion { mark, source, tests, measured: 1.0 - keeps(own) * keeps(others) }
}

fn score(
    view: RouteView,
    job: &Job,
    settings: &Settings,
    input: u32,
    max_output: u32,
    need: Need,
    levels: &[Level],
    record: Record,
    evidence: &Evidence,
) -> Candidate {
    let route = &view.route;
    let known = prior(&route.family);
    let own = route.class == CostClass::OwnComputer;
    // How fast a model is at home depends on the computer, so the guess about the cloud says nothing.
    let (scarce, guess) = if own { (false, 0.4) } else { (known.scarce, known.speed()) };
    let Opinion { mark, source, tests, .. } = opinion(&route.id, &route.family, job.kind, settings, evidence);
    // For an easy task good enough is good enough, so that speed and allowance decide.
    let enough = match job.complexity {
        Complexity::Low => 0.62,
        Complexity::Medium => 0.85,
        Complexity::High => 1.0,
    };
    let capability = (mark / enough).min(1.0);

    // What is left after this request, and how big a bite it takes.
    let mut quota = 1.0f64;
    let mut tightest: Option<(f64, &Level)> = None;
    for level in levels.iter().filter(|l| l.metric != Metric::Concurrent) {
        let Some(limit) = level.limit.filter(|l| *l > 0.0) else {
            quota = quota.min(0.6);
            continue;
        };
        let bite = route
            .constraints
            .iter()
            .find(|c| c.metric == level.metric && c.window == level.window)
            .map_or(0.0, |c| c.planned(&need))
            / limit;
        let left = (level.fraction_left().unwrap_or(0.5) - bite).clamp(0.0, 1.0);
        let value = if level.window.is_short() {
            // A minute is over soon.
            0.6 + 0.4 * left
        } else {
            left * (1.0 - bite.clamp(0.0, 1.0).sqrt())
        };
        quota = quota.min(value);
        if !level.window.is_short() && tightest.is_none_or(|(l, _)| left < l) {
            tightest = Some((left, level));
        }
    }

    // A route nobody has tried here is taken to answer nine times out of ten.
    let reliability = (record.good + 4.0 * 0.9) / (record.tried + 4.0);

    // Seconds for an answer of 500 tokens, set against ten seconds.
    let seen = if record.timed > 0.0 {
        1.0 / (1.0 + (record.first_ms / 1000.0 + 500.0 / record.tokens_per_second.max(1.0)) / 10.0)
    } else {
        0.0
    };
    let speed = (guess * 3.0 + seen * record.timed) / (3.0 + record.timed);

    let window = route.caps.context_window.unwrap_or(0).max(1) as f64;
    let context = (1.0 - (input as f64 + max_output.min(4_096) as f64) / window).clamp(0.0, 1.0);

    let parts = Parts { capability, quota, reliability, speed, context };
    let mut w = settings.routing.weights(job.mode);
    if input > 32_000 {
        w.context *= 2.0;
    }
    let sum = capability * w.capability
        + quota * w.quota
        + reliability * w.reliability
        + speed * w.speed
        + context * w.context;
    let mut notes = Vec::new();
    let mut minus = |points: f64, text: &str| {
        if points > 0.004 {
            notes.push(Note { text: text.into(), points: -points });
        }
    };
    if view.asleep {
        minus(0.12, "Has to be loaded into memory first.");
    }
    if scarce {
        match job.complexity {
            Complexity::Low => minus(0.15, "Strong and rationed: better kept for harder tasks."),
            Complexity::Medium => minus(0.04, "Strong and rationed: better kept for harder tasks."),
            Complexity::High => {}
        }
    }
    minus((view.state.failures as f64 * 0.05).min(0.2), "Failed just now.");
    if record.tried > 0.0 {
        minus(0.4 * record.broken_calls / record.tried, "Wrote tool calls that could not be read.");
    }
    if route.privacy.trains_on_data == Some(true) {
        minus(0.03, "The provider trains on what it receives.");
    }
    if job.mode == Mode::Instant && route.caps.reasoning == Some(true) && route.caps.reasoning_levels.is_empty() {
        minus(0.05, "Thinks before it answers.");
    }
    if route.caps.max_output.is_some() && max_output < 1_024 {
        minus(0.05, "Has little room for the answer.");
    }
    let total = sum / w.total() + notes.iter().map(|n| n.points).sum::<f64>();

    let able = match mark {
        m if m >= 0.88 => "Very strong",
        m if m >= 0.78 => "Strong",
        m if m >= 0.6 => "Good",
        _ => "Usable",
    };
    let source = match tests {
        0 => source.to_string(),
        1 => format!("{source} in 1 test"),
        n => format!("{source} in {n} tests"),
    };
    let mut why = format!("{able} at {} ({source}).", task_words(job.kind));
    match tightest {
        Some((left, level)) => why.push_str(&format!(
            " {:.0}% of its {} {} left.",
            (left * 100.0).floor(),
            amount(level.limit.unwrap_or(0.0)),
            level.label.replace(" per ", " a ")
        )),
        None if own => why.push_str(" Runs on your own computer."),
        None => why.push_str(" The provider names no daily limit."),
    }
    if record.timed >= 3.0 {
        why.push_str(&format!(" Starts to answer after about {:.1} s.", record.first_ms / 1000.0));
    } else if guess >= 0.8 {
        why.push_str(" Fast.");
    }
    Candidate { score: total, parts, notes, input, max_output, need, why, view }
}

pub fn task_words(kind: TaskKind) -> &'static str {
    match kind {
        TaskKind::Chat => "conversation",
        TaskKind::Coding => "code",
        TaskKind::Reasoning => "reasoning",
        TaskKind::Extraction => "summaries and extraction",
        TaskKind::Vision => "pictures",
        TaskKind::Writing => "writing",
        TaskKind::Review => "reviews",
        TaskKind::ToolAgent => "working with tools",
        TaskKind::Orchestration => "planning",
    }
}

/// Whether the request holds anything but text.
pub fn has_files(request: &ChatRequest) -> bool {
    request.modalities().iter().any(|m| *m != Modality::Text)
}

#[cfg(test)]
#[path = "router_tests.rs"]
mod tests;
