use super::*;
use crate::registry::Home;
use crate::testkit::{DAILY, Lab, listed};
use domain::caps::Capabilities;
use domain::chat::{Message, ToolSpec};
use domain::route::ModelRoute;
use providers::profile::{ListedModel, THIS_PC};
use serde_json::json;

fn ask(text: &str) -> ChatRequest {
    ChatRequest { messages: vec![Message::user(text)], ..Default::default() }
}

fn names(d: &Decision) -> Vec<&str> {
    d.candidates.iter().map(|c| c.view.route.name.as_str()).collect()
}

fn reason(d: &Decision, name: &str) -> String {
    d.rejected.iter().find(|r| r.name == name).map(|r| r.reasons.join(" ")).unwrap_or_default()
}

const ALL: &str = "tools response_format structured_outputs";

async fn shelf() -> Lab {
    let mut lab = Lab::empty();
    lab.add(
        "one",
        DAILY,
        "",
        vec![
            listed("deepseek-v4.1-flash", 1_000_000, ALL),
            listed("gpt-oss-20b", 128_000, ALL),
            listed("glm-5.3", 200_000, ALL),
            listed("gemma-4-31b", 128_000, "response_format"),
        ],
    )
    .await;
    lab
}

#[tokio::test]
async fn hard_work_goes_to_strong_models_and_small_talk_to_quick_ones() {
    let lab = shelf().await;
    let hard = ask("Refactor the entire payment module in src/pay.rs from scratch with a new architecture and tests");
    let d = lab.router.decide(&hard, &Job::of(&hard, Mode::Coding)).unwrap();
    assert_eq!((d.kind, d.complexity), (TaskKind::Coding, Complexity::High));
    assert_eq!(names(&d)[0], "deepseek-v4.1-flash");
    let easy = ask("Translate \"good night\" to Malay");
    let d = lab.router.decide(&easy, &Job::of(&easy, Mode::Instant)).unwrap();
    assert_eq!(
        names(&d)[0],
        "gpt-oss-20b",
        "{:?}",
        d.candidates.iter().map(|c| (&c.view.route.name, c.score, c.parts)).collect::<Vec<_>>()
    );
    assert!(d.candidates[0].why.contains("summaries"), "{}", d.candidates[0].why);
    let last = d.candidates.iter().find(|c| c.view.route.name == "glm-5.3").unwrap();
    assert!(last.notes.iter().any(|n| n.text.contains("rationed")));
}

#[tokio::test]
async fn the_same_facts_always_give_the_same_choice() {
    let lab = shelf().await;
    let r = ask("Why do cats purr?");
    let first = lab.router.decide(&r, &Job::of(&r, Mode::Smart)).unwrap();
    for _ in 0..5 {
        assert_eq!(names(&lab.router.decide(&r, &Job::of(&r, Mode::Smart)).unwrap()), names(&first));
    }
}

#[tokio::test]
async fn what_a_request_needs_leaves_models_out() {
    let lab = shelf().await;
    let mut r = ask("What is in this folder?");
    r.tools = vec![ToolSpec {
        name: "list_directory".into(),
        description: "Lists".into(),
        parameters: json!({ "type": "object" }),
    }];
    let d = lab.router.decide(&r, &Job::default()).unwrap();
    assert_eq!((names(&d).len(), reason(&d, "gemma-4-31b").as_str()), (3, "Tool calling: not supported."));
    let long = ask(&"word ".repeat(140_000));
    let d = lab.router.decide(&long, &Job::default()).unwrap();
    assert!(reason(&d, "gpt-oss-20b").contains("Context: needs about"), "{:?}", d.rejected);
    assert_eq!(names(&d), ["deepseek-v4.1-flash", "glm-5.3"]);
    let d = lab.router.decide(&ask("Hi"), &Job { sensitivity: Sensitivity::NoTraining, ..Default::default() }).unwrap();
    assert!(d.candidates.is_empty() && d.next_chance().is_none());
    assert!(d.refusal(0).message.contains("Privacy"), "{}", d.refusal(0).message);
}

