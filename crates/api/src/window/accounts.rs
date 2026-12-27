//! Providers, the user's accounts there, their allowances, and the models.

use super::{Input, Words};
use crate::app::App;
use crate::oops::{Answer, Oops};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use domain::caps::Capabilities;
use domain::chat::{ChatRequest, Message};
use domain::cost::{CostClass, PriceVerdict};
use domain::error::ErrorKind;
use domain::quota::{Constraint, Scope};
use domain::route::Sensitivity;
use domain::task::Mode;
use engine::quota::Level;
use engine::registry::{AccountInput, RouteView, Which};
use engine::router::Job;
use engine::usage;
use providers::Profile;
use providers::own::{Service, is_from_form};
use providers::profile::{Tier, is_own_pc};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

type Here = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/providers", get(list))
        .route("/providers/connect", post(connect))
        .route("/providers/verify", post(verify))
        .route("/providers/prove", post(prove))
        .route("/providers/{id}", patch(change_provider))
        .route("/providers/{id}/profile", get(profile).delete(forget_profile))
        .route("/profiles", post(save_profile))
        .route("/services", post(save_service))
        .route("/services/{id}", get(service).delete(remove_service))
        .route("/accounts/{id}", patch(change_account).delete(remove_account))
        .route("/quotas", get(quotas))
        .route("/models", get(models).patch(change_model))
        .route("/models/refresh", post(refresh))
        .route("/models/explain", post(explain))
}

/// Every allowance of an account once, with the model's name where it belongs to one model.
fn levels(app: &App, views: &[&RouteView]) -> Answer<Vec<Value>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for v in views.iter().take(80) {
        for level in app.desk.quotas.levels(&v.route)? {
            if seen.insert(level.bucket_id.clone()) {
                let of = (level.scope == Scope::Model).then_some(&v.route.name);
                let mut one = json!(level);
                one["model"] = json!(of);
                one["left"] = json!(level.fraction_left());
                out.push(one);
            }
        }
    }
    Ok(out)
}

/// How much is left of the allowance that runs out first. A limit per minute fills up again by itself,
/// so it counts only where there is no longer one.
fn left(levels: &[Level]) -> Option<f64> {
    let least = |short: bool| {
        levels.iter().filter(|l| l.window.is_short() == short).filter_map(Level::fraction_left).reduce(f64::min)
    };
    least(false).or_else(|| least(true))
}

fn free(v: &RouteView) -> bool {
    v.route.price.verdict() == PriceVerdict::Free
}

/// Some models have another number than the plan they belong to.
fn differs(p: &Profile, plan: &Constraint) -> bool {
    let kind = |c: &Constraint| (c.metric, c.window, c.scope);
    p.model.iter().flat_map(|m| &m.limit).any(|own| kind(own) == kind(plan))
}

fn about(p: &Profile) -> Value {
    let limit = |l: &Constraint| {
        json!({ "label": l.metric.label(), "metric": l.metric, "window": l.window, "limit": l.limit, "scope": l.scope, "source": l.source, "note": l.note,
            "differs": differs(p, l) })
    };
    let tier = |t: &Tier| {
        json!({ "id": t.id, "label": t.label, "funded": t.funded, "asks_money": p.asks_money(t), "unlock": t.unlock, "class": t.class,
            "limits": t.limit.iter().map(limit).collect::<Vec<_>>() })
    };
    let tiers: Vec<Value> = p.tier.iter().map(tier).collect();
    json!({
        "id": p.id, "name": p.name, "summary": p.summary, "website": p.website, "key_url": p.key_url, "docs": p.docs, "class": p.class, "class_label": p.class.label(),
        "needs_key": p.auth != providers::profile::Auth::None, "confidence": p.confidence, "good_start": p.good_start, "first": p.first, "checked": p.pricing.checked, "price_url": p.pricing.url, "overage": p.overage, "overage_note": p.overage_note,
        "promotion_ends": p.promotion_ends, "privacy": p.privacy, "uses": p.uses, "notes": p.notes, "simulated": p.simulated, "version": p.version, "protocol": p.protocol, "base_url": p.base_url,
        "tiers": tiers,
    })
}

