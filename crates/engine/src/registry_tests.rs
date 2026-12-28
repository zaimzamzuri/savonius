use super::*;
use crate::testkit::{DAILY, Lab, listed, profile_text};
use store::SecretStore;

fn key(text: &str) -> AccountInput {
    AccountInput { key: Some(text.into()), funded: Some(false), ..Default::default() }
}

fn status(lab: &Lab, id: &str, model: &str) -> (RouteStatus, String) {
    let route = lab.registry.route(&lab.route_id(id, model)).unwrap().route;
    (route.status, route.status_reasons.join(" "))
}

#[tokio::test]
async fn an_account_is_checked_and_its_key_stays_in_the_vault() {
    let lab = Lab::with(&[("one", "gpt-oss-120b")]).await;
    let account = lab.registry.account(lab.account("one")).unwrap();
    assert_eq!((account.status.as_str(), account.has_key, account.label.as_str()), ("WORKING", true, "one"));
    assert!(account.verified_at.is_some());
    assert_eq!(lab.secrets.get(&account.id).unwrap().as_deref(), Some("key-of-one-123456"));
    let everything: String = lab
        .db
        .read(|c| {
            let mut out = String::new();
            for table in ["providers", "provider_accounts", "model_routes", "settings", "audit"] {
                let mut s = c.prepare(&format!("SELECT * FROM {table}"))?;
                let n = s.column_count();
                let mut rows = s.query([])?;
                while let Some(r) = rows.next()? {
                    for i in 0..n {
                        out.push_str(&format!("{:?}", r.get_ref(i)?));
                    }
                }
            }
            Ok(out)
        })
        .unwrap();
    assert!(!everything.contains("key-of-one"), "the key is in the database");
    lab.registry.remove_account(&account.id).unwrap();
    assert_eq!(lab.secrets.get(&account.id).unwrap(), None);
    assert!(lab.registry.routes(Which::All).unwrap().is_empty());
}

#[tokio::test]
async fn a_wrong_key_is_noticed_at_once() {
    let lab = Lab::with(&[("one", "gpt-oss-120b")]).await;
    assert!(lab.registry.connect("one", &AccountInput::default()).unwrap_err().to_string().contains("API key"));
    assert!(lab.registry.connect("nobody", &key("x")).is_err());
    let bad = lab.registry.connect("one", &key("bad")).unwrap();
    assert_eq!(lab.registry.refresh(&bad.id).await.unwrap_err().kind, ErrorKind::AuthenticationFailed);
    assert_eq!(lab.registry.account(&bad.id).unwrap().status, "FAILED");
    // A new key starts with a clean slate.
    let fixed = lab.registry.change_account(&bad.id, &key("good-key-123")).unwrap();
    assert_eq!((fixed.status.as_str(), fixed.note), ("UNVERIFIED", None));
    lab.registry.refresh(&bad.id).await.unwrap();
    assert_eq!(lab.registry.account(&bad.id).unwrap().status, "WORKING");
}

/// macOS asks its user whether a new version may read the keys, and they can say no.
#[tokio::test]
async fn the_app_starts_also_when_it_may_not_read_its_keys() {
    let lab = Lab::with(&[("one", "gpt-oss-120b")]).await;
    let ready = |desk: &crate::desk::Desk| {
        let routes = desk.registry.routes(Which::All).unwrap();
        routes.iter().filter(|r| r.route.status == RouteStatus::Eligible).count()
    };
    assert_eq!(ready(&lab.desk), 1);
    lab.secrets.close(true);
    let closed = lab.start_again();
    let account = closed.registry.account(lab.account("one")).unwrap();
    assert_eq!((account.status.as_str(), ready(&closed)), ("FAILED", 0));
    let why = account.note.unwrap();
    assert!(why.starts_with("The app could not read the key") && why.ends_with(": nobody is let in.)"), "{why}");
    // At its next start it is let in, and goes on as if nothing had been.
    lab.secrets.close(false);
    let open = lab.start_again();
    let account = open.registry.account(lab.account("one")).unwrap();
    assert_eq!((account.status.as_str(), account.note.as_deref(), ready(&open)), ("UNVERIFIED", None, 1));
    assert!(!open.redactor.clean("It is key-of-one-123456.").contains("key-of-one"), "it is a secret again");
    // The key may also be gone by then.
    lab.secrets.close(true);
    lab.start_again();
    lab.secrets.close(false);
    lab.secrets.delete(lab.account("one")).unwrap();
    let account = lab.start_again().registry.account(lab.account("one")).unwrap();
    assert_eq!(account.note.as_deref(), Some(crate::registry::KEY_IS_GONE));
}