/// Whoever asked can shorten a conversation, and a program does that only when the error says so.
#[tokio::test]
async fn a_request_that_is_only_too_long_is_refused_for_its_length() {
    let mut lab = Lab::empty();
    let models = [
        listed("gpt-oss-20b", 128_000, ALL),
        listed("gpt-oss-120b", 128_000, ALL),
        listed("gemma-4-31b", 1_000_000, "response_format"),
        listed("gemma-4-26b", 1_000_000, "response_format"),
        listed("gemma-4-12b", 1_000_000, "response_format"),
    ];
    lab.add("one", DAILY, "", models.into()).await;
    let tool = ToolSpec { name: "look".into(), description: String::new(), parameters: json!({ "type": "object" }) };
    let r = ChatRequest { tools: vec![tool], ..ask(&"word ".repeat(140_000)) };
    let no = lab.router.decide(&r, &Job::default()).unwrap().refusal(0);
    assert_eq!((no.kind, no.reached), (ErrorKind::ContextTooLong, false), "{}", no.message);
    assert!(no.message.contains("Context: needs about") && !no.message.contains("Tool calling"), "{}", no.message);
    // Where a shorter one could not be taken either, the length is not what is wrong.
    let small = Job { pinned: Some(lab.route_id("one", "gemma-4-12b")), ..Default::default() };
    let no = lab.router.decide(&r, &small).unwrap().refusal(0);
    assert_eq!(no.kind, ErrorKind::UnsupportedCapability, "{}", no.message);

    // What is switched off is no fault of the request, whatever it asks for. One that could be asked otherwise decides.
    lab.registry.set_route_enabled(&lab.route_id("one", "gemma-4-12b"), false).unwrap();
    let no = lab.router.decide(&r, &small).unwrap().refusal(0);
    assert_eq!(no.kind, ErrorKind::AccountNotEligible, "{}", no.message);
    assert!(no.message.contains("cannot be asked now. Switched off by you."), "{}", no.message);
    let tools = ChatRequest { messages: ask("Hi").messages, ..r };
    let two =
        |a: &str, b: &str| Job { only: vec![lab.route_id("one", a), lab.route_id("one", b)], ..Default::default() };
    let no = lab.router.decide(&tools, &two("gemma-4-12b", "gemma-4-26b")).unwrap().refusal(0);
    assert_eq!(no.kind, ErrorKind::UnsupportedCapability, "{}", no.message);
    lab.registry.set_provider_enabled("one", false).unwrap();
    let no = lab.router.decide(&tools, &two("gemma-4-12b", "gemma-4-26b")).unwrap().refusal(0);
    assert_eq!(no.kind, ErrorKind::AccountNotEligible, "{}", no.message);
    assert!(no.message.starts_with("None of your free models can be asked now."), "{}", no.message);
}

