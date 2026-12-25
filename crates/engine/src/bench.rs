//! Runs the tests: on free routes only, inside a budget of its own, and never in the way of the user's own work.
//! What a provider did wrong is never held against a model: such a test is left out, not failed.

use crate::desk::Desk;
use crate::gateway::{Answer, Order};
use crate::grade::{Act, Check, Grade, Stage, grade, short};
use crate::quota::{Level, amount};
use crate::registry::{RouteView, Which};
use crate::router::{Job, on_list_of};
use crate::suite::Test;
use domain::brand::VERSION;
use domain::chat::{Finish, Message, Usage};
use domain::clock::{DAY, HOUR};
use domain::cost::{Chooser, CostClass};
use domain::error::{ErrorKind, ProviderError};
use domain::ids::new_id;
use domain::quota::Need;
use domain::route::ModelRoute;
use domain::task::{Complexity, Mode, RunStatus};
use domain::tokens::estimate_request;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use store::{Error, Result, params};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

/// What was tested within this time is not tested again, unless somebody asks for it.
const FRESH: i64 = 30 * DAY;
/// Tokens a model writes for one step of a test, as long as nobody has seen it. Only decides whether a test may start.
const USUAL_ANSWER: u32 = 1_500;
/// Room for an answer, thinking included, before a model is said to have failed for lack of it.
const LEAST_OUTPUT: u32 = 4_096;

/// What somebody wants to have tested.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wish {
    /// A set of tests by its id.
    pub profile: String,
    /// Or single tests.
    pub tests: Vec<String>,
    /// Empty: every free model that is connected.
    pub routes: Vec<String>,
    /// Also what was tested lately.
    pub again: bool,
    /// The app wants it, not the user. Then no model is loaded into the memory of this computer for it.
    #[serde(skip)]
    pub by_itself: bool,
}

/// Tests of one route that did not take place, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeftOut {
    pub route_id: String,
    pub model: String,
    pub provider: String,
    pub why: String,
    pub tests: u32,
}

/// What an account is being asked right now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Now {
    pub route_id: String,
    pub model: String,
    pub provider: String,
    pub test: String,
    /// The tests stand back while the user's own work is going on.
    pub waits: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub planned: u32,
    pub done: u32,
    /// Planned, but left out on the way.
    pub skipped: u32,
    pub right: u32,
    pub requests: u32,
    pub left_out: Vec<LeftOut>,
    /// By account.
    pub now: BTreeMap<String, Now>,
}

/// What a test run would take from one account.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Share {
    pub account_id: String,
    pub provider: String,
    pub tests: u32,
    pub requests: u32,
    /// Requests that fit into today's budget. The rest waits for the next start.
    pub today: u32,
}

#[derive(Debug, Default, Serialize)]
pub struct Plan {
    #[serde(skip)]
    pairs: Vec<Pair>,
    pub tests: u32,
    pub requests: u32,
    pub today: u32,
    pub input_tokens: u64,
    pub accounts: Vec<Share>,
    pub left_out: Vec<LeftOut>,
}

/// One test for one route.
#[derive(Debug, Clone)]
struct Pair {
    view: RouteView,
    test: Arc<Test>,
    input: u32,
}

struct Live {
    id: String,
    cancel: CancellationToken,
    report: Report,
}

/// A test that took place.
struct Done {
    grade: Grade,
    metrics: Value,
    requests: u32,
}

enum Halt {
    Route(String),
    Account(String),
}

pub struct Bench {
    desk: Arc<Desk>,
    live: Mutex<Option<Live>>,
    /// When it last looked for something to test by itself.
    looked: Mutex<i64>,
}

fn leave_out(list: &mut Vec<LeftOut>, route: &ModelRoute, why: &str, tests: u32) {
    match list.iter_mut().find(|l| l.route_id == route.id && l.why == why) {
        Some(known) => known.tests += tests,
        None => list.push(LeftOut {
            route_id: route.id.clone(),
            model: route.name.clone(),
            provider: route.provider_name.clone(),
            why: why.into(),
            tests,
        }),
    }
}

/// Why a test would take what is meant for the user, or None. `spent`: what is already planned, by allowance.
fn too_much(
    route: &ModelRoute,
    levels: &[Level],
    spent: &HashMap<String, f64>,
    need: &Need,
    times: u32,
    leave: f64,
) -> Option<String> {
    levels.iter().filter(|l| !l.window.is_short()).find_map(|l| {
        let (limit, left) = (l.limit?, l.remaining?);
        let takes = planned(route, l, need) * times as f64 + spent.get(&l.bucket_id).copied().unwrap_or(0.0);
        (left - takes < limit * leave).then(|| {
            format!(
                "{:.0}% of its {} {} a {} are kept for your own work.",
                leave * 100.0,
                amount(limit),
                l.label,
                l.window
            )
        })
    })
}

