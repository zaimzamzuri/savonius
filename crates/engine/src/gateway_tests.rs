use super::*;
use crate::testkit::{DAILY, Lab, listed};
use domain::chat::ToolSpec;
use domain::route::RouteStatus;
use mock::Reply;
use serde_json::json;
use std::sync::Mutex;
use std::time::Instant;

fn hello() -> ChatRequest {
    ChatRequest { messages: vec![Message::user("Hello")], ..Default::default() }
}

fn order(request: ChatRequest) -> Order {
    let job = Job::of(&request, Mode::Smart);
    Order::new(request, job, "test")
}

#[derive(Default)]
struct Log(Mutex<Vec<RunEvent>>);

impl Log {
    fn all(&self) -> Vec<RunEvent> {
        self.0.lock().unwrap().clone()
    }
    fn text(&self) -> String {
        self.all()
            .iter()
            .filter_map(|e| if let RunEvent::TextDelta { text } = e { Some(text.as_str()) } else { None })
            .collect()
    }
    fn failed(&self) -> Vec<ErrorKind> {
        self.all()
            .iter()
            .filter_map(|e| if let RunEvent::RouteFailed { kind, .. } = e { Some(*kind) } else { None })
            .collect()
    }
}

async fn ask(lab: &Lab, order: Order, log: &Log) -> Result<Answer, ProviderError> {
    lab.gateway.ask(order, &|e| log.0.lock().unwrap().push(e)).await
}