#[tokio::test]
async fn the_last_part_of_a_rationed_model_is_kept_for_hard_work() {
    let mut lab = Lab::empty();
    lab.add("one", DAILY, "", vec![listed("glm-5.3", 200_000, ALL)]).await;
    lab.add("two", DAILY, "", vec![listed("gemma-4-31b", 128_000, ALL)]).await;
    let route = lab.registry.route(&lab.route_id("one", "glm-5.3")).unwrap().route;
    let spend = |n: usize| {
        for _ in 0..n {
            let hold = lab.quotas.try_hold(&route, &Need::tokens(1, 1), "x", 1000).unwrap().unwrap();
            lab.quotas.settle(&hold, crate::quota::Outcome::Used(&Default::default())).unwrap();
        }
    };
    let medium = Job { kind: TaskKind::Coding, ..Default::default() };
    let hard = Job { complexity: Complexity::High, ..medium.clone() };
    let r = ask("x");
    assert_eq!(names(&lab.router.decide(&r, &medium).unwrap()).len(), 2);
    // A title takes it only when nothing smaller is free, and only from the first half of the day's allowance.
    let title = Job { background: true, complexity: Complexity::Low, ..Default::default() };
    assert_eq!(names(&lab.router.decide(&r, &title).unwrap()), ["gemma-4-31b"]);
    lab.registry.set_provider_enabled("two", false).unwrap();
    let d = lab.router.decide(&r, &title).unwrap();
    assert!(names(&d) == ["glm-5.3"] && d.candidates[0].why.contains("nothing smaller is free"));
    spend(50);
    let d = lab.router.decide(&r, &title).unwrap();
    assert_eq!((names(&d).len(), reason(&d, "glm-5.3").as_str()), (0, "Saved for harder tasks."));
    lab.registry.set_provider_enabled("two", true).unwrap();
    spend(30);
    let d = lab.router.decide(&r, &medium).unwrap();
    assert_eq!((names(&d), reason(&d, "glm-5.3").contains("Kept back")), (vec!["gemma-4-31b"], true));
    assert!(names(&lab.router.decide(&r, &hard).unwrap()).contains(&"glm-5.3"));
    // When nothing else is left, an answer is worth more than a reserve. But not a title.
    lab.registry.set_provider_enabled("two", false).unwrap();
    let d = lab.router.decide(&r, &medium).unwrap();
    assert!(names(&d) == ["glm-5.3"] && d.candidates[0].why.contains("normally saved"));
    assert!(lab.router.decide(&r, &title).unwrap().candidates.is_empty());
    spend(20);
    let d = lab.router.decide(&r, &hard).unwrap();
    assert!(d.candidates.is_empty());
    assert!(matches!(d.next_chance(), Some(Some(_))), "{:?}", d.rejected);
    assert_eq!(d.refusal(0).kind, ErrorKind::QuotaExhausted);
}

#[tokio::test]
async fn answers_shrink_to_fit_small_limits() {
    let mut lab = Lab::empty();
    let limits = r#"{ metric = "tokens_total", window = "minute", limit = 8000, scope = "model", source = "published_provider_default" }"#;
    lab.add("one", limits, "", vec![listed("gpt-oss-120b", 131_072, ALL)]).await;
    let r = ask(&"word ".repeat(3_000));
    let hard = Job { complexity: Complexity::High, ..Default::default() };
    let d = lab.router.decide(&r, &hard).unwrap();
    let c = &d.candidates[0];
    assert!(
        c.input > 3_000 && c.max_output > 3_000 && c.input + c.max_output <= 8_000,
        "{} + {}",
        c.input,
        c.max_output
    );
    // Too big for a minute is too big for ever: waiting would not help.
    let d = lab.router.decide(&ask(&"word ".repeat(9_000)), &hard).unwrap();
    assert!(d.candidates.is_empty() && d.next_chance().is_none(), "{:?}", d.rejected);
    assert!(d.rejected[0].reasons[0].contains("more than the 8,000 allowed"), "{:?}", d.rejected);
}

#[tokio::test]
async fn wishes_ratings_and_other_lines_count() {
    let lab = shelf().await;
    let r = ask("Write a poem");
    let job = Job { kind: TaskKind::Writing, ..Default::default() };
    lab.settings.change(|s| s.routing.avoid = vec!["deepseek".into()]).unwrap();
    let d = lab.router.decide(&r, &job).unwrap();
    assert!(!names(&d).contains(&"deepseek-v4.1-flash") && reason(&d, "deepseek-v4.1-flash").contains("leave alone"));
    lab.settings
        .change(|s| s.routing.ratings = [("gpt-oss-20b".to_string(), [("writing".to_string(), 1.0)].into())].into())
        .unwrap();
    let d = lab.router.decide(&r, &job).unwrap();
    assert_eq!(names(&d)[0], "gpt-oss-20b");
    assert!(d.candidates[0].why.contains("your rating"));
    let d =
        lab.router.decide(&r, &Job { other_than: vec!["gpt".into(), "glm".into(), "deepseek".into()], ..job }).unwrap();
    assert_eq!(names(&d), ["gemma-4-31b"]);
}