async fn list(State(app): Here) -> Answer<Json<Value>> {
    let desk = &app.desk;
    let views = desk.registry.routes(Which::NotPaid)?;
    let accounts = desk.registry.accounts()?;
    let (on, listed): (HashMap<String, bool>, HashMap<String, i64>) = desk.db.read(|c| {
        let mut s = c.prepare("SELECT id, enabled FROM providers")?;
        let on = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        let mut s =
            c.prepare("SELECT account_id, count(*) FROM model_routes WHERE missing_since IS NULL GROUP BY 1")?;
        let listed = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        Ok((on, listed))
    })?;
    let proofs = app.proofs()?;
    let mut out = Vec::new();
    let mut profiles = desk.registry.profiles();
    // The ones that are easy to begin with first, the doubtful ones last.
    profiles.sort_by_key(|p| {
        let order = ["checked", "partly", "unclear", "none"];
        let doubt = order.iter().position(|c| p.confidence.as_deref() == Some(*c)).unwrap_or(2);
        (p.simulated, !p.first, !p.good_start, doubt.max(1), p.class as u8, doubt, p.name.to_lowercase())
    });
    for p in profiles {
        let mut mine = Vec::new();
        for a in accounts.iter().filter(|a| a.provider_id == p.id) {
            let routes: Vec<&RouteView> = views.iter().filter(|v| v.route.account_id == a.id).collect();
            let ready = routes.iter().filter(|v| v.verdict_ok()).count();
            let rests = routes.iter().filter_map(|v| v.state.cooldown_until).filter(|t| *t > desk.clock.now()).min();
            // What stands in the way of most of its free models, if something does.
            let mut why: BTreeMap<&str, usize> = BTreeMap::new();
            for reason in routes.iter().filter(|v| free(v)).filter_map(|v| v.route.status_reasons.first()) {
                *why.entry(reason).or_default() += 1;
            }
            let blocked = why.into_iter().max_by_key(|(_, n)| *n).map(|(text, n)| json!({ "why": text, "models": n }));
            let shown: Vec<&RouteView> = routes.iter().filter(|v| free(v)).copied().collect();
            let mut one = json!(a);
            one["listed"] = json!(listed.get(&a.id).copied().unwrap_or(0));
            one["free"] = json!(shown.len());
            one["ready"] = json!(ready);
            one["rests_until"] = json!(rests);
            one["blocked"] = json!(blocked);
            one["levels"] = json!(levels(&app, &shown)?);
            one["proof"] = json!(proofs.get(&a.id));
            mine.push(one);
        }
        let mut one = about(&p);
        one["enabled"] = json!(on.get(&p.id).copied().unwrap_or(true));
        one["own"] = json!(desk.registry.is_own(&p.id));
        one["from_form"] = json!(is_from_form(&p.id));
        one["accounts"] = json!(mine);
        out.push(one);
    }
    Ok(Json(json!(out)))
}

#[derive(Deserialize)]
struct Connect {
    provider_id: String,
    #[serde(flatten)]
    account: AccountInput,
}

async fn connect(State(app): Here, Input(c): Input<Connect>) -> Answer<Json<Value>> {
    let (account, report) = app.connect(&c.provider_id, &c.account).await?;
    Ok(Json(json!({ "account": account, "report": report })))
}

#[derive(Deserialize)]
struct One {
    account_id: String,
}

async fn verify(State(app): Here, Input(one): Input<One>) -> Answer<Json<Value>> {
    let a = app.try_account(&one.account_id).await?;
    Ok(Json(json!({
        "model": a.route.name, "text": a.response.message.text(), "usage": a.response.usage, "first_token_ms": a.first_token_ms, "latency_ms": a.latency_ms, "simulated": a.route.simulated,
    })))
}

/// Up to four small questions, to see that everything the app needs works there.
async fn prove(State(app): Here, Input(one): Input<One>) -> Answer<Json<Value>> {
    Ok(Json(json!(app.prove(&one.account_id).await?)))
}

#[derive(Deserialize)]
struct Switch {
    enabled: bool,
}