fn rows(lab: &Lab) -> Vec<(String, String, Option<i64>, Option<String>)> {
    lab.db
        .read(|c| {
            let mut s =
                c.prepare("SELECT provider_id, status, output_tokens, error_kind FROM model_requests ORDER BY rowid")?;
            let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .unwrap()
}

fn used(lab: &Lab, id: &str) -> f64 {
    lab.quotas
        .account_levels(lab.account(id))
        .unwrap()
        .iter()
        .find(|l| l.label == "requests" && l.window == domain::quota::Window::Day)
        .map_or(0.0, |l| l.used)
}

#[tokio::test]
async fn an_answer_is_shown_counted_and_written_down() {
    let lab = Lab::with(&[("one", "gpt-oss-120b")]).await;
    lab.mock("one")
        .will("gpt-oss-120b", [Reply::Thinking { thought: "hm".into(), text: "Good morning to you.".into() }]);
    let log = Log::default();
    let answer = ask(&lab, order(hello()), &log).await.unwrap();
    assert_eq!(
        (answer.response.message.text().as_str(), log.text().as_str()),
        ("Good morning to you.", "Good morning to you.")
    );
    assert_eq!((answer.route.provider_id.as_str(), answer.attempts, answer.cut.is_none()), ("one", 1, true));
    assert!(answer.first_token_ms.is_some() && answer.response.usage.output_tokens.unwrap() > 0);
    assert_eq!(rows(&lab)[0].1, "succeeded");
    assert_eq!(used(&lab, "one"), 1.0);
    let seen = lab.mock("one").seen().pop().unwrap();
    assert_eq!(seen.key.as_deref(), Some("key-of-one-123456"));
    assert!(matches!(log.all()[0], RunEvent::RouteSelected { .. }));
    assert!(answer.why["why"].as_str().unwrap().contains("conversation"), "{}", answer.why);
}

#[tokio::test]
async fn every_kind_of_trouble_leads_to_the_next_provider() {
    for (reply, kind) in [
        (Reply::error(500, "boom"), ErrorKind::ProviderUnavailable),
        (Reply::limited("slow down", 30), ErrorKind::RateLimited),
        (Reply::error(402, "Insufficient credits"), ErrorKind::PaymentRequired),
        (Reply::error(404, "The model does not exist"), ErrorKind::ModelNotFound),
        (Reply::Text(String::new()), ErrorKind::EmptyAnswer),
        (Reply::Cut(String::new()), ErrorKind::StreamInterrupted),
    ] {
        let lab = Lab::with(&[("one", "deepseek-v4.1-flash"), ("two", "gpt-oss-20b")]).await;
        lab.mock("one").will("", [reply]);
        lab.mock("two").will("", [Reply::Text("Here I am.".into())]);
        let log = Log::default();
        let mut ask_for_code = order(hello());
        // The first provider's model is the better one, so it is asked first.
        ask_for_code.job.kind = domain::task::TaskKind::Coding;
        ask_for_code.job.complexity = Complexity::High;
        let answer = ask(&lab, ask_for_code, &log).await.unwrap();
        assert_eq!((answer.route.provider_id.as_str(), answer.attempts), ("two", 2), "{kind:?}");
        assert_eq!(log.failed(), [kind]);
        assert_eq!(rows(&lab)[0].1, "failed");
        let first = lab.registry.route(&lab.route_id("one", "deepseek-v4.1-flash")).unwrap();
        assert_ne!(first.route.status, RouteStatus::Eligible, "{kind:?} rests the route");
    }
}

#[tokio::test]
async fn the_same_model_at_another_provider_comes_before_another_model() {
    let lab =
        Lab::with(&[("one", "deepseek-v4.1-flash"), ("two", "deepseek-v4.1-flash"), ("three", "gpt-oss-20b")]).await;
    for m in ["one", "two"] {
        lab.mock(m).will("", [Reply::error(500, "boom")]);
    }
    lab.mock("three").will("", [Reply::Text("Here I am.".into())]);
    let mut order = order(hello());
    order.job.kind = domain::task::TaskKind::Coding;
    order.job.complexity = Complexity::High;
    let log = Log::default();
    let answer = ask(&lab, order, &log).await.unwrap();
    assert_eq!((answer.route.provider_id.as_str(), answer.attempts, log.failed().len()), ("three", 3, 2));
}

#[tokio::test]
async fn private_words_stay_away_from_the_rest_when_a_provider_fails() {
    let mut lab = Lab::empty();
    let model = |id: &str| vec![listed(id, 128_000, "tools")];
    lab.add("careful", DAILY, "privacy = { trains_on_data = false }", model("gpt-oss-20b")).await;
    lab.add("curious", DAILY, "privacy = { trains_on_data = true }", model("gpt-oss-120b")).await;
    lab.add("silent", DAILY, "", model("glm-5.3")).await;
    lab.mock("careful").will("", [Reply::error(500, "boom")]);
    let mut order = order(hello());
    order.job.sensitivity = domain::route::Sensitivity::NoTraining;
    let error = ask(&lab, order, &Log::default()).await.unwrap_err();
    assert!(!error.message.is_empty());
    let asked = |m: &str| lab.mock(m).seen().iter().filter(|s| s.path.contains("chat")).count();
    assert_eq!((asked("careful"), asked("curious"), asked("silent")), (1, 0, 0));
}

#[tokio::test]
async fn a_refused_key_stops_the_whole_account() {
    let lab = Lab::with(&[("one", "deepseek-v4.1-flash"), ("two", "gpt-oss-20b")]).await;
    lab.mock("one").will("", [Reply::error(401, "Invalid API key: key-of-one-123456")]);
    let mut o = order(hello());
    o.job.complexity = Complexity::High;
    let log = Log::default();
    assert_eq!(ask(&lab, o, &log).await.unwrap().route.provider_id, "two");
    let account = lab.registry.account(lab.account("one")).unwrap();
    assert_eq!(account.status, "FAILED");
    assert!(
        !format!("{account:?} {:?} {:?}", log.all(), rows(&lab)).contains("key-of-one-123456"),
        "the key must never show up"
    );
}

#[tokio::test]
async fn text_that_was_shown_is_never_replaced() {
    let lab = Lab::with(&[("one", "deepseek-v4.1-flash"), ("two", "gpt-oss-20b")]).await;
    let mut o = order(hello());
    o.job.complexity = Complexity::High;
    lab.mock("one")
        .will("", [Reply::Cut("The first half of a long answer ".into()), Reply::Cut("The first half ".into())]);
    let log = Log::default();
    let answer = ask(&lab, o.clone(), &log).await.unwrap();
    assert_eq!(answer.cut.as_ref().unwrap().kind, ErrorKind::StreamInterrupted);
    assert_eq!(answer.response.message.text().trim(), "The first half of a long answer");
    assert_eq!((rows(&lab)[0].1.as_str(), lab.mock("two").seen().len()), ("partial", 0));
    assert!(rows(&lab)[0].2.unwrap() > 0, "an unknown use is counted, not taken for zero");
    // Where nobody was watching, another model may start over.
    lab.registry.wake(&lab.route_id("one", "deepseek-v4.1-flash")).unwrap();
    o.quiet = true;
    let answer = ask(&lab, o, &Log::default()).await.unwrap();
    assert_eq!((answer.route.provider_id.as_str(), answer.cut.is_none()), ("two", true));
}

#[tokio::test]
async fn stop_closes_the_connection() {
    let lab = Lab::with(&[("one", "gpt-oss-120b")]).await;
    lab.mock("one").will("", [Reply::Hang("Once upon a time ".into())]);
    let o = order(hello());
    let cancel = o.cancel.clone();
    let log = Log::default();
    let work = ask(&lab, o, &log);
    let stop = async {
        while log.text().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        cancel.cancel();
    };
    let (answer, ()) = tokio::join!(work, stop);
    let answer = answer.unwrap();
    assert_eq!(answer.cut.unwrap().kind, ErrorKind::Cancelled);
    assert_eq!(rows(&lab)[0].1, "cancelled");
    for _ in 0..100 {
        if lab.mock("one").stage().running == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(lab.mock("one").stage().running, 0, "the provider keeps writing");
    assert_eq!(
        lab.registry.route(&lab.route_id("one", "gpt-oss-120b")).unwrap().route.status,
        RouteStatus::Eligible,
        "Stop is not a failure"
    );
    let mut o = order(hello());
    o.cancel.cancel();
    o.wait = 60_000;
    assert_eq!(ask(&lab, o, &Log::default()).await.unwrap_err().kind, ErrorKind::Cancelled);
}

#[tokio::test]
async fn one_charge_and_the_route_is_out() {
    let lab = Lab::with(&[("one", "deepseek-v4.1-flash"), ("two", "gpt-oss-20b")]).await;
    lab.mock("one").stage().cost = Some(0.002);
    let mut o = order(hello());
    o.job.complexity = Complexity::High;
    let log = Log::default();
    assert_eq!(ask(&lab, o.clone(), &log).await.unwrap().route.provider_id, "one");
    assert!(log.all().iter().any(|e| matches!(e, RunEvent::Warning { code, .. } if code == "charged")));
    let route = lab.registry.route(&lab.route_id("one", "deepseek-v4.1-flash")).unwrap().route;
    assert_eq!(route.status, RouteStatus::Blocked);
    assert_eq!(ask(&lab, o, &Log::default()).await.unwrap().route.provider_id, "two");
    lab.registry.clear_suspension(&route.id).unwrap();
    assert_eq!(lab.registry.route(&route.id).unwrap().route.status, RouteStatus::Eligible);
}

#[tokio::test]
async fn a_model_that_costs_money_is_never_asked() {
    let mut lab = Lab::empty();
    lab.add("one", DAILY, "", vec![listed("deepseek-v4.1-flash", 128_000, "tools $")]).await;
    let error = ask(&lab, order(hello()), &Log::default()).await.unwrap_err();
    assert!(!error.reached && error.kind != ErrorKind::QuotaExhausted, "{error:?}");
    let mut o = order(hello());
    o.job.pinned = Some(lab.route_id("one", "deepseek-v4.1-flash"));
    let error = ask(&lab, o.clone(), &Log::default()).await.unwrap_err();
    assert!(error.message.contains("costs $"), "{error:?}");
    assert!(lab.mock("one").seen().is_empty());
    // Only a person who switched strict mode off and picked it by hand can use it.
    lab.settings.change(|s| s.cost.strict_free = false).unwrap();
    assert!(ask(&lab, order(hello()), &Log::default()).await.is_err());
    // The charge they agreed to is no reason to pause it.
    lab.mock("one").stage().cost = Some(0.002);
    for _ in 0..2 {
        let log = Log::default();
        assert_eq!(ask(&lab, o.clone(), &log).await.unwrap().response.usage.cost_usd, Some(0.002));
        assert!(!log.all().iter().any(|e| matches!(e, RunEvent::Warning { .. })));
    }
}

#[tokio::test]
async fn a_free_model_that_charges_is_out_even_when_strict_mode_is_off() {
    let lab = Lab::with(&[("one", "deepseek-v4.1-flash")]).await;
    lab.settings.change(|s| s.cost.strict_free = false).unwrap();
    lab.mock("one").stage().cost = Some(0.002);
    let mut o = order(hello());
    o.job.pinned = Some(lab.route_id("one", "deepseek-v4.1-flash"));
    let log = Log::default();
    ask(&lab, o.clone(), &log).await.unwrap();
    assert!(log.all().iter().any(|e| matches!(e, RunEvent::Warning { code, .. } if code == "charged")));
    assert!(ask(&lab, o, &Log::default()).await.unwrap_err().message.contains("Paused"));
}

/// An answer from another model than the one that was asked.
fn answered_by(model: &str, more: Value) -> Reply {
    let mut last =
        json!({ "id": "x", "model": model, "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }] });
    last.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
    let word = json!({ "id": "x", "model": model, "choices": [{ "index": 0, "delta": { "content": "Yes." } }] });
    Reply::sse(&format!("data: {word}\n\ndata: {last}\n\ndata: [DONE]\n\n"))
}

fn charged(log: &Log) -> Vec<String> {
    let all = log.all().into_iter();
    all.filter_map(|e| match e {
        RunEvent::Warning { code, message } if code == "charged" => Some(message),
        _ => None,
    })
    .collect()
}

#[tokio::test]
async fn another_model_that_answers_pauses_the_one_that_was_asked() {
    let lab = Lab::with(&[("one", "deepseek-v4.1-flash")]).await;
    let id = lab.route_id("one", "deepseek-v4.1-flash");
    let money = |funded| {
        let input = crate::registry::AccountInput { funded: Some(funded), ..Default::default() };
        lab.registry.change_account(lab.account("one"), &input).unwrap();
    };
    let answer = async |model: &str| {
        lab.mock("one").will("", [answered_by(model, json!({}))]);
        let log = Log::default();
        ask(&lab, order(hello()), &log).await.map(|_| charged(&log))
    };
    // Nothing can be charged where there is nothing.
    assert_eq!(answer("gpt-6.1-sol").await.unwrap(), [""; 0]);
    money(true);
    // The same model under its full name is the same model.
    assert_eq!(answer("deepseek/deepseek-v4.1-flash-20261214:free").await.unwrap(), [""; 0]);
    let warned = answer("gpt-6.1-sol").await.unwrap();
    assert!(warned.len() == 1 && warned[0].contains("let gpt-6.1-sol answer instead of"), "{warned:?}");
    let route = lab.registry.route(&id).unwrap().route;
    assert!(route.status == RouteStatus::Blocked && route.status_reasons[0].contains("gpt-6.1-sol"));
    assert!(ask(&lab, order(hello()), &Log::default()).await.is_err());
    // The user has looked at it. The same name is no news any more, another one is.
    lab.registry.clear_suspension(&id).unwrap();
    assert_eq!(answer("gpt-6.1-sol").await.unwrap(), [""; 0]);
    assert_eq!(answer("claude-opus-5.6").await.unwrap().len(), 1);
}

#[tokio::test]
async fn another_free_model_of_the_same_account_may_answer() {
    let mut lab = Lab::empty();
    let models = vec![listed("deepseek-v4.1-flash", 128_000, "tools"), listed("glm-5.3", 128_000, "tools")];
    let account = lab.add("one", DAILY, "", models).await;
    let input = crate::registry::AccountInput { funded: Some(true), ..Default::default() };
    lab.registry.change_account(&account, &input).unwrap();
    let mut o = order(hello());
    o.job.pinned = Some(lab.route_id("one", "deepseek-v4.1-flash"));
    lab.mock("one").will("", [answered_by("glm-5.3", json!({}))]);
    let log = Log::default();
    assert_eq!(ask(&lab, o, &log).await.unwrap().response.upstream_model.as_deref(), Some("glm-5.3"));
    assert_eq!(charged(&log), [""; 0]);
}

#[tokio::test]
async fn a_charge_for_nothing_is_noticed_too() {
    let lab = Lab::with(&[("one", "deepseek-v4.1-flash")]).await;
    let empty = json!({ "model": "deepseek-v4.1-flash", "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }],
        "usage": { "prompt_tokens": 9, "completion_tokens": 0, "cost": 0.01 } });
    lab.mock("one").will("", [Reply::sse(&format!("data: {empty}\n\ndata: [DONE]\n\n"))]);
    let log = Log::default();
    assert_eq!(ask(&lab, order(hello()), &log).await.unwrap_err().kind, ErrorKind::EmptyAnswer);
    assert!(charged(&log)[0].contains("a price of $0.01"), "{:?}", charged(&log));
    let route = lab.registry.route(&lab.route_id("one", "deepseek-v4.1-flash")).unwrap().route;
    assert!(route.suspended.is_some());
}

#[tokio::test]
async fn a_paid_plan_behind_a_free_account_stops_the_whole_account() {
    let mut lab = Lab::empty();
    let model = |id: &str| json!({ "id": id, "active": true, "context_window": 131_072 });
    let models = json!({ "data": [model("openai/gpt-oss-120b"), model("openai/gpt-oss-20b")] });
    let input = || crate::registry::AccountInput { key: Some("key-1234567".into()), ..Default::default() };
    let id = lab.add_built_in("groq", &[("/openai/v1/models", models)], input()).await;
    let ready = || lab.registry.routes(crate::registry::Which::All).unwrap().iter().filter(|v| v.verdict_ok()).count();
    assert_eq!(ready(), 2);
    lab.mock("groq").stage().headers = vec![("x-ratelimit-limit-tokens".into(), "250000".into())];
    let log = Log::default();
    ask(&lab, order(hello()), &log).await.unwrap();
    assert!(charged(&log)[0].contains("Nothing there is used until"), "{:?}", charged(&log));
    assert_eq!(ready(), 0);
    let facts = lab.registry.account(&id).unwrap().facts;
    assert!(facts.funded == Some(true) && facts.alarm.unwrap().contains("paid plan"));
    // It stays that way until the user says what the account has, whatever the list says in the meantime.
    lab.registry.refresh(&id).await.unwrap();
    let change = |label: Option<&str>, tier: Option<&str>| {
        let input = crate::registry::AccountInput {
            label: label.map(Into::into),
            tier: tier.map(Into::into),
            ..Default::default()
        };
        lab.registry.change_account(&id, &input).unwrap();
    };
    change(Some("Mine"), None);
    assert_eq!(ready(), 0);
    change(None, Some("free"));
    assert_eq!(ready(), 2);
}

#[tokio::test]
async fn silence_costs_what_was_planned() {
    let limits = r#"{ metric = "tokens_total", window = "day", limit = 100000, scope = "account", source = "published_provider_default" }"#;
    let mut lab = Lab::empty();
    lab.add("one", limits, "", vec![listed("gpt-oss-20b", 128_000, "")]).await;
    let used = || lab.quotas.account_levels(lab.account("one")).unwrap().iter().map(|l| l.used).sum::<f64>();
    // Refused before any work: nothing but the request itself.
    lab.mock("one").will("", [Reply::error(500, "boom")]);
    ask(&lab, order(hello()), &Log::default()).await.unwrap_err();
    assert_eq!(used(), 0.0);
    lab.registry.wake(&lab.route_id("one", "gpt-oss-20b")).unwrap();
    // Stopped while the provider was thinking about it, for all we know.
    lab.mock("one").will("", [Reply::Late(Duration::from_secs(20), Box::new(Reply::Text("Yes.".into())))]);
    let o = order(hello());
    let cancel = o.cancel.clone();
    let log = Log::default();
    let work = ask(&lab, o, &log);
    let stop = async {
        while lab.mock("one").seen().len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        cancel.cancel();
    };
    let (answer, ()) = tokio::join!(work, stop);
    assert_eq!(answer.unwrap_err().kind, ErrorKind::Cancelled);
    assert!(used() > 0.0);
}

/// What the lists of the providers looked like in December 2026, at the addresses where the app looks for them.
fn lists(id: &str) -> Vec<(&'static str, Value)> {
    let page = |name: &str| {
        let path = format!("{}/../../tests/fixtures/catalogues/{name}.json", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str::<Value>(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let named =
        |ids: &[&str]| json!({ "data": ids.iter().map(|id| json!({ "id": id, "active": true })).collect::<Vec<_>>() });
    match id {
        "aihubmix" => vec![("/api/v1/models", page(id)), ("/call/free_quota_config", page("aihubmix-limits"))],
        "dlnew" => vec![("/v1/providers", page(id)), ("/v1/plans", json!({ "noCard": { "countedTokens": 641_000 } }))],
        "experiential" => {
            let free = json!({ "models": [{ "slug": "gpt-6-luna" }], "continue_on_credits": false,
                "today": { "remaining_tokens": 990_000, "resets_at": "2026-12-25T00:00:00Z" } });
            vec![("/api/v1/credits", json!({ "data": { "plan": { "free_core": free } } }))]
        }
        "google" => {
            let model = json!({ "name": "models/gemini-3.8-flash", "displayName": "Gemini 3.8 Flash", "inputTokenLimit": 1_048_576,
                "outputTokenLimit": 65_536, "supportedGenerationMethods": ["generateContent"], "thinking": true });
            vec![("/v1beta/models", json!({ "models": [model] }))]
        }
        "groq" => vec![("/openai/v1/models", named(&["openai/gpt-oss-120b", "openai/gpt-oss-20b"]))],
        "inferaft" => vec![("/v1/models", named(&["deepseek-v4.1-flash"]))],
        "kenari" => vec![("/v1/models", page(id)), ("/api/public/pricing", page("kenari-limits"))],
        "llmgateway" => {
            // None of its models was free that day. This is for the day one is again.
            let mut models = page(id);
            let all = models["data"].as_array_mut().unwrap();
            all.iter_mut().find(|m| m["context_length"].is_u64()).unwrap()["free"] = true.into();
            vec![("/v1/models", models)]
        }
        "novai" => vec![("/v1/models", page(id))],
        "nvidia" => vec![("/v1/models", named(&["qwen/qwen4-35b-a3b"]))],
        "openrouter" => {
            let key = json!({ "data": { "free_model_daily_requests": { "limit": 50, "remaining": 50 } } });
            vec![("/api/v1/models", page(id)), ("/api/v1/key", key)]
        }
        _ => panic!("what does the list of {id} look like?"),
    }
}

#[tokio::test]
async fn every_provider_in_the_app_can_be_used_once_it_is_connected() {
    let mut not_at_once = Vec::new();
    for profile in providers::profile::built_in() {
        let mut lab = Lab::empty();
        let id = profile.id.as_str();
        // What the window asks for, answered as the notes there advise.
        let input = crate::registry::AccountInput {
            key: Some("key-1234567".into()),
            funded: profile.asks_money(&profile.tier[0]).then_some(false),
            settings_off: match &profile.overage {
                domain::cost::Overage::Setting { setting } => Some(vec![setting.clone()]),
                _ => None,
            },
            ..Default::default()
        };
        let account = lab.add_built_in(id, &lists(id), input).await;
        let ready = || {
            let all = lab.registry.routes(crate::registry::Which::All).unwrap();
            all.into_iter().filter(|v| v.verdict_ok()).map(|v| v.route).collect::<Vec<_>>()
        };
        if ready().is_empty() {
            not_at_once.push(id.to_string());
            lab.settings
                .change(|s| {
                    s.cost.classes.push(domain::cost::CostClass::TrialCredit);
                    s.cost.use_case = domain::cost::UseCase::Research;
                })
                .unwrap();
        }
        let ready = ready();
        assert!(!ready.is_empty(), "nothing of {id} can be used: {:?}", lab.registry.account(&account).unwrap());
        if id == "google" {
            let answer = json!({ "candidates": [{ "content": { "parts": [{ "text": "Hello." }], "role": "model" }, "finishReason": "STOP" }],
                "usageMetadata": { "promptTokenCount": 5, "candidatesTokenCount": 2, "totalTokenCount": 7 }, "modelVersion": "gemini-3.8-flash" });
            lab.mock(id).will("", [Reply::sse(&format!("data: {answer}\n\n"))]);
        }
        let log = Log::default();
        let answer = ask(&lab, order(hello()), &log).await.unwrap_or_else(|e| panic!("{id}: {e:?}"));
        assert!(!answer.response.message.text().is_empty() && charged(&log).is_empty(), "{id}: {:?}", log.all());
        assert_eq!(lab.registry.account(&account).unwrap().status, "WORKING", "{id}");
    }
    // A trial that never renews, and one that is for research only.
    assert_eq!(not_at_once, ["aihubmix", "nvidia"]);
}

#[tokio::test]
async fn short_limits_are_waited_for_and_long_ones_are_not() {
    let mut lab = Lab::empty();
    let limits = r#"{ metric = "requests", window = "2s", limit = 1, scope = "account", source = "published_provider_default" }"#;
    lab.add("one", limits, "", vec![listed("gpt-oss-20b", 128_000, "")]).await;
    let mut o = order(hello());
    assert!(ask(&lab, o.clone(), &Log::default()).await.is_ok());
    let error = ask(&lab, o.clone(), &Log::default()).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::QuotaExhausted);
    assert!(error.retry_at.is_some());
    o.wait = 10_000;
    let (start, log) = (Instant::now(), Log::default());
    assert!(ask(&lab, o, &log).await.is_ok());
    assert!(start.elapsed() > Duration::from_millis(900), "{:?}", start.elapsed());
    assert_eq!(log.all().iter().filter(|e| matches!(e, RunEvent::Waiting { .. })).count(), 1);
    assert_eq!(lab.mock("one").seen().len(), 2);
}

/// A model may cost money by the time a request that waited has its turn, or the user may have switched its provider off.
#[tokio::test]
async fn whoever_waited_is_looked_at_again_before_anything_is_sent() {
    for paid in [true, false] {
        let mut lab = Lab::empty();
        let limits = r#"{ metric = "requests", window = "2s", limit = 1, scope = "account", source = "published_provider_default" }"#;
        lab.add("one", limits, "", vec![listed("gpt-oss-20b", 128_000, "")]).await;
        assert!(ask(&lab, order(hello()), &Log::default()).await.is_ok());
        let log = Log::default();
        let waiting = ask(&lab, Order { wait: 10_000, ..order(hello()) }, &log);
        let change = async {
            for _ in 0..200 {
                if log.all().iter().any(|e| matches!(e, RunEvent::Waiting { .. })) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            if paid {
                lab.mock("one").stage().models = Some(json!({ "data": [listed("gpt-oss-20b", 128_000, "$")] }));
                lab.registry.refresh(lab.account("one")).await.unwrap();
            } else {
                lab.registry.set_provider_enabled("one", false).unwrap();
            }
        };
        let (answer, ()) = tokio::join!(waiting, change);
        let error = answer.expect_err("it may not be asked any more");
        assert_eq!((error.kind, error.reached), (ErrorKind::AccountNotEligible, false), "{}", error.message);
        let why =
            if paid { "None of your providers has a free model" } else { "cannot be asked now. Switched off by you." };
        assert!(error.message.contains(why), "{}", error.message);
        assert_eq!(lab.mock("one").seen().len(), 1);
    }
}

#[tokio::test]
async fn many_at_once_stay_inside_every_limit() {
    let mut lab = Lab::empty();
    let limits = r#"{ metric = "concurrent", window = "in_flight", limit = 2, scope = "account", source = "published_provider_default" },
                    { metric = "requests", window = "day", limit = 9, scope = "account", source = "published_provider_default" }"#;
    lab.add("one", limits, "", vec![listed("gpt-oss-20b", 128_000, "")]).await;
    lab.mock("one")
        .will("", (0..20).map(|_| Reply::Late(Duration::from_millis(40), Box::new(Reply::Text("Yes.".into())))));
    let log = Log::default();
    let (lab, log) = (&lab, &log);
    let mut set = Vec::new();
    for _ in 0..14 {
        let mut o = order(hello());
        o.wait = 15_000;
        set.push(async move { ask(lab, o, log).await });
    }
    let mut good = 0;
    let mut left_out = 0;
    // All of them at the same time.
    let mut all = Box::pin(async {
        let mut tasks: Vec<_> = set.into_iter().map(Box::pin).collect();
        let mut out = Vec::new();
        std::future::poll_fn(|cx| {
            tasks.retain_mut(|t| match t.as_mut().poll(cx) {
                std::task::Poll::Ready(r) => {
                    out.push(r);
                    false
                }
                std::task::Poll::Pending => true,
            });
            if tasks.is_empty() { std::task::Poll::Ready(()) } else { std::task::Poll::Pending }
        })
        .await;
        out
    });
    for result in all.as_mut().await {
        match result {
            Ok(_) => good += 1,
            Err(e) => {
                assert_eq!(e.kind, ErrorKind::QuotaExhausted);
                left_out += 1;
            }
        }
    }
    assert_eq!((good, left_out), (9, 5));
    assert_eq!(lab.mock("one").seen().len(), 9);
    assert!(lab.mock("one").stage().most_running <= 2);
}

#[tokio::test]
async fn the_model_the_user_chose_is_not_swapped() {
    let lab = Lab::with(&[("one", "gpt-oss-20b"), ("two", "deepseek-v4.1-flash")]).await;
    let mut o = order(hello());
    o.job.pinned = Some(lab.route_id("one", "gpt-oss-20b"));
    assert_eq!(ask(&lab, o.clone(), &Log::default()).await.unwrap().route.provider_id, "one");
    lab.mock("one")
        .will("", [Reply::error(400, "bad field"), Reply::error(500, "boom"), Reply::Text("Back again.".into())]);
    assert_eq!(ask(&lab, o.clone(), &Log::default()).await.unwrap_err().kind, ErrorKind::InvalidRequest);
    // After a hiccup it is asked again by itself, after a short pause.
    o.wait = 20_000;
    let answer = ask(&lab, o, &Log::default()).await.unwrap();
    assert_eq!((answer.response.message.text().as_str(), answer.attempts), ("Back again.", 2));
    assert!(lab.mock("two").seen().is_empty());
}

#[tokio::test]
async fn tool_calls_arrive_whole_and_broken_ones_are_noticed() {
    let lab = Lab::with(&[("one", "gpt-oss-120b")]).await;
    let mut request = hello();
    request.tools = vec![ToolSpec {
        name: "read_file".into(),
        description: "Reads".into(),
        parameters: json!({ "type": "object" }),
    }];
    lab.mock("one").will(
        "",
        [
            Reply::Tools(vec![
                ("read_file".into(), "{\"path\": \"a.txt\"}".into()),
                ("read_file".into(), String::new()),
            ]),
            Reply::Tools(vec![("read_file".into(), "{\"path\": ".into())]),
        ],
    );
    let answer = ask(&lab, order(request.clone()), &Log::default()).await.unwrap();
    let calls = &answer.response.message.tool_calls;
    assert_eq!(
        (calls[0].arguments.as_str(), calls[1].arguments.as_str(), answer.response.finish),
        ("{\"path\": \"a.txt\"}", "{}", Finish::ToolCalls)
    );
    ask(&lab, order(request), &Log::default()).await.unwrap();
    assert_eq!(rows(&lab)[1].3.as_deref(), Some("invalid_tool_call"));
}

#[tokio::test]
async fn a_shape_is_put_into_words_for_models_that_only_know_json() {
    let mut lab = Lab::empty();
    lab.add("one", DAILY, "", vec![listed("gpt-oss-20b", 128_000, "response_format")]).await;
    lab.mock("one").will("", [Reply::Text("Sure! ```json\n{\"title\": \"Tea\"}\n```".into())]);
    let mut request = hello();
    request.response_format = Some(ResponseFormat::Schema {
        name: "t".into(),
        schema: json!({ "type": "object", "properties": { "title": { "type": "string" } } }),
    });
    let answer = ask(&lab, order(request), &Log::default()).await.unwrap();
    assert_eq!(answer.response.message.text(), "{\"title\": \"Tea\"}");
    let sent = lab.mock("one").seen().pop().unwrap().body;
    assert_eq!(sent["response_format"]["type"], "json_object");
    assert!(sent["messages"][0]["content"].to_string().contains("JSON Schema"));
}

#[tokio::test]
async fn thinking_never_takes_the_whole_answer() {
    let mut lab = Lab::empty();
    let field = "[request]\nthinking_limit_field = \"most_thoughts\"";
    lab.add("one", DAILY, field, vec![listed("thinks", 128_000, "reasoning"), listed("quick", 128_000, "")]).await;
    let sent = async |model: &str, effort: Option<&str>, complexity: Complexity| {
        let mut request = ChatRequest { max_output_tokens: Some(1_600), ..hello() };
        request.reasoning_effort = effort.map(str::to_string);
        let mut order = order(request);
        order.job.only = vec![lab.route_id("one", model)];
        order.job.complexity = complexity;
        ask(&lab, order, &Log::default()).await.unwrap();
        lab.mock("one").seen().pop().unwrap().body["most_thoughts"].as_u64()
    };
    assert_eq!(sent("thinks", None, Complexity::High).await, Some(800));
    assert_eq!(sent("thinks", None, Complexity::Medium).await, Some(400));
    assert_eq!(sent("thinks", Some("low"), Complexity::High).await, Some(200), "what the user wants counts");
    assert_eq!(sent("quick", None, Complexity::High).await, None);
}

/// Writes down what the log would get.
#[derive(Clone, Default)]
struct Ear(Arc<Mutex<String>>);

impl tracing::field::Visit for Ear {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        self.0.lock().unwrap().push_str(&format!("{field}={value:?} "));
    }
}
impl tracing::Subscriber for Ear {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        event.record(&mut self.clone());
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

#[tokio::test]
async fn the_log_has_no_words_of_the_user_unless_they_want_it() {
    // While there is only one listener, the library asks just the thread that passes a line of the log first, and
    // remembers the answer. That can be another test, where nobody listens. With two it asks both of them.
    let _second = tracing::Dispatch::new(Ear::default());
    let ear = Ear::default();
    let _listens = tracing::subscriber::set_default(ear.clone());
    for (on, times) in [(false, 0), (true, 1)] {
        let lab = Lab::with(&[("one", "deepseek-v4.1-flash"), ("two", "gpt-oss-20b")]).await;
        lab.settings.change(|s| s.data.log_words = on).unwrap();
        lab.mock("one").will("", [Reply::error(500, "Cannot read: Say hello")]);
        lab.mock("two").will("", [Reply::Text("A private answer".into())]);
        ear.0.lock().unwrap().clear();
        let mut order = order(ChatRequest { messages: vec![Message::user("Greet me")], ..Default::default() });
        order.job.complexity = Complexity::High;
        assert_eq!(ask(&lab, order, &Log::default()).await.unwrap().attempts, 2);
        let said = ear.0.lock().unwrap().clone();
        assert!(said.contains("asks") && said.contains("ProviderUnavailable"), "{said}");
        // Both providers were asked the question.
        let count = |words: &str| said.matches(words).count();
        assert_eq!(
            (count("Greet me"), count("Say hello"), count("A private answer")),
            (2 * times, times, times),
            "{said}"
        );
    }
}

#[test]
fn the_nearest_effort_is_chosen() {
    let known: Vec<String> = ["low", "medium", "high"].map(String::from).into();
    assert_eq!(nearest("minimal", &known).as_deref(), Some("low"));
    assert_eq!(nearest("max", &known).as_deref(), Some("high"));
    assert_eq!(nearest("medium", &["low".into(), "high".into()]).as_deref(), Some("low"));
    assert_eq!(nearest("high", &[]), None);
    assert_eq!(nearest("odd", &known), None);
}

/// A question with a step of another model behind it.
fn with_a_step() -> ChatRequest {
    let call = ToolCall { id: "c1".into(), name: "read_file".into(), arguments: "{\"path\":\"a.txt\"}".into() };
    let step = Message { tool_calls: vec![call.clone()], ..Message::assistant("I look.") };
    let messages =
        vec![Message::system("Help."), Message::user("What does a.txt say?"), step, Message::tool(&call, "one")];
    ChatRequest { messages, ..Default::default() }
}

#[tokio::test]
async fn a_server_that_cannot_read_the_steps_gets_them_in_another_form() {
    let last = |lab: &Lab, id: &str| lab.mock(id).seen().last().unwrap().body["messages"].as_array().unwrap().clone();
    let refusals = [
        (400, "This model only supports single tool-calls at once!"),
        (422, "messages.2: unknown role"),
        (500, "Conversation roles must alternate user/assistant/user/assistant/..."),
    ];
    for (status, words) in refusals {
        let lab = Lab::with(&[("one", "qwen4-35b")]).await;
        lab.mock("one").will("", [Reply::error(status, words), Reply::Text("It says one.".into())]);
        let answer = ask(&lab, order(with_a_step()), &Log::default()).await.unwrap();
        assert_eq!((answer.response.message.text().as_str(), answer.attempts), ("It says one.", 2), "{words}");
        let sent = last(&lab, "one");
        assert_eq!(sent.len(), 2, "one question with everything in it: {sent:?}");
        let question = sent[1]["content"].as_str().unwrap();
        for part in ["What does a.txt say?", "I look.", "read_file {\"path\":\"a.txt\"}", "[read_file returned:]\none"]
        {
            assert!(question.contains(part), "{part} is not in {question}");
        }
        // It is known from now on, so the next one does not have to be refused first.
        assert_eq!(ask(&lab, order(with_a_step()), &Log::default()).await.unwrap().attempts, 1);
        assert_eq!(last(&lab, "one").len(), 2);
    }

    // Some want to see thoughts with every step. The steps of other models have none.
    let lab = Lab::with(&[("one", "qwen4-35b")]).await;
    let missing = "The reasoning_content in the thinking mode must be passed back to the API.";
    lab.mock("one").will("", [Reply::error(400, missing), Reply::Text("It says one.".into())]);
    ask(&lab, order(with_a_step()), &Log::default()).await.unwrap();
    let sent = last(&lab, "one");
    assert_eq!((sent.len(), sent[2]["reasoning_content"].as_str()), (4, Some(" ")));
}

#[tokio::test]
async fn one_other_model_is_asked_when_a_request_is_refused() {
    let lab = Lab::with(&[("one", "gpt-oss-20b"), ("two", "deepseek-v4.1-flash"), ("three", "qwen4-35b")]).await;
    for id in ["one", "two", "three"] {
        lab.mock(id).thinks(|_| Some(Reply::error(400, "Invalid schema for the function read_file.")));
    }
    let asked = |lab: &Lab| {
        ["one", "two", "three"]
            .iter()
            .map(|id| lab.mock(id).seen().iter().filter(|s| s.path.contains("chat")).count())
            .sum::<usize>()
    };
    let log = Log::default();
    assert_eq!(ask(&lab, order(hello()), &log).await.unwrap_err().kind, ErrorKind::InvalidRequest);
    assert_eq!((log.failed().len(), asked(&lab)), (2, 2), "not all of them");
    // Another program has made the mistake itself, so it hears about it at once.
    let mut o = order(hello());
    o.purpose = "api".into();
    ask(&lab, o, &Log::default()).await.unwrap_err();
    assert_eq!(asked(&lab), 3);
}