#[tokio::test]
async fn a_model_that_starts_to_cost_money_is_out_at_once() {
    let lab = Lab::with(&[("one", "glm-5.3")]).await;
    assert_eq!(status(&lab, "one", "glm-5.3").0, RouteStatus::Eligible);
    let account = lab.account("one").to_string();
    let set = |models: Vec<Value>| lab.mock("one").stage().models = Some(json!({ "data": models }));
    set(vec![listed("glm-5.3", 128_000, "tools $"), listed("glm-5.4", 128_000, "tools")]);
    let report = lab.registry.refresh(&account).await.unwrap();
    assert_eq!(
        (report.models, report.free, report.new_free, report.no_longer_free),
        (2, 1, vec!["glm-5.4".to_string()], vec!["glm-5.3".to_string()])
    );
    let (now, why) = status(&lab, "one", "glm-5.3");
    assert_eq!(now, RouteStatus::Paid);
    assert!(why.contains("costs $"), "{why}");
    assert_eq!(lab.registry.routes(Which::NotPaid).unwrap().len(), 1);
    // A model without any price is not taken for free either.
    let mut silent = listed("glm-5.4", 128_000, "tools");
    silent["pricing"] = json!({});
    set(vec![silent]);
    lab.registry.refresh(&account).await.unwrap();
    assert_eq!(status(&lab, "one", "glm-5.3").0, RouteStatus::Discontinued);
    let free = lab.registry.account(&account).unwrap().facts.funded;
    assert_eq!((free, status(&lab, "one", "glm-5.4").0), (Some(false), RouteStatus::Unverified));
    let audit: i64 = lab
        .db
        .read(|c| Ok(c.query_row("SELECT count(*) FROM audit WHERE kind = 'models_changed'", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(audit, 2);
}

#[tokio::test]
async fn what_the_user_knows_better_comes_first() {
    let lab = Lab::with(&[("one", "glm-5.3")]).await;
    let id = lab.route_id("one", "glm-5.3");
    lab.registry
        .set_user_caps(
            &id,
            Some(Capabilities { tools: Some(false), context_window: Some(9_000), ..Default::default() }),
        )
        .unwrap();
    lab.registry.refresh(lab.account("one")).await.unwrap();
    let caps = lab.registry.route(&id).unwrap().route.caps;
    assert_eq!((caps.tools, caps.context_window, caps.max_output), (Some(false), Some(9_000), Some(8_192)));
    lab.registry.set_user_caps(&id, None).unwrap();
    assert_eq!(lab.registry.route(&id).unwrap().route.caps.tools, Some(true));
    lab.registry.learn_no_tools(&id).unwrap();
    assert_eq!(lab.registry.route(&id).unwrap().route.caps.tools, Some(false));
    lab.registry.set_route_enabled(&id, false).unwrap();
    assert_eq!(status(&lab, "one", "glm-5.3").1, "Switched off by you.");
    lab.registry.set_route_enabled(&id, true).unwrap();
    lab.registry.set_provider_enabled("one", false).unwrap();
    assert_eq!(status(&lab, "one", "glm-5.3").1, "Switched off by you.");
    assert!(lab.registry.set_route_enabled("nothing", true).is_err());
}

#[tokio::test]
async fn another_plan_brings_other_limits() {
    let lab = Lab::with(&[("one", "glm-5.3")]).await;
    let limits = || {
        let route = lab.registry.route(&lab.route_id("one", "glm-5.3")).unwrap().route;
        route.constraints.iter().filter(|c| c.metric == Metric::Requests).count()
    };
    assert_eq!(limits(), 1);
    let account = lab
        .registry
        .change_account(lab.account("one"), &AccountInput { tier: Some("plus".into()), ..Default::default() })
        .unwrap();
    assert_eq!((limits(), account.facts.funded), (0, Some(true)), "the plan says that money is on the account");
    assert!(
        lab.registry
            .change_account(lab.account("one"), &AccountInput { tier: Some("gold".into()), ..Default::default() })
            .is_err()
    );
}

#[tokio::test]
async fn the_users_own_profiles_are_read_and_bad_ones_named() {
    let lab = Lab::empty();
    let good = profile_text("mine", "http://127.0.0.1:9/v1", DAILY, "");
    assert_eq!(lab.registry.save_profile(&good).unwrap(), "mine");
    assert_eq!(lab.registry.profile("mine").unwrap().name, "mine");
    assert!(lab.registry.save_profile("schema = 1").is_err());
    let folder = lab.folder.join("providers");
    std::fs::write(folder.join("broken.toml"), "schema = ").unwrap();
    std::fs::write(
        folder.join("old.toml"),
        profile_text("groq", "http://127.0.0.1:9/v1", DAILY, "")
            .replace("version = \"2026-12-23\"", "version = \"2020-01-01\""),
    )
    .unwrap();
    lab.registry.load_profiles().unwrap();
    let problems = lab.registry.profile_problems();
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(
        lab.registry.profile("groq").unwrap().base_url.starts_with("https://api.groq.com"),
        "an older file does not replace the app's own"
    );
    assert_eq!(lab.registry.profiles().len(), 12);
}

#[tokio::test]
async fn too_many_requests_again_and_again_rest_a_route_longer_each_time() {
    let clock = domain::clock::ManualClock::at_time("2026-12-24T10:00:00Z");
    let mut lab = Lab::at(clock.clone());
    lab.add("one", "", "", vec![listed("glm-5.3", 128_000, "tools")]).await;
    let id = lab.route_id("one", "glm-5.3");
    let route = lab.registry.route(&id).unwrap().route;
    // The provider does not say until when.
    let refused = || {
        lab.registry.note_failure(&route, &ProviderError::new(ErrorKind::RateLimited, "slow down"), false).unwrap();
        let state = lab.registry.route(&id).unwrap().state;
        assert_eq!(state.failures, 0, "a used-up limit is no fault of the route");
        (state.cooldown_until.unwrap() - domain::clock::Clock::now(&*clock)) / 1_000
    };
    let fits =
        |pause: i64, seconds: i64| assert!((seconds..=seconds * 5 / 4).contains(&pause), "{pause} for {seconds}");
    for seconds in [20, 40, 80, 160, 320, 600, 600] {
        let pause = refused();
        fits(pause, seconds);
        // Others that were under way at the same moment change nothing.
        fits(refused(), seconds);
        clock.advance((pause + 200) * 1_000);
    }
    lab.registry.note_success(&id, domain::clock::Clock::now(&*clock), None).unwrap();
    clock.advance(1_000);
    fits(refused(), 20);
}

#[tokio::test]
async fn failures_rest_a_route_longer_and_longer() {
    let lab = Lab::with(&[("one", "glm-5.3")]).await;
    let id = lab.route_id("one", "glm-5.3");
    let route = lab.registry.route(&id).unwrap().route;
    let now = domain::clock::Clock::now(&domain::clock::SystemClock);
    let mut last = 0;
    for expected in [RouteStatus::Degraded, RouteStatus::Degraded, RouteStatus::Offline] {
        lab.registry.note_failure(&route, &ProviderError::new(ErrorKind::ProviderUnavailable, "boom"), false).unwrap();
        let view = lab.registry.route(&id).unwrap();
        assert_eq!(view.route.status, expected);
        let pause = view.state.cooldown_until.unwrap() - now;
        assert!(pause > last, "{pause} after {last}");
        last = pause;
    }
    assert!(last < 20_000);
    lab.registry.note_success(&id, lab.clock.now(), None).unwrap();
    let view = lab.registry.route(&id).unwrap();
    assert_eq!((view.route.status, view.state.failures), (RouteStatus::Eligible, 0));
    // A refused tool request says that this endpoint has no tools, whatever its list claims.
    lab.registry
        .note_failure(&route, &ProviderError::new(ErrorKind::UnsupportedCapability, "no tools here"), true)
        .unwrap();
    assert_eq!(lab.registry.route(&id).unwrap().route.caps.tools, Some(false));
}

/// Whoever closed a game and asked again waited for up to 110 seconds, although the model had room by then.
#[tokio::test]
async fn a_model_of_ones_own_rests_only_briefly() {
    let lab = Lab::with(&[("one", "glm-5.3")]).await;
    let id = lab.route_id("one", "glm-5.3");
    let route = lab.registry.route(&id).unwrap().route;
    for _ in 0..8 {
        let error = ProviderError::not_sent(ErrorKind::LocalModelFailed, "There is not enough free memory.");
        lab.registry.note_failure(&route, &error, false).unwrap();
    }
    let pause = lab.registry.route(&id).unwrap().state.cooldown_until.unwrap() - lab.clock.now();
    assert!((1..=18_750).contains(&pause), "{pause}");
}

fn said(key: &str, funded: Option<bool>) -> AccountInput {
    AccountInput { key: Some(key.into()), funded, ..Default::default() }
}

#[tokio::test]
async fn money_on_the_account_counts_whatever_the_plan_is_called() {
    let mut lab = Lab::empty();
    let models = json!({ "data": [{ "id": "deepseek-v4.1-flash" }] });
    // This provider goes on with credits when the free tokens are used up.
    let id = lab.add_built_in("inferaft", &[("/v1/models", models)], said("key-1234567", None)).await;
    let funded = |answer: Option<bool>| {
        let account = lab.registry.change_account(&id, &AccountInput { funded: answer, ..Default::default() }).unwrap();
        (account.facts.funded, status(&lab, "inferaft", "deepseek-v4.1-flash").0)
    };
    assert_eq!(funded(None), (None, RouteStatus::Blocked), "nobody said anything");
    assert_eq!(funded(Some(false)), (Some(false), RouteStatus::Eligible));
    assert_eq!(funded(Some(true)), (Some(true), RouteStatus::Blocked));
    // Another name is no answer to the question.
    assert_eq!(funded(None), (Some(true), RouteStatus::Blocked));
}

#[tokio::test]
async fn changing_an_account_proves_no_price() {
    let lab = Lab::with(&[("one", "glm-5.3")]).await;
    let account = lab.account("one").to_string();
    let mut silent = listed("glm-5.4", 128_000, "tools");
    silent["pricing"] = json!({});
    let models = vec![listed("glm-5.3", 128_000, "tools"), silent, listed("glm-6", 128_000, "tools $")];
    lab.mock("one").stage().models = Some(json!({ "data": models }));
    lab.registry.refresh(&account).await.unwrap();
    let all = || ["glm-5.3", "glm-5.4", "glm-6"].map(|m| status(&lab, "one", m).0);
    let before = all();
    assert_eq!(before, [RouteStatus::Eligible, RouteStatus::Unverified, RouteStatus::Paid]);
    lab.registry.change_account(&account, &AccountInput { label: Some("Mine".into()), ..Default::default() }).unwrap();
    assert_eq!(all(), before);
}

#[tokio::test]
async fn a_plan_that_is_paid_makes_every_model_paid() {
    let mut lab = Lab::empty();
    let models = json!({ "data": [{ "id": "openai/gpt-oss-120b", "active": true }] });
    let id = lab.add_built_in("groq", &[("/openai/v1/models", models)], said("key-1234567", None)).await;
    let model = "openai/gpt-oss-120b";
    assert_eq!(status(&lab, "groq", model).0, RouteStatus::Eligible);
    let plan = |tier: &str| AccountInput { tier: Some(tier.into()), ..Default::default() };
    let account = lab.registry.change_account(&id, &plan("developer")).unwrap();
    assert_eq!((account.facts.funded, status(&lab, "groq", model).0), (Some(true), RouteStatus::Paid));
    let account = lab.registry.change_account(&id, &plan("free")).unwrap();
    assert_eq!((account.facts.funded, status(&lab, "groq", model).0), (Some(false), RouteStatus::Eligible));
}

#[tokio::test]
async fn what_the_user_changes_while_the_provider_answers_stays() {
    let lab = Lab::with(&[("one", "glm-5.3")]).await;
    let (account, profile) = (lab.account("one"), lab.registry.profile("one").unwrap());
    let entries = lab.registry.client.catalogue(&profile, Some("key")).await.unwrap();
    // The answer is on its way, and in the meantime:
    let change = AccountInput { tier: Some("plus".into()), settings_off: Some(vec!["A".into()]), ..Default::default() };
    lab.registry.change_account(account, &change).unwrap();
    let state = AccountState { settings_off: vec!["B".into()], ..Default::default() };
    lab.registry.take_over(&profile, account, Some(&state), &entries, LiveNumbers::default()).unwrap();
    let facts = lab.registry.account(account).unwrap().facts;
    assert_eq!((facts.tier.as_str(), facts.funded, facts.settings_off.join("")), ("plus", Some(true), "AB".into()));
    let route = lab.registry.route(&lab.route_id("one", "glm-5.3")).unwrap().route;
    assert!(route.constraints.iter().all(|c| c.metric != Metric::Requests), "the limits of the new plan");
}

#[tokio::test]
async fn a_changed_profile_reaches_the_accounts_that_are_there() {
    let lab = Lab::with(&[("one", "glm-5.3")]).await;
    let (id, address) = (lab.route_id("one", "glm-5.3"), lab.mock("one").base_url());
    lab.registry
        .change_account(lab.account("one"), &AccountInput { funded: Some(true), ..Default::default() })
        .unwrap();
    assert_eq!(status(&lab, "one", "glm-5.3").0, RouteStatus::Eligible);
    // A new version of the app has learned that this provider charges after all.
    let text = profile_text("one", &address, DAILY, "");
    lab.registry.save_profile(&text.replace(r#"kind = "stops""#, r#"kind = "charges""#)).unwrap();
    assert_eq!(status(&lab, "one", "glm-5.3").0, RouteStatus::Blocked);
    assert!(!lab.registry.is_stale(lab.account("one")));
    // Or that its list has to be read in another way. What the old way found is no proof any more.
    let moved = text.replace(r#"at = "/pricing""#, r#"at = "/cost""#);
    lab.registry.save_profile(&moved).unwrap();
    assert_eq!(status(&lab, "one", "glm-5.3").0, RouteStatus::Unverified);
    assert!(lab.start_again().registry.is_stale(lab.account("one")), "also after the app was closed");
    let mut there = listed("glm-5.3", 128_000, "tools");
    there["cost"] = there["pricing"].take();
    lab.mock("one").stage().models = Some(json!({ "data": [there] }));
    lab.registry.refresh(lab.account("one")).await.unwrap();
    assert_eq!(lab.registry.route(&id).unwrap().route.status, RouteStatus::Eligible);
    assert!(!lab.start_again().registry.is_stale(lab.account("one")));
}

#[tokio::test]
async fn a_key_is_connected_once() {
    let lab = Lab::with(&[("one", "glm-5.3"), ("two", "glm-5.3")]).await;
    let again = lab.registry.connect("one", &key(" key-of-one-123456 ")).unwrap_err().to_string();
    assert!(again.contains("already connected, as \"one\""), "{again}");
    let second = lab.registry.connect("one", &key("another-key-123")).unwrap();
    assert!(lab.registry.change_account(&second.id, &key("key-of-one-123456")).is_err());
    assert_eq!(lab.secrets.get(&second.id).unwrap().as_deref(), Some("another-key-123"));
    lab.registry.change_account(&second.id, &key("another-key-123")).unwrap();
    lab.registry.connect("two", &key("another-key-123")).unwrap();
}

#[tokio::test]
async fn published_numbers_are_kept_when_they_cannot_be_read() {
    let page = |name: &str| {
        let path = format!("{}/../../tests/fixtures/catalogues/{name}.json", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str::<Value>(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let mut lab = Lab::empty();
    let pages = [("/api/v1/models", page("aihubmix")), ("/call/free_quota_config", page("aihubmix-limits"))];
    let id = lab.add_built_in("aihubmix", &pages, said("key-1234567", None)).await;
    let weights = || -> Vec<(String, f64)> {
        let all = lab.registry.account_routes(&id).unwrap();
        all.into_iter().filter(|r| r.request_weight > 1.0).map(|r| (r.upstream_id, r.request_weight)).collect()
    };
    let before = weights();
    assert!(!before.is_empty());
    lab.mock("aihubmix").stage().pages.remove("/call/free_quota_config");
    lab.registry.refresh(&id).await.unwrap();
    assert_eq!(weights(), before);
    lab.registry.change_account(&id, &AccountInput { tier: Some("paid1".into()), ..Default::default() }).unwrap();
    assert_eq!(weights(), before);
}

#[tokio::test]
async fn a_time_that_is_over_is_no_time_to_wait_for() {
    let lab = Lab::with(&[("one", "glm-5.3")]).await;
    let id = lab.route_id("one", "glm-5.3");
    let route = lab.registry.route(&id).unwrap().route;
    for kind in [ErrorKind::RateLimited, ErrorKind::QuotaExhausted, ErrorKind::ProviderUnavailable] {
        for late in [-3_600_000, 0, 900] {
            lab.registry.wake(&id).unwrap();
            let now = lab.clock.now();
            let error = ProviderError { retry_at: Some(now + late), ..ProviderError::new(kind, "slow down") };
            lab.registry.note_failure(&route, &error, false).unwrap();
            let pause = lab.registry.route(&id).unwrap().state.cooldown_until.unwrap() - now;
            assert!(pause >= 3_000, "{kind:?} rests for {pause} ms");
        }
    }
}

#[tokio::test]
async fn an_answer_does_not_wipe_out_what_went_wrong_after_its_question() {
    let clock = domain::clock::ManualClock::at_time("2026-12-24T10:00:00Z");
    let mut lab = Lab::at(clock.clone());
    lab.add("one", "", "", vec![listed("glm-5.3", 128_000, "tools")]).await;
    let id = lab.route_id("one", "glm-5.3");
    let route = lab.registry.route(&id).unwrap().route;
    let rests = || lab.registry.route(&id).unwrap().state.cooldown_until.is_some();
    // Two questions at the same time. One is refused, then the other one is answered.
    let asked = lab.clock.now();
    clock.advance(1_000);
    lab.registry.note_failure(&route, &ProviderError::new(ErrorKind::RateLimited, "slow down"), false).unwrap();
    clock.advance(1_000);
    lab.registry.note_success(&id, asked, None).unwrap();
    assert!(rests());
    lab.registry.note_success(&id, lab.clock.now(), None).unwrap();
    assert!(!rests());
}

#[tokio::test]
async fn the_users_own_limit_of_requests_at_once_counts_at_once() {
    let lab = Lab::with(&[("one", "glm-5.3")]).await;
    let at_once = || {
        let route = lab.registry.route(&lab.route_id("one", "glm-5.3")).unwrap().route;
        let all: Vec<_> =
            route.constraints.iter().filter(|c| c.metric == Metric::Concurrent).map(|c| c.limit).collect();
        all
    };
    assert_eq!(at_once(), [Some(3.0)]);
    lab.settings.change(|s| s.routing.per_account = 1).unwrap();
    assert_eq!(at_once(), [Some(1.0)]);
}

#[test]
fn shown_names_are_short() {
    assert_eq!(tidy("Z.ai: GLM 5.3 (free)"), "GLM 5.3");
    assert_eq!(tidy("Plain"), "Plain");
    assert_eq!(tidy(": (free)"), "?");
    assert_eq!(tidy("DeepSeek: V4.1 Flash (free)"), "DeepSeek V4.1 Flash");
    assert_eq!(tidy("DeepSeek: R1 0528"), "DeepSeek R1 0528");
    assert_eq!(tidy("Google: Gemini 4 Hydrogen"), "Gemini 4 Hydrogen");
    assert_eq!(tidy("OpenAI: o5-mini"), "OpenAI o5-mini");
    assert_eq!(tidy("Lab: (free)"), "Lab");
    assert_eq!(tidy("qwen3.8:27b"), "qwen3.8:27b");
    assert_eq!(tidy("maker/model:free"), "maker/model:free");
}