async fn change_provider(State(app): Here, Path(id): Path<String>, Input(s): Input<Switch>) -> Answer<StatusCode> {
    app.desk.registry.profile(&id)?;
    app.desk.registry.set_provider_enabled(&id, s.enabled)?;
    app.desk.hub.changed("providers");
    app.desk.hub.changed("models");
    Ok(StatusCode::NO_CONTENT)
}

async fn profile(State(app): Here, Path(id): Path<String>) -> Answer<Json<Value>> {
    let own = app.desk.data.join("providers").join(format!("{}.toml", app.desk.registry.profile(&id)?.id));
    let changed = std::fs::read_to_string(&own).ok();
    let built_in = providers::profile::built_in_text(&id);
    Ok(Json(
        json!({ "text": changed.as_deref().or(built_in), "changed": changed.is_some(), "built_in": built_in.is_some(), "path": own }),
    ))
}

#[derive(Deserialize)]
struct Text {
    text: String,
}

async fn save_profile(State(app): Here, Input(t): Input<Text>) -> Answer<Json<Value>> {
    let id = app.desk.registry.save_profile(&t.text)?;
    if let Some(problem) =
        app.desk.registry.profile_problems().into_iter().find(|p| p.starts_with(&format!("{id}.toml")))
    {
        return Err(Oops::bad(problem));
    }
    // Accounts follow the new limits and prices at once.
    for account in app.desk.registry.accounts()?.iter().filter(|a| a.provider_id == id) {
        app.refresh(&account.id).await.ok();
    }
    app.desk.hub.changed("providers");
    Ok(Json(json!({ "id": id })))
}

/// Back to the profile that came with the app. One that the user added is gone after this.
async fn forget_profile(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    let registry = &app.desk.registry;
    let id = registry.profile(&id)?.id.clone();
    let built_in = providers::profile::built_in_text(&id).is_some();
    let accounts: Vec<_> = registry.accounts()?.into_iter().filter(|a| a.provider_id == id).collect();
    if !built_in && !accounts.is_empty() {
        return Err(Oops::bad("Remove the accounts of this provider first."));
    }
    registry.forget_profile(&id)?;
    for account in accounts {
        app.refresh(&account.id).await.ok();
    }
    app.desk.hub.changed("providers");
    Ok(StatusCode::NO_CONTENT)
}

// A service of the user's own, by its address -------------------------------------------------------

#[derive(Deserialize)]
struct Own {
    /// None: a new one.
    id: Option<String>,
    key: Option<String>,
    #[serde(flatten)]
    service: Service,
}

fn from_form(app: &App, id: &str) -> Answer<std::sync::Arc<Profile>> {
    if is_from_form(id) { Ok(app.desk.registry.profile(id)?) } else { Err(Oops::missing("You did not add this one.")) }
}

async fn save_service(State(app): Here, Input(o): Input<Own>) -> Answer<Json<Value>> {
    if let Some(id) = &o.id {
        from_form(&app, id)?;
    }
    match app.add_service(o.id.as_deref(), &o.service, o.key.as_deref()).await {
        Ok((account, report)) => Ok(Json(json!({ "account": account, "report": report }))),
        // The window then asks for the names of the models.
        Err(e) if e.kind == ErrorKind::ModelNotFound => Err(Oops::new(StatusCode::NOT_FOUND, "no_list", e.message)),
        // Nothing was sent, so what the message says is all there is to do.
        Err(e) if !e.reached => Err(Oops::bad(e.message)),
        Err(e) => Err(e.into()),
    }
}

/// What was typed in, to change it.
async fn service(State(app): Here, Path(id): Path<String>) -> Answer<Json<Value>> {
    Ok(Json(json!(Service::of(&*from_form(&app, &id)?))))
}