/// On the user's own computers nothing is used up.
fn is_own(route: &ModelRoute) -> bool {
    route.class == CostClass::OwnComputer
}

fn planned(route: &ModelRoute, level: &Level, need: &Need) -> f64 {
    let c = route
        .constraints
        .iter()
        .find(|c| c.metric == level.metric && c.window == level.window && c.scope == level.scope);
    c.map_or(0.0, |c| c.planned(need))
}

impl Bench {
    pub fn new(desk: Arc<Desk>) -> Self {
        Self { desk, live: Mutex::default(), looked: Mutex::new(0) }
    }

    fn live(&self) -> MutexGuard<'_, Option<Live>> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn at_work(&self) -> bool {
        self.live().is_some()
    }

    // Before the start ---------------------------------------------------------------------------

    /// What would be asked, and what would be left out. Nothing is sent.
    pub fn plan(&self, wish: &Wish) -> Result<Plan> {
        let desk = &self.desk;
        let words = desk.words();
        let suite = &words.suite;
        let tests: Vec<Arc<Test>> = if wish.tests.is_empty() {
            let profile = suite.profiles.iter().find(|p| p.id == wish.profile);
            suite.of(profile.ok_or_else(|| Error::other("There is no such set of tests."))?)
        } else {
            suite.tests.iter().filter(|t| wish.tests.contains(&t.id)).collect()
        }
        .into_iter()
        .map(|t| Arc::new(t.clone()))
        .collect();
        if tests.is_empty() {
            return Err(Error::other("There are no such tests."));
        }
        let settings = desk.settings.get();
        let named = !wish.routes.is_empty();
        let mut plan = Plan::default();
        let mut views = Vec::new();
        for view in desk.registry.routes(Which::NotPaid)? {
            let route = &view.route;
            if named && !wish.routes.contains(&route.id) || wish.by_itself && is_own(route) {
                continue;
            }
            let verdict = desk.registry.verdict(&view, Chooser::Router);
            let why = if route.simulated {
                "Practice answers are made up, so there is nothing to measure.".to_string()
            } else if !verdict.reasons.is_empty() && !verdict.later {
                verdict.reasons.join(" ")
            } else if !named && on_list_of(&settings.routing.avoid, route).is_some() {
                "On your list of models to leave alone.".to_string()
            } else {
                views.push(view);
                continue;
            };
            // Nobody wants to read about models they did not ask for.
            if named {
                leave_out(&mut plan.left_out, route, &why, tests.len() as u32);
            }
        }
        let fresh = if wish.again { HashSet::new() } else { self.fresh()? };
        // Test by test, so that all models have the same results however far the budget reaches.
        for test in &tests {
            let words = estimate_request(&suite.request(test, &Default::default()));
            for view in &views {
                let route = &view.route;
                let input = view.state.calibration.apply(words);
                let why = if fresh.contains(&(route.id.clone(), test.id.clone(), test.version)) {
                    "Tested in the last 30 days."
                } else if let Some(why) = suite.lacks(test, &route.caps) {
                    why
                } else if route.caps.context_window.is_none_or(|w| input.saturating_add(LEAST_OUTPUT.min(w / 2)) > w) {
                    "The text is too long for it."
                } else {
                    plan.pairs.push(Pair { view: view.clone(), test: test.clone(), input });
                    continue;
                };
                leave_out(&mut plan.left_out, route, why, 1);
            }
        }
        self.share_out(&mut plan)?;
        Ok(plan)
    }

    /// Works out how much of the plan fits into today's budget.
    fn share_out(&self, plan: &mut Plan) -> Result<()> {
        let bench = self.desk.settings.get().bench.clone();
        let (used, usual) = (self.used_today()?, self.usual_answers()?);
        let mut levels: HashMap<String, Vec<Level>> = HashMap::new();
        let mut spent: HashMap<String, f64> = HashMap::new();
        for pair in &plan.pairs {
            let (route, times) = (&pair.view.route, pair.test.requests);
            if !levels.contains_key(&route.id) {
                levels.insert(route.id.clone(), self.desk.quotas.levels(route)?);
            }
            let at = plan.accounts.iter().position(|a| a.account_id == route.account_id).unwrap_or_else(|| {
                plan.accounts.push(Share {
                    account_id: route.account_id.clone(),
                    provider: route.provider_name.clone(),
                    tests: 0,
                    requests: 0,
                    today: 0,
                });
                plan.accounts.len() - 1
            });
            let share = &mut plan.accounts[at];
            share.tests += 1;
            share.requests += times;
            plan.tests += 1;
            plan.requests += times;
            plan.input_tokens += pair.input as u64 * times as u64;
            let room = match used.get(&route.account_id).copied().unwrap_or(0) {
                _ if is_own(route) => u32::MAX,
                used => bench.requests_a_day.saturating_sub(used),
            };
            let need = Need::tokens(pair.input, usual.get(&route.id).copied().unwrap_or(USUAL_ANSWER));
            let levels = &levels[&route.id];
            if share.today + times <= room && too_much(route, levels, &spent, &need, times, bench.leave).is_none() {
                share.today += times;
                plan.today += times;
                for level in levels {
                    *spent.entry(level.bucket_id.clone()).or_default() += planned(route, level, &need) * times as f64;
                }
            }
        }
        Ok(())
    }

    fn fresh(&self) -> Result<HashSet<(String, String, u32)>> {
        let since = self.desk.clock.now() - FRESH;
        self.desk.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT DISTINCT route_id, benchmark_id, benchmark_version FROM benchmark_results WHERE created_at > ?1",
            )?;
            let rows = s.query_map([since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// Requests for tests in the last 24 hours, by account.
    fn used_today(&self) -> Result<HashMap<String, u32>> {
        let since = self.desk.clock.now() - DAY;
        self.desk.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT account_id, count(*) FROM model_requests WHERE created_at > ?1 AND purpose = 'benchmark' GROUP BY account_id",
            )?;
            let rows = s.query_map([since], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// What each route wrote for one step of a test so far.
    fn usual_answers(&self) -> Result<HashMap<String, u32>> {
        let since = self.desk.clock.now() - FRESH;
        self.desk.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT route_id, cast(avg(output_tokens) AS INTEGER) FROM model_requests
                 WHERE created_at > ?1 AND purpose = 'benchmark' AND output_tokens > 0 GROUP BY route_id",
            )?;
            let rows = s.query_map([since], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    // The run ------------------------------------------------------------------------------------

    /// Starts and comes back at once. One run at a time.
    pub fn start(self: &Arc<Self>, wish: &Wish) -> Result<String> {
        let plan = self.plan(wish)?;
        if plan.pairs.is_empty() {
            let why = plan.left_out.first().map(|l| l.why.clone());
            return Err(Error::Other(match why {
                Some(why) => format!("There is nothing to test. {why}"),
                None => "There is no free model to test yet. Connect a provider first.".into(),
            }));
        }
        if plan.today == 0 {
            return Err(Error::other(
                "Today's budget for tests is used up. Go on tomorrow, or raise it in the settings under Benchmarks.",
            ));
        }
        let bench = self.desk.settings.get().bench.clone();
        let id = new_id("bench");
        let cancel = CancellationToken::new();
        let report = Report { planned: plan.pairs.len() as u32, left_out: plan.left_out, ..Default::default() };
        {
            let mut live = self.live();
            if live.is_some() {
                return Err(Error::other("Tests are already running."));
            }
            let budget = json!({ "wish": wish, "requests_a_day": bench.requests_a_day, "leave": bench.leave });
            self.desk.db.write(|tx| {
                tx.execute(
                    "INSERT INTO benchmark_runs(id, profile, status, budget_json, report_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![id, wish.profile, RunStatus::Running.as_str(), budget.to_string(), json!(report).to_string(), self.desk.clock.now()],
                )?;
                Ok(())
            })?;
            *live = Some(Live { id: id.clone(), cancel: cancel.clone(), report });
        }
        self.desk.hub.changed("benchmarks");
        let (me, run) = (self.clone(), id.clone());
        tokio::spawn(async move { me.work(&run, plan.pairs, cancel).await });
        Ok(id)
    }

    /// The request that is on its way is cut off as well. Results so far are kept.
    pub fn stop(&self) {
        if let Some(live) = self.live().as_ref() {
            live.cancel.cancel();
        }
    }

    async fn work(self: Arc<Self>, run: &str, pairs: Vec<Pair>, cancel: CancellationToken) {
        let mut queues: BTreeMap<String, Vec<Pair>> = BTreeMap::new();
        for pair in pairs {
            queues.entry(pair.view.route.account_id.clone()).or_default().push(pair);
        }
        // It takes a while to load a model at home, so each one does all of its tests before the next one comes.
        for queue in queues.values_mut().filter(|q| q.iter().all(|p| is_own(&p.view.route))) {
            queue.sort_by(|a, b| a.view.route.id.cmp(&b.view.route.id));
        }
        // Accounts side by side, and one question at a time to each.
        let mut all = JoinSet::new();
        for (account, queue) in queues {
            let (me, run, cancel) = (self.clone(), run.to_string(), cancel.clone());
            all.spawn(async move { me.queue(&run, &account, queue, &cancel).await });
        }
        while let Some(end) = all.join_next().await {
            if let Err(e) = end {
                tracing::error!("tests: {e}");
            }
        }
        // The last state is written before it is off the work, so that nobody sees something in between.
        let mut live = self.live();
        let Some(mine) = live.as_ref() else { return };
        let report = Report { now: BTreeMap::new(), ..mine.report.clone() };
        let status = match () {
            _ if cancel.is_cancelled() => RunStatus::Cancelled,
            _ if report.done == report.planned => RunStatus::Completed,
            _ if report.done == 0 => RunStatus::Failed,
            _ => RunStatus::PartiallyCompleted,
        };
        let now = self.desk.clock.now();
        self.quietly(self.desk.db.write(|tx| {
            Ok(tx.execute(
                "UPDATE benchmark_runs SET status = ?2, report_json = ?3, completed_at = ?4 WHERE id = ?1",
                params![run, status.as_str(), json!(report).to_string(), now],
            )?)
        }));
        *live = None;
        drop(live);
        for what in ["benchmarks", "models", "usage"] {
            self.desk.hub.changed(what);
        }
    }

    /// All tests of one account, one after the other.
    async fn queue(&self, run: &str, account: &str, pairs: Vec<Pair>, cancel: &CancellationToken) {
        let mut out: HashMap<String, String> = HashMap::new();
        let mut trouble: HashMap<String, u32> = HashMap::new();
        let mut full: Option<String> = None;
        // Models that failed one after the other: then it is the provider and not the model.
        let mut down: HashSet<&str> = HashSet::new();
        for pair in &pairs {
            let route = &pair.view.route;
            if full.is_none() && !out.contains_key(&route.id) {
                match self.halt(pair) {
                    Ok(Some(Halt::Account(why))) => full = Some(why),
                    Ok(Some(Halt::Route(why))) => {
                        out.insert(route.id.clone(), why);
                    }
                    Ok(None) => {}
                    Err(e) => full = Some(e.to_string()),
                }
            }
            if let Some(why) = full.as_ref().or_else(|| out.get(&route.id)) {
                self.skip(run, route, why);
                continue;
            }
            self.stand_back(run, account, pair, cancel).await;
            if cancel.is_cancelled() {
                break;
            }
            match self.one(pair, cancel).await {
                Ok(done) => {
                    trouble.remove(&route.id);
                    down.clear();
                    self.quietly(self.keep(run, pair, &done));
                    self.report(run, |r| {
                        r.done += 1;
                        r.right += u32::from(done.grade.is_right());
                        r.requests += done.requests;
                    });
                }
                Err(e) if e.kind == ErrorKind::Cancelled => break,
                Err(e) => {
                    self.skip(run, route, &e.message);
                    let times = trouble.entry(route.id.clone()).or_default();
                    *times += 1;
                    if e.kind.is_outage() {
                        down.insert(&route.id);
                    }
                    match e.kind {
                        _ if down.len() >= 3 => full = Some(e.message),
                        ErrorKind::AuthenticationFailed | ErrorKind::AccountNotEligible if e.reached => {
                            full = Some(e.message)
                        }
                        // Another question would meet the same end, or the provider needs a rest.
                        ErrorKind::QuotaExhausted
                        | ErrorKind::AccountNotEligible
                        | ErrorKind::PaymentRequired
                        | ErrorKind::PaidRouteBlocked
                        | ErrorKind::ModelNotFound => {
                            out.insert(route.id.clone(), e.message);
                        }
                        _ if *times >= 2 => {
                            out.insert(route.id.clone(), e.message);
                        }
                        _ => {}
                    }
                }
            }
        }
        self.report(run, |r| {
            r.now.remove(account);
        });
    }

    /// Whether the budget still has room for this test.
    fn halt(&self, pair: &Pair) -> Result<Option<Halt>> {
        let bench = self.desk.settings.get().bench.clone();
        let route = &pair.view.route;
        if is_own(route) {
            return Ok(None);
        }
        let used = self.used_today()?.get(&route.account_id).copied().unwrap_or(0);
        if used + pair.test.requests > bench.requests_a_day {
            return Ok(Some(Halt::Account("The daily budget for tests is used up.".into())));
        }
        let usual = self.usual_answers()?.get(&route.id).copied().unwrap_or(USUAL_ANSWER);
        let need = Need::tokens(pair.input, usual);
        let levels = self.desk.quotas.levels(route)?;
        let why = too_much(route, &levels, &HashMap::new(), &need, pair.test.requests, bench.leave);
        Ok(why.map(Halt::Route))
    }

    /// Waits as long as somebody else has a request on its way, or had one a moment ago.
    async fn stand_back(&self, run: &str, account: &str, pair: &Pair, cancel: &CancellationToken) {
        let route = &pair.view.route;
        let mut told = None;
        while !cancel.is_cancelled() {
            let now = self.desk.clock.now();
            let busy = self.desk.db.read(|c| {
                Ok(c.prepare_cached(
                    "SELECT EXISTS (SELECT 1 FROM model_requests WHERE created_at > ?1 AND purpose <> 'benchmark' AND (status = 'running' OR completed_at > ?2))",
                )?
                .query_row([now - HOUR, now - 5_000], |r| r.get::<_, bool>(0))?)
            });
            let waits = busy.unwrap_or(false);
            if told != Some(waits) {
                told = Some(waits);
                self.report(run, |r| {
                    let now = Now {
                        route_id: route.id.clone(),
                        model: route.name.clone(),
                        provider: route.provider_name.clone(),
                        test: pair.test.name.clone(),
                        waits,
                    };
                    r.now.insert(account.to_string(), now);
                });
            }
            if !waits {
                return;
            }
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            }
        }
    }

    async fn one(&self, pair: &Pair, cancel: &CancellationToken) -> std::result::Result<Done, ProviderError> {
        let words = self.desk.words();
        let (suite, test, route) = (&words.suite, &pair.test, &pair.view.route);
        let mut request = suite.request(test, &route.caps);
        let job = Job {
            kind: suite.kind(test),
            // The same for all tests, so that results can be compared.
            complexity: Complexity::Medium,
            mode: Mode::Smart,
            only: vec![route.id.clone()],
            least_output: LEAST_OUTPUT,
            ..Default::default()
        };
        let tools = request.tools.clone();
        let mut stage = match &test.check {
            Check::Tools(play) => Some((Stage::new(play, &tools), play.calls.len() + 3)),
            _ => None,
        };
        let wait = self.desk.settings.get().bench.wait_seconds as i64 * 1_000;
        let mut answers: Vec<Answer> = Vec::new();
        let (text, mut grade) = loop {
            let mut order = Order::new(request.clone(), job.clone(), "benchmark");
            order.wait = wait;
            // Failed requests can count as well, so a provider that is down is not asked again and again.
            order.tries = Some(2);
            order.quiet = true;
            order.cancel = cancel.clone();
            let answer = match self.desk.gateway.ask(order, &|_| {}).await {
                Ok(answer) => answer,
                // The model was asked and had its chance. That is a result, unlike a provider that is down.
                Err(e) if matches!(e.kind, ErrorKind::EmptyAnswer | ErrorKind::Refused) => {
                    break (String::new(), Grade::wrong(e.message));
                }
                Err(e) => return Err(e),
            };
            let message = answer.response.message.clone();
            answers.push(answer);
            let text = message.text();
            match &mut stage {
                None => break (text.clone(), grade(&test.check, test.form.as_ref(), &text)),
                Some((stage, most)) => {
                    if message.tool_calls.is_empty() || answers.len() > *most {
                        break (text.clone(), stage.grade(&text));
                    }
                    let replies = stage.answer(&message.tool_calls);
                    let calls = message.tool_calls.clone();
                    request.messages.push(message);
                    request.messages.extend(calls.iter().zip(replies).map(|(c, reply)| Message::tool(c, reply)));
                }
            }
        };
        if answers.last().is_some_and(|a| a.response.finish == Finish::Length) {
            grade.faults.push("The answer was cut off, because it was too long.".into());
        }
        let acts: &[Act] = stage.as_ref().map_or(&[], |(s, _)| &s.acts);
        let metrics = metrics(&answers, &grade, &text, acts);
        // A request without an answer was a request as well.
        Ok(Done { requests: answers.iter().map(|a| a.attempts).sum::<u32>().max(1), grade, metrics })
    }

    fn keep(&self, run: &str, pair: &Pair, done: &Done) -> Result<()> {
        let words = self.desk.words();
        let (route, test) = (&pair.view.route, &pair.test);
        self.desk.db.write(|tx| {
            tx.execute(
                "INSERT INTO benchmark_results(id, benchmark_run_id, route_id, canonical_id, benchmark_id, benchmark_version, category, kind, score, success, simulated, metrics_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    new_id("result"),
                    run,
                    route.id,
                    route.canonical_id,
                    test.id,
                    test.version,
                    test.group,
                    words.suite.kind(test).as_str(),
                    done.grade.score.clamp(0.0, 1.0),
                    done.grade.is_right(),
                    route.simulated,
                    done.metrics.to_string(),
                    self.desk.clock.now()
                ],
            )?;
            Ok(())
        })
    }

    fn skip(&self, run: &str, route: &ModelRoute, why: &str) {
        self.report(run, |r| {
            r.skipped += 1;
            leave_out(&mut r.left_out, route, why, 1);
        });
    }

    /// Changes the report, writes it down and tells the window.
    fn report(&self, run: &str, change: impl FnOnce(&mut Report)) {
        let text = {
            let mut live = self.live();
            let Some(live) = live.as_mut().filter(|l| l.id == run) else { return };
            change(&mut live.report);
            json!(live.report).to_string()
        };
        self.quietly(self.desk.db.write(|tx| {
            Ok(tx.execute("UPDATE benchmark_runs SET report_json = ?2 WHERE id = ?1", params![run, text])?)
        }));
        self.desk.hub.changed("benchmarks");
    }

    fn quietly<T>(&self, result: Result<T>) {
        if let Err(e) = result {
            tracing::error!("tests: {e}");
        }
    }

    // Housekeeping -------------------------------------------------------------------------------

    /// Tests that were running when the app was closed.
    pub fn recover(&self) -> Result<usize> {
        self.desk.db.write(|tx| {
            Ok(tx.execute(
                "UPDATE benchmark_runs SET status = ?1, completed_at = ?3 WHERE status = ?2",
                params![RunStatus::Interrupted.as_str(), RunStatus::Running.as_str(), self.desk.clock.now()],
            )?)
        })
    }

    /// Now and then: looks for models that were never tested, if the user wants that.
    pub fn tick(self: &Arc<Self>) -> Result<usize> {
        let now = self.desk.clock.now();
        if !self.desk.settings.get().bench.automatic || self.at_work() {
            return Ok(0);
        }
        {
            let mut looked = self.looked.lock().unwrap_or_else(|e| e.into_inner());
            if now - *looked < HOUR {
                return Ok(0);
            }
            *looked = now;
        }
        let wish = Wish { profile: "quick".into(), by_itself: true, ..Default::default() };
        let plan = self.plan(&wish)?;
        if plan.today == 0 {
            return Ok(0);
        }
        self.start(&wish).map(|_| 1)
    }

    /// Results of one route, or of all.
    pub fn forget(&self, route_id: Option<&str>) -> Result<()> {
        if self.at_work() {
            return Err(Error::other("Tests are running. Stop them first."));
        }
        self.desk.db.write(|tx| {
            match route_id {
                Some(id) => tx.execute("DELETE FROM benchmark_results WHERE route_id = ?1", [id])?,
                None => tx.execute("DELETE FROM benchmark_runs", [])?,
            };
            Ok(())
        })?;
        self.desk.hub.changed("benchmarks");
        self.desk.hub.changed("models");
        Ok(())
    }

    // What came out ------------------------------------------------------------------------------

    /// Everything the Benchmarks page shows, except the answers.
    pub fn board(&self) -> Result<Value> {
        let desk = &self.desk;
        let words = desk.words();
        let suite = &words.suite;
        let now = desk.clock.now();
        let live = self.live().as_ref().map(|l| (l.id.clone(), l.report.clone()));
        let used = self.used_today()?;
        let most = desk.settings.get().bench.requests_a_day;
        let mut accounts = Vec::new();
        for a in desk.registry.accounts()? {
            let own = desk.registry.profile(&a.provider_id).is_ok_and(|p| p.class == CostClass::OwnComputer);
            // Practice is not tested, and the user's own computers have no budget.
            if a.id != crate::registry::PRACTICE && !own {
                accounts.push(json!({ "account_id": a.id, "provider_id": a.provider_id, "label": a.label, "used": used.get(&a.id).copied().unwrap_or(0), "most": most }));
            }
        }
        let tests: Vec<Value> = suite
            .tests
            .iter()
            .map(|t| json!({ "id": t.id, "version": t.version, "name": t.name, "group": t.group, "kind": suite.kind(t), "requests": t.requests, "picture": t.picture.is_some(), "tools": !t.tools.is_empty() }))
            .collect();
        let profiles: Vec<Value> = suite
            .profiles
            .iter()
            .map(|p| json!({ "id": p.id, "name": p.name, "about": p.about, "tests": suite.of(p).iter().map(|t| t.id.as_str()).collect::<Vec<_>>() }))
            .collect();
        desk.db.read(|c| {
            // SQLite takes the other columns from the row with the highest time.
            let mut s = c.prepare_cached(
                "SELECT route_id, canonical_id, benchmark_id, benchmark_version, count(*), avg(score), id, score, max(created_at) FROM benchmark_results
                 GROUP BY route_id, benchmark_id, benchmark_version ORDER BY 9",
            )?;
            let mut results: BTreeMap<(String, String), Value> = BTreeMap::new();
            let mut rows = s.query([])?;
            while let Some(r) = rows.next()? {
                let (route, test, version, at): (String, String, u32, i64) = (r.get(0)?, r.get(2)?, r.get(3)?, r.get(8)?);
                let known = suite.test(&test);
                let value = json!({
                    "route_id": route, "canonical_id": r.get::<_, String>(1)?, "test": test, "version": version, "times": r.get::<_, i64>(4)?, "average": r.get::<_, f64>(5)?,
                    "id": r.get::<_, String>(6)?, "score": r.get::<_, f64>(7)?, "at": at,
                    // It no longer counts: the test has changed or is gone, or it is too long ago.
                    "old": known.is_none_or(|t| t.version != version) || now - at > 90 * DAY,
                });
                // The later version comes later in time and takes the place of the earlier one.
                results.insert((route, test), value);
            }
            let results: Vec<Value> = results.into_values().collect();
            let mut s = c.prepare_cached(
                "SELECT b.route_id, count(*), sum(b.success), sum(json_extract(b.metrics_json, '$.requests')), sum(json_extract(b.metrics_json, '$.input_tokens')),
                   sum(json_extract(b.metrics_json, '$.output_tokens')), sum(json_extract(b.metrics_json, '$.request_units')), sum(json_extract(b.metrics_json, '$.retries')),
                   sum(json_extract(b.metrics_json, '$.shape_faults')), sum(json_extract(b.metrics_json, '$.call_faults')), sum(json_extract(b.metrics_json, '$.calls')),
                   avg(json_extract(b.metrics_json, '$.marks.selection')), avg(json_extract(b.metrics_json, '$.marks.arguments')), avg(json_extract(b.metrics_json, '$.marks.completion')),
                   avg(json_extract(b.metrics_json, '$.marks.results')), avg(json_extract(b.metrics_json, '$.marks.parallel')), avg(json_extract(b.metrics_json, '$.marks.recovery'))
                 FROM benchmark_results b WHERE b.created_at > ?1 GROUP BY b.route_id",
            )?;
            let work: Vec<Value> = s
                .query_map([now - 90 * DAY], |r| {
                    let number = |i| r.get::<_, Option<f64>>(i);
                    Ok(json!({
                        "route_id": r.get::<_, String>(0)?, "tests": r.get::<_, i64>(1)?, "right": r.get::<_, i64>(2)?, "requests": number(3)?, "input_tokens": number(4)?, "output_tokens": number(5)?,
                        "request_units": number(6)?, "retries": number(7)?, "shape_faults": number(8)?, "call_faults": number(9)?, "calls": number(10)?,
                        "marks": { "selection": number(11)?, "arguments": number(12)?, "completion": number(13)?, "results": number(14)?, "parallel": number(15)?, "recovery": number(16)? },
                    }))
                })?
                .collect::<std::result::Result<_, _>>()?;
            // Every request counts here, not only the tests. What the user stopped says nothing about the provider.
            let mut s = c.prepare_cached(
                "SELECT route_id, count(*), sum(status = 'succeeded'), sum(error_kind IN ('provider_unavailable', 'network_timeout', 'stream_interrupted', 'unknown_provider_error', 'local_model_failed')),
                   sum(error_kind IN ('rate_limited', 'quota_exhausted')), sum(error_kind IS 'invalid_tool_call'), sum(error_kind IS 'empty_answer'),
                   avg(CASE WHEN status = 'succeeded' THEN first_token_ms END), avg(CASE WHEN status = 'succeeded' THEN latency_ms END),
                   avg(CASE WHEN status = 'succeeded' AND output_tokens > 0 THEN output_tokens * 1000.0 / max(latency_ms - coalesce(first_token_ms, 0), 50) END),
                   sum(cost_usd), count(cost_usd)
                 FROM model_requests WHERE created_at > ?1 AND simulated = 0 AND status IN ('succeeded', 'partial', 'failed') GROUP BY route_id",
            )?;
            let service: Vec<Value> = s
                .query_map([now - 30 * DAY], |r| {
                    Ok(json!({
                        "route_id": r.get::<_, String>(0)?, "requests": r.get::<_, i64>(1)?, "succeeded": r.get::<_, i64>(2)?, "outages": r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                        "limits": r.get::<_, Option<i64>>(4)?.unwrap_or(0), "broken_calls": r.get::<_, i64>(5)?, "empty": r.get::<_, i64>(6)?, "first_token_ms": r.get::<_, Option<f64>>(7)?,
                        "latency_ms": r.get::<_, Option<f64>>(8)?, "tokens_per_second": r.get::<_, Option<f64>>(9)?, "cost_usd": r.get::<_, Option<f64>>(10)?, "cost_reported": r.get::<_, i64>(11)?,
                    }))
                })?
                .collect::<std::result::Result<_, _>>()?;
            let mut s = c.prepare_cached(
                "SELECT id, profile, status, budget_json, report_json, created_at, completed_at FROM benchmark_runs ORDER BY created_at DESC, rowid DESC LIMIT 12",
            )?;
            let runs: Vec<Value> = s
                .query_map([], |r| {
                    let id: String = r.get(0)?;
                    let read = |i| r.get::<_, String>(i).map(|t| serde_json::from_str::<Value>(&t).unwrap_or(Value::Null));
                    let report = match &live {
                        Some((at_work, report)) if *at_work == id => json!(report),
                        _ => read(4)?,
                    };
                    Ok(json!({
                        "id": id, "profile": r.get::<_, String>(1)?, "status": r.get::<_, String>(2)?, "budget": read(3)?, "report": report,
                        "created_at": r.get::<_, i64>(5)?, "completed_at": r.get::<_, Option<i64>>(6)?
                    }))
                })?
                .collect::<std::result::Result<_, _>>()?;
            Ok(json!({
                "groups": suite.groups, "profiles": profiles, "tests": tests, "results": results, "work": work, "service": service, "runs": runs,
                "at_work": live.is_some(), "accounts": accounts,
            }))
        })
    }

    /// The question of a test and what a route answered, the newest first.
    pub fn results(&self, route_id: &str, test_id: &str) -> Result<Value> {
        let words = self.desk.words();
        let question = words.suite.test(test_id).map(|t| words.suite.shown(t));
        let results: Vec<Value> = self.desk.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT id, benchmark_version, score, success, metrics_json, created_at FROM benchmark_results WHERE route_id = ?1 AND benchmark_id = ?2
                 ORDER BY created_at DESC, rowid DESC LIMIT 20",
            )?;
            let rows = s.query_map([route_id, test_id], |r| {
                let metrics: String = r.get(4)?;
                Ok(json!({
                    "id": r.get::<_, String>(0)?, "version": r.get::<_, u32>(1)?, "score": r.get::<_, f64>(2)?, "right": r.get::<_, bool>(3)?,
                    "metrics": serde_json::from_str::<Value>(&metrics).unwrap_or(Value::Null), "at": r.get::<_, i64>(5)?
                }))
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })?;
        Ok(json!({ "question": question, "results": results }))
    }
}