#[tokio::test]
async fn measured_results_win_over_guesses_in_the_end() {
    let lab = shelf().await;
    let of = |route: &str| lab.router.opinion(route, "gpt-oss-20b", TaskKind::Coding).unwrap();
    let guess = of("mine");
    assert_eq!((guess.source, guess.measured), ("starting guess", 0.0));
    let add = |route: &str, test: &str, version: u32, score: f64| result(&lab, route, test, version, score);
    // One lucky test moves the mark a little, and forty of them nearly all the way.
    add("mine", "t0", 1, 1.0);
    let one = of("mine");
    assert!(one.mark > guess.mark && one.mark < guess.mark + 0.05, "{one:?}");
    assert_eq!((one.source, one.tests), ("measured here", 1));
    for i in 1..40 {
        add("mine", &format!("t{i}"), 1, 1.0);
    }
    let many = of("mine");
    assert!(many.mark > 0.93 && many.measured > 0.8 && many.tests == 40, "{many:?}");
}

/// A test result of now, straight into the books.
fn result(lab: &Lab, route: &str, test: &str, version: u32, score: f64) {
    let now = lab.clock.now();
    lab.db
        .write(|tx| {
            tx.execute("INSERT OR IGNORE INTO benchmark_runs(id, profile, status, created_at) VALUES ('b', 'x', 'COMPLETED', ?1)", [now])?;
            tx.execute(
                "INSERT INTO benchmark_results(id, benchmark_run_id, route_id, canonical_id, benchmark_id, benchmark_version, category, kind, score, success, metrics_json, created_at)
                 VALUES (?1, 'b', ?2, 'gpt-oss-20b', ?3, ?4, 'coding', 'coding', ?5, 1, '{}', ?6)",
                store::params![domain::ids::new_id("res"), route, test, version, score, now],
            )?;
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn a_provider_is_judged_by_itself_and_the_others_only_move_the_start() {
    let lab = shelf().await;
    let of = |route: &str| lab.router.opinion(route, "gpt-oss-20b", TaskKind::Coding).unwrap();
    let guess = of("mine").mark;
    for i in 0..12 {
        result(&lab, "good", &format!("t{i}"), 1, 1.0);
        result(&lab, "bad", &format!("t{i}"), 1, 0.0);
    }
    let (good, bad, new) = (of("good"), of("bad"), of("mine"));
    assert!(good.mark > bad.mark + 0.3, "{good:?} {bad:?}");
    assert_eq!((new.source, new.tests), ("measured at another provider", 24));
    assert!(new.mark < good.mark && new.mark > bad.mark && (new.mark - 0.5).abs() < (guess - 0.5).abs(), "{new:?}");
    // The same question again counts a quarter, and never more than twice in all.
    let before = of("good").measured;
    for _ in 0..50 {
        result(&lab, "good", "t0", 1, 1.0);
    }
    let after = of("good");
    assert!(after.tests == 12 && after.measured > before && after.measured < before + 0.1, "{before} {after:?}");
    // A better version of a test takes the place of the old one.
    result(&lab, "good", "t1", 2, 0.0);
    let newer = of("good");
    assert!(newer.tests == 12 && newer.mark < after.mark);
    assert!(of("bad").tests == 11, "its result for the old version no longer counts");
}

#[tokio::test]
async fn nothing_connected_says_what_to_do() {
    let lab = Lab::empty();
    let d = lab.router.decide(&ask("Hi"), &Job::default()).unwrap();
    assert!(d.refusal(0).message.contains("Providers page"));
    let d = lab.router.decide(&ask("Hi"), &Job { pinned: Some("gone".into()), ..Default::default() }).unwrap();
    assert!(d.refusal(0).message.contains("no longer in the list"), "{}", d.refusal(0).message);

    // An account whose models all cost money by now is connected.
    let mut lab = Lab::empty();
    lab.add("one", DAILY, "", vec![listed("gpt-oss-20b", 128_000, "$")]).await;
    let no = lab.router.decide(&ask("Hi"), &Job::default()).unwrap().refusal(0);
    assert!(no.message.starts_with("None of your providers has a free model right now."), "{}", no.message);
}

#[tokio::test]
async fn practice_answers_step_aside_for_real_ones() {
    let mut lab = Lab::empty();
    let practice = mock::Mock::start(std::time::Duration::ZERO).await.unwrap();
    lab.registry.add_practice(&practice.base_url()).unwrap();
    lab.registry.refresh(crate::registry::PRACTICE).await.unwrap();
    let r = ask("Hi");
    let d = lab.router.decide(&r, &Job::of(&r, Mode::Smart)).unwrap();
    assert_eq!(d.candidates.len(), 3, "{:?}", d.rejected);
    assert!(d.candidates.iter().all(|c| c.view.route.simulated));
    lab.add("one", DAILY, "", vec![listed("gpt-oss-20b", 128_000, ALL)]).await;
    let d = lab.router.decide(&r, &Job::of(&r, Mode::Smart)).unwrap();
    assert_eq!(names(&d), ["gpt-oss-20b"]);
}

#[tokio::test]
async fn a_model_asked_for_by_name_is_the_only_one_considered() {
    let lab = shelf().await;
    lab.settings.change(|s| s.routing.avoid = vec!["gemma-4-31b".into()]).unwrap();
    let r = ask("Hello");
    let job = Job { only: vec![lab.route_id("one", "gemma-4-31b")], ..Job::of(&r, Mode::Smart) };
    let d = lab.router.decide(&r, &job).unwrap();
    assert_eq!(names(&d), ["gemma-4-31b"], "it was asked for, so the list of models to avoid does not count");
    assert!(d.rejected.is_empty());
    let job = Job { only: vec!["gone".into()], ..job };
    let d = lab.router.decide(&r, &job).unwrap();
    assert!(d.candidates.is_empty() && !d.nothing_connected);
}

const LARGE: &str = "gemma-4-31b:q4_k_m";
const SMALL: &str = "gpt-oss-20b:mxfp4";

/// Two models on this computer, and which of them are in memory.
fn home(lab: &Lab, awake: &[&str], busy: Option<&str>) {
    let caps = Capabilities {
        context_window: Some(16_000),
        tools: Some(true),
        structured_output: Some(true),
        ..Default::default()
    };
    let model = |id: &str| ListedModel { id: id.into(), free: true, caps: caps.clone(), ..Default::default() };
    lab.registry.set_this_pc(vec![model(LARGE), model(SMALL)]).unwrap();
    let awake = awake.iter().map(|id| id.to_string()).collect();
    lab.registry.set_home(THIS_PC, Home { awake, busy: busy.map(str::to_string), off: None });
}

const BEDROOM: &str = "pc_1";

/// The same two models on another computer.
fn bedroom(lab: &Lab, awake: &[&str], off: Option<&str>) {
    home(lab, awake, None);
    let all: Vec<_> = lab.registry.profile(THIS_PC).unwrap().model.clone();
    lab.registry.set_other_pc(BEDROOM, "BEDROOM", all).unwrap();
    let home = Home { off: off.map(str::to_string), ..lab.registry.home(THIS_PC) };
    lab.registry.set_home(BEDROOM, home);
}

fn own_computers(lab: &Lab, when: &str) {
    lab.settings.change(|s| s.routing.own_computers = when.into()).unwrap();
}

#[tokio::test]
async fn own_computers_take_over_when_the_cloud_cannot() {
    let mut lab = Lab::empty();
    lab.add("one", DAILY, "", vec![listed("glm-5.3", 200_000, ALL)]).await;
    home(&lab, &[SMALL], None);
    let (r, job) = (ask("x"), Job { complexity: Complexity::High, patience: 10 * MINUTE, ..Default::default() });
    let d = lab.router.decide(&r, &job).unwrap();
    assert_eq!(names(&d), ["glm-5.3"], "{:?}", d.rejected);
    assert!(reason(&d, SMALL).contains("cloud models come first"), "{:?}", d.rejected);
    assert!(lab.router.room(&job, true, false).unwrap().unwrap() > 100_000);
    // Used up for today.
    let route = lab.registry.route(&lab.route_id("one", "glm-5.3")).unwrap().route;
    for _ in 0..100 {
        let hold = lab.quotas.try_hold(&route, &Need::tokens(1, 1), "x", 1000).unwrap().unwrap();
        lab.quotas.settle(&hold, crate::quota::Outcome::Used(&Default::default())).unwrap();
    }
    let d = lab.router.decide(&r, &job).unwrap();
    assert_eq!(names(&d).len(), 2, "{:?}", d.rejected);
    assert!(d.candidates[0].why.contains("Runs on your own computer."), "{}", d.candidates[0].why);
    let asleep = d.candidates.iter().find(|c| c.view.route.upstream_id == LARGE).unwrap();
    assert!(asleep.notes.iter().any(|n| n.text.contains("loaded into memory")));
    // What is still to be asked has to fit into the model that is left.
    assert!(lab.router.room(&job, true, false).unwrap().unwrap() < 16_000);
    // No model is loaded for a title.
    let title = Job { background: true, complexity: Complexity::Low, ..Default::default() };
    assert_eq!(names(&lab.router.decide(&r, &title).unwrap()), [SMALL]);
    own_computers(&lab, "never");
    let d = lab.router.decide(&r, &job).unwrap();
    assert!(d.candidates.is_empty() && reason(&d, SMALL).contains("when you pick them"), "{:?}", d.rejected);
    let picked = Job { pinned: Some(format!("this-pc:{LARGE}")), ..Default::default() };
    assert_eq!(names(&lab.router.decide(&r, &picked).unwrap()), [LARGE]);
}

#[tokio::test]
async fn the_user_says_who_does_what() {
    let mut lab = Lab::empty();
    lab.add("one", DAILY, "", vec![listed("deepseek-v4.1-flash", 200_000, ALL)]).await;
    let cloud = lab.route_id("one", "deepseek-v4.1-flash");
    bedroom(&lab, &[SMALL], None);
    home(&lab, &[], None);
    let work = |kind: &str, who: &str| {
        lab.settings.change(|s| s.pcs.work = [(kind.to_string(), who.to_string())].into()).unwrap();
    };
    let ids = |job: &Job| -> Vec<String> {
        let d = lab.router.decide(&ask("x"), job).unwrap();
        d.candidates.iter().map(|c| c.view.route.id.clone()).collect()
    };
    let there = |model: &str| format!("{BEDROOM}:{model}");
    let elsewhere = [cloud.clone()];
    let review = Job { kind: TaskKind::Review, ..Default::default() };
    assert_eq!(ids(&review), elsewhere);

    // All of a computer, whatever else is said about own computers.
    work("review", BEDROOM);
    own_computers(&lab, "never");
    let d = lab.router.decide(&ask("x"), &review).unwrap();
    assert!(d.candidates[0].why.starts_with("You chose it for this."), "{}", d.candidates[0].why);
    assert_eq!(ids(&review), [there(SMALL), there(LARGE), cloud.clone()], "the one in memory first, and others after");
    assert!(lab.router.room(&review, true, false).unwrap().unwrap() < 16_000, "it has to fit there");
    // One model on it, even when that has to be loaded first.
    work("review", &there(LARGE));
    assert_eq!(ids(&review), [there(LARGE), cloud.clone()]);
    // Other work does not go there, and somebody who names a model gets that one.
    assert_eq!(ids(&Job { kind: TaskKind::Coding, ..Default::default() }), elsewhere);
    assert_eq!(ids(&Job { only: elsewhere.to_vec(), ..review.clone() }), elsewhere);
    assert_eq!(ids(&Job { pinned: Some(there(SMALL)), ..review.clone() }), [there(SMALL)]);

    // Small work is a kind of its own.
    let title = Job { background: true, complexity: Complexity::Low, ..review.clone() };
    assert_eq!(ids(&title), elsewhere);
    work("small", &there(LARGE));
    assert_eq!((ids(&title), ids(&review)), (vec![there(LARGE), cloud.clone()], elsewhere.to_vec()));

    // It is away: the page says why, and the others do it.
    work("review", BEDROOM);
    bedroom(&lab, &[SMALL], Some("BEDROOM does not answer."));
    let d = lab.router.decide(&ask("x"), &review).unwrap();
    assert_eq!(ids(&review), elsewhere);
    let no = d.rejected.iter().find(|r| r.route_id == there(SMALL)).unwrap();
    assert!(no.reasons.join(" ").contains("BEDROOM does not answer.") && !no.later, "{no:?}");
    assert!(lab.router.room(&review, true, false).unwrap().unwrap() > 100_000);
}

#[tokio::test]
async fn work_spreads_over_the_users_computers() {
    let lab = Lab::empty();
    bedroom(&lab, &[SMALL], None);
    let first = || {
        let d = lab.router.decide(&ask("x"), &Job::default()).unwrap();
        d.candidates[0].view.route.clone()
    };
    let hold = |route: &ModelRoute| lab.quotas.try_hold(route, &Need::tokens(1, 1), "x", 60_000).unwrap().unwrap();
    let one = first();
    let held = hold(&one);
    let two = first();
    assert!(one.provider_id != two.provider_id && one.upstream_id == SMALL && two.upstream_id == SMALL);
    // Both are at work, so it is as before. The first one that is done is asked next.
    let other = hold(&two);
    assert_eq!(first().id, one.id);
    lab.quotas.settle(&other, crate::quota::Outcome::Used(&Default::default())).unwrap();
    assert_eq!(first().id, two.id);
    lab.quotas.settle(&held, crate::quota::Outcome::Used(&Default::default())).unwrap();
    assert_eq!(first().id, one.id);
}

#[tokio::test]
async fn no_model_is_loaded_when_the_cloud_is_back_in_a_moment() {
    let mut lab = Lab::empty();
    let limits = r#"{ metric = "requests", window = "minute", limit = 1, scope = "account", source = "published_provider_default" }"#;
    lab.add("one", limits, "", vec![listed("glm-5.3", 200_000, ALL)]).await;
    home(&lab, &[], None);
    let route = lab.registry.route(&lab.route_id("one", "glm-5.3")).unwrap().route;
    let hold = lab.quotas.try_hold(&route, &Need::tokens(1, 1), "x", 1000).unwrap().unwrap();
    lab.quotas.settle(&hold, crate::quota::Outcome::Used(&Default::default())).unwrap();
    let (r, job) = (ask("x"), Job { patience: 10 * MINUTE, ..Default::default() });
    let d = lab.router.decide(&r, &job).unwrap();
    assert!(d.candidates.is_empty() && matches!(d.next_chance(), Some(Some(_))), "{:?}", d.rejected);
    assert!(reason(&d, SMALL).contains("back in a moment"), "{:?}", d.rejected);
    assert!(lab.router.room(&job, true, false).unwrap().unwrap() > 100_000, "it is worth the wait");
    // Who cannot wait gets an answer from here, and so does everybody when a model is in memory anyway.
    let hurry = Job { patience: 0, ..Default::default() };
    assert_eq!(names(&lab.router.decide(&r, &hurry).unwrap()).len(), 2);
    home(&lab, &[SMALL], None);
    assert_eq!(names(&lab.router.decide(&r, &job).unwrap())[0], SMALL);
    // While Optimize measures a model, nobody disturbs it.
    home(&lab, &[], Some("Optimize is trying out a model."));
    let d = lab.router.decide(&r, &hurry).unwrap();
    assert!(d.candidates.is_empty() && reason(&d, SMALL).contains("Optimize"), "{:?}", d.rejected);
    assert_eq!(d.next_chance(), Some(None));
}

#[tokio::test]
async fn the_user_says_when_own_computers_are_asked() {
    let mut lab = Lab::empty();
    lab.add("one", DAILY, "", vec![listed("deepseek-v4.1-flash", 1_000_000, ALL)]).await;
    home(&lab, &[SMALL, LARGE], None);
    let (r, job) = (ask("x"), Job { kind: TaskKind::Coding, complexity: Complexity::High, ..Default::default() });
    let order = |when: &str, job: &Job| {
        own_computers(&lab, when);
        names(&lab.router.decide(&r, job).unwrap()).iter().map(|n| n.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(order("last", &job), ["deepseek-v4.1-flash"]);
    let mixed = order("mixed", &job);
    assert_eq!((mixed.len(), mixed[0].as_str()), (3, "deepseek-v4.1-flash"));
    assert_eq!(order("first", &job)[2], "deepseek-v4.1-flash");
    // Three clouds failed at this request, so the last try is made at home.
    let last = order("last", &Job { home_now: true, ..job.clone() });
    assert_eq!((last.len(), last[2].as_str()), (3, "deepseek-v4.1-flash"));
}

#[tokio::test]
async fn work_in_progress_goes_to_whoever_has_room_for_it() {
    let mut lab = Lab::empty();
    lab.add("one", DAILY, "", vec![listed("tiny", 8_000, "tools"), listed("mute", 128_000, "")]).await;
    lab.add("two", DAILY, "", vec![listed("big", 128_000, "tools")]).await;
    let (tiny, big) = (lab.route_id("one", "tiny"), lab.route_id("two", "big"));
    let room = |only: &[&String]| {
        let job = Job { only: only.iter().map(|r| r.to_string()).collect(), ..Default::default() };
        lab.router.room(&job, true, false).unwrap().unwrap()
    };
    let whole = room(&[&big]);
    // In a small window the answer gets a quarter and not half of it.
    assert_eq!((room(&[&tiny]) as f64 / whole as f64 * 100.0).round(), (6_000.0 / 123_904.0 * 100.0_f64).round());
    assert_eq!(room(&[]), whole);

    let no = |route: &str, tools: bool, pictures: bool, least: u32| {
        lab.router
            .cannot_take_over(route, Sensitivity::Normal, Needs { tools, pictures, least })
            .unwrap()
            .unwrap_or_default()
    };
    assert_eq!((no(&big, true, false, 60_000), no(&tiny, true, false, 2_000)), (String::new(), String::new()));
    let long = no(&tiny, true, false, 7_000);
    assert!(long.starts_with("tiny cannot go on with this.") && long.contains("tokens"), "{long}");
    assert!(no(&lab.route_id("one", "mute"), true, false, 0).contains("Tool calling"));
    assert!(no(&big, true, true, 0).contains("Image input"));

    // It failed a moment ago. It may be asked again in a few seconds, but nobody can rely on that.
    let view = lab.registry.routes(Which::One(&big)).unwrap().remove(0);
    let down = ProviderError::new(ErrorKind::ProviderUnavailable, "down");
    lab.registry.note_failure(&view.route, &down, true).unwrap();
    assert_eq!(room(&[]), room(&[&tiny]));
    assert_eq!(no(&big, true, false, 60_000), "", "whoever picks it by hand has the few seconds");
}