async fn remove_service(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    app.remove_service(&from_form(&app, &id)?.id)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn change_account(
    State(app): Here,
    Path(id): Path<String>,
    Input(input): Input<AccountInput>,
) -> Answer<Json<Value>> {
    let new_key = input.key.as_ref().is_some_and(|k| !k.trim().is_empty());
    app.desk.registry.change_account(&id, &input)?;
    if new_key {
        app.refresh(&id).await?;
    }
    app.desk.hub.changed("providers");
    app.desk.hub.changed("models");
    Ok(Json(json!(app.desk.registry.account(&id)?)))
}

async fn remove_account(State(app): Here, Path(id): Path<String>) -> Answer<StatusCode> {
    if id == engine::registry::PRACTICE {
        return Err(Oops::bad("Practice is switched on and off in the settings."));
    }
    if is_own_pc(&id) {
        return Err(Oops::bad(
            "These are the models on one of your PCs. Look after them on the page My PCs, or switch this provider off to leave them alone.",
        ));
    }
    app.desk.registry.remove_account(&id)?;
    app.desk.hub.changed("providers");
    app.desk.hub.changed("models");
    Ok(StatusCode::NO_CONTENT)
}

async fn quotas(State(app): Here) -> Answer<Json<Value>> {
    let views = app.desk.registry.routes(Which::All)?;
    let mut names: HashMap<String, &str> = HashMap::new();
    for r in views.iter().map(|v| &v.route) {
        for c in &r.constraints {
            let name = match c.scope {
                Scope::Model => &r.name,
                Scope::Family => &r.family,
                _ => continue,
            };
            names.insert(c.bucket_key(&r.provider_id, &r.account_id, &r.family, &r.upstream_id), name);
        }
    }
    let mut out = Vec::new();
    for a in app.desk.registry.accounts()? {
        let Ok(p) = app.desk.registry.profile(&a.provider_id) else { continue };
        // Nobody hands out an allowance there.
        if p.class == CostClass::OwnComputer {
            continue;
        }
        let mut levels = Vec::new();
        for level in app.desk.quotas.account_levels(&a.id)? {
            let mut one = json!(level);
            one["model"] = json!(names.get(&level.bucket_id));
            levels.push(one);
        }
        out.push(
            json!({ "account_id": a.id, "label": a.label, "provider_id": p.id, "provider": p.name, "levels": levels }),
        );
    }
    Ok(Json(json!(out)))
}

// Models -----------------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Models {
    /// Also those that cost money, to look at.
    #[serde(default)]
    all: bool,
    account_id: Option<String>,
}

async fn models(State(app): Here, Words(q): Words<Models>) -> Answer<Json<Value>> {
    let desk = &app.desk;
    let views = desk.registry.routes(if q.all { Which::All } else { Which::NotPaid })?;
    let views: Vec<RouteView> =
        views.into_iter().filter(|v| q.account_id.as_ref().is_none_or(|a| *a == v.route.account_id)).collect();
    let marks = desk.router.opinions(views.iter().map(|v| (v.route.id.as_str(), v.route.family.as_str())))?;
    let records: HashMap<String, usage::Sums> =
        usage::records(&desk.db, desk.clock.now())?.into_iter().map(|r| (r.id.clone(), r)).collect();
    let mut out = Vec::with_capacity(views.len());
    for v in &views {
        let r = &v.route;
        let costs = matches!(r.price.verdict(), PriceVerdict::Costs(_));
        let home = r.class == CostClass::OwnComputer;
        let levels = if costs || home { vec![] } else { desk.quotas.levels(r)? };
        let later = desk.registry.verdict(v, domain::cost::Chooser::Router);
        out.push(json!({
            "id": r.id, "name": r.name, "provider_id": r.provider_id, "provider": r.provider_name, "account_id": r.account_id, "upstream_id": r.upstream_id, "canonical_id": r.canonical_id,
            "family": r.family, "lineage": r.lineage, "caps": r.caps, "free": free(v), "costs": costs, "prices": r.price.prices, "price_checked_at": r.price.verified_at, "price_url": r.price.source_url,
            "class": r.class, "class_label": r.class.label(), "privacy": r.privacy, "promotion_ends_at": r.promotion_ends_at, "enabled": r.enabled, "suspended": r.suspended, "simulated": r.simulated,
            "status": r.status, "ready": v.verdict_ok(), "reasons": r.status_reasons, "later": later.later, "at": later.at, "note": v.note, "first_seen_at": v.first_seen_at, "last_seen_at": r.last_seen_at,
            "last_used_at": v.state.last_used_at, "last_error": v.state.last_error, "failures": v.state.failures, "levels": levels,
            "left": left(&levels),
            "marks": marks.get(&r.id), "scarce": engine::priors::prior(&r.family).scarce, "record": records.get(&r.id),
        }));
    }
    Ok(Json(json!(out)))
}