/// What is kept about a test: enough to see later why it got its mark. A number the provider did not give stays unknown.
fn metrics(answers: &[Answer], grade: &Grade, text: &str, acts: &[Act]) -> Value {
    let all =
        |pick: fn(&Usage) -> Option<u64>| -> Option<u64> { answers.iter().map(|a| pick(&a.response.usage)).sum() };
    let any = |pick: fn(&Usage) -> Option<f64>| -> Option<f64> {
        answers.iter().filter_map(|a| pick(&a.response.usage)).reduce(|a, b| a + b)
    };
    let attempts: u32 = answers.iter().map(|a| a.attempts).sum();
    let other = answers.iter().find_map(|a| a.response.upstream_model.clone());
    json!({
        "answer": short(text, 6_000), "faults": grade.faults, "marks": grade.marks, "acts": acts,
        "calls": acts.len(), "call_faults": acts.iter().filter(|a| !a.right).count(), "shape_faults": u32::from(grade.wrong_shape),
        "requests": answers.len().max(1), "retries": attempts.saturating_sub(answers.len() as u32),
        "input_tokens": all(|u| u.input_tokens).filter(|_| !answers.is_empty()), "output_tokens": all(|u| u.output_tokens).filter(|_| !answers.is_empty()),
        "reasoning_tokens": any(|u| u.reasoning_tokens.map(|n| n as f64)), "cached_tokens": any(|u| u.cached_tokens.map(|n| n as f64)),
        "request_units": any(|u| u.request_units), "cost_usd": any(|u| u.cost_usd),
        "first_token_ms": answers.first().and_then(|a| a.first_token_ms), "latency_ms": answers.iter().map(|a| a.latency_ms).sum::<i64>(),
        "finish": answers.last().map(|a| a.response.finish), "upstream_model": other, "app": VERSION,
    })
}

#[cfg(test)]
#[path = "bench_tests.rs"]
mod tests;