#[derive(Deserialize)]
struct Change {
    id: String,
    enabled: Option<bool>,
    /// Abilities the user knows better. Null: back to what the provider says.
    #[serde(default, deserialize_with = "given")]
    caps: Option<Option<Capabilities>>,
    /// The provider charged once, and the user has looked at it.
    #[serde(default)]
    clear_suspension: bool,
    /// Try it again although it should rest.
    #[serde(default)]
    wake: bool,
}

/// Tells "not there" from "null".
fn given<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<Capabilities>>, D::Error> {
    Option::<Capabilities>::deserialize(d).map(Some)
}

async fn change_model(State(app): Here, Input(c): Input<Change>) -> Answer<StatusCode> {
    let registry = &app.desk.registry;
    registry.route(&c.id)?;
    if let Some(on) = c.enabled {
        registry.set_route_enabled(&c.id, on)?;
    }
    if let Some(caps) = c.caps {
        registry.set_user_caps(&c.id, caps)?;
    }
    if c.clear_suspension {
        registry.clear_suspension(&c.id)?;
    }
    if c.wake {
        registry.wake(&c.id)?;
    }
    app.desk.hub.changed("models");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refresh {
    /// None: all accounts.
    account_id: Option<String>,
}

async fn refresh(State(app): Here, Input(r): Input<Refresh>) -> Answer<Json<Value>> {
    if let Some(id) = r.account_id {
        return Ok(Json(json!([{ "account_id": id, "report": app.refresh(&id).await? }])));
    }
    let accounts = app.desk.registry.accounts()?;
    let known: Vec<_> = accounts.iter().filter(|a| app.desk.registry.profile(&a.provider_id).is_ok()).collect();
    let results = futures_util::future::join_all(known.iter().map(|a| app.refresh(&a.id))).await;
    let out: Vec<Value> = known
        .iter()
        .zip(results)
        .map(|(a, r)| match r {
            Ok(report) => json!({ "account_id": a.id, "report": report }),
            Err(e) => json!({ "account_id": a.id, "error": e.message, "advice": e.kind.advice() }),
        })
        .collect();
    Ok(Json(json!(out)))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Question {
    text: String,
    mode: Mode,
    route_id: Option<String>,
    project_id: Option<String>,
    /// Ask as if tools went along.
    tools: bool,
}

/// Who would answer this, and why not somebody else. Nothing is sent.
async fn explain(State(app): Here, Input(q): Input<Question>) -> Answer<Json<Value>> {
    let desk = &app.desk;
    let project = q.project_id.as_ref().filter(|p| !p.is_empty()).map(|p| desk.projects.get(p)).transpose()?;
    let mut request = ChatRequest { messages: vec![Message::user(&q.text)], ..Default::default() };
    if q.tools {
        request.tools = tools::specs().iter().take(1).map(|s| engine::toolbox::Offer::from(s).spec()).collect();
    }
    let job = Job {
        pinned: q.route_id.filter(|r| !r.is_empty()),
        sensitivity: project.as_ref().map_or(Sensitivity::Normal, |p| p.sensitivity),
        prefer: project.as_ref().map(|p| p.settings.prefer.clone()).unwrap_or_default(),
        avoid: project.as_ref().map(|p| p.settings.avoid.clone()).unwrap_or_default(),
        ..Job::of(&request, q.mode)
    };
    let d = desk.router.decide(&request, &job)?;
    let candidates: Vec<Value> = d
        .candidates
        .iter()
        .take(12)
        .map(|c| {
            json!({ "route_id": c.view.route.id, "name": c.view.route.name, "provider": c.view.route.provider_name, "score": c.score, "parts": c.parts, "notes": c.notes, "why": c.why,
                "input": c.input, "max_output": c.max_output, "simulated": c.view.route.simulated })
        })
        .collect();
    let refusal = d.candidates.is_empty().then(|| d.refusal(desk.clock.now()));
    Ok(Json(
        json!({ "kind": d.kind, "complexity": d.complexity, "candidates": candidates, "rejected": d.rejected, "refusal": refusal }),
    ))
}
