use super::*;
use crate::registry::PRACTICE;
use crate::testkit::{DAILY, Lab, asked, listed, results, use_tool};
use domain::clock::ManualClock;
use domain::task::TaskKind;
use mock::Reply;

const ALL: &str = "tools response_format structured_outputs";

fn bench(lab: &Lab) -> Arc<Bench> {
    Arc::new(Bench::new(lab.desk.clone()))
}

fn wish(profile: &str) -> Wish {
    Wish { profile: profile.into(), ..Default::default() }
}

fn only(tests: &[&str]) -> Wish {
    Wish { tests: tests.iter().map(|t| t.to_string()).collect(), ..Default::default() }
}

async fn ended(bench: &Arc<Bench>) -> Value {
    for _ in 0..1_500 {
        if !bench.at_work() {
            return bench.board().unwrap()["runs"][0].clone();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the tests do not end: {}", bench.board().unwrap()["runs"][0]);
}

fn count(lab: &Lab, sql: &str) -> i64 {
    lab.db.read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?)).unwrap()
}

/// Knows the answers to a few questions, and says something silly to all others.
fn clever(body: &Value) -> Option<Reply> {
    let q = asked(body);
    let text = match () {
        _ if q.contains("Priya Nair") => {
            let done = results(body);
            return Some(match done {
                0 => use_tool("find_customer", json!({ "name": "Priya Nair" })),
                1 => use_tool("list_orders", json!({ "customer_id": "c_118" })),
                2 => Reply::Tools(
                    ["o_9", "o_12"].map(|o| ("get_order".to_string(), json!({ "order_id": o }).to_string())).to_vec(),
                ),
                _ => Reply::Text("Together 204.40 euros.".into()),
            });
        }
        _ if q.contains("Six people have the stalls") => "Answer: Dan, Ben, Ada, Finn, Eva, Cleo",
        _ if q.contains("Two people share six tasks") => "Answer: 10",
        _ if q.contains("A drawer holds 7 pairs") => "Answer: 13",
        _ if q.contains("rules for product texts") => "{\"broken\": [2, 4, 7]}",
        _ => "I do not know.",
    };
    Some(Reply::Text(text.into()))
}

async fn school(limits: &str) -> Lab {
    let mut lab = Lab::empty();
    lab.add("one", limits, "", vec![listed("gpt-oss-20b", 128_000, ALL)]).await;
    lab.mock("one").thinks(clever);
    lab
}

#[tokio::test]
async fn a_model_is_tested_and_the_router_learns_from_it() {
    let lab = school(DAILY).await;
    let bench = bench(&lab);
    let id = lab.route_id("one", "gpt-oss-20b");
    let plan = bench.plan(&wish("quick")).unwrap();
    assert_eq!((plan.tests, plan.requests, plan.today), (8, 11, 11));
    assert!(plan.input_tokens > 500 && plan.left_out.is_empty());
    assert_eq!(lab.mock("one").seen().len(), 0, "a plan asks nobody");

    bench.start(&wish("quick")).unwrap();
    assert!(bench.start(&wish("quick")).is_err(), "one at a time");
    let run = ended(&bench).await;
    assert_eq!((run["status"].as_str(), run["report"]["done"].as_u64()), (Some("COMPLETED"), Some(8)), "{run}");
    assert_eq!((run["report"]["right"].as_u64(), run["report"]["requests"].as_u64()), (Some(3), Some(11)));
    assert_eq!(run["report"]["now"], json!({}));
    assert_eq!(count(&lab, "SELECT count(*) FROM model_requests WHERE purpose = 'benchmark'"), 11);

    let board = bench.board().unwrap();
    let mark =
        |test: &str| board["results"].as_array().unwrap().iter().find(|r| r["test"] == test).unwrap()["score"].as_f64();
    assert_eq!(
        (mark("reasoning.stalls"), mark("tools.open_orders"), mark("coding.orders")),
        (Some(1.0), Some(1.0), Some(0.0))
    );
    let work = &board["work"][0];
    assert_eq!((work["tests"].as_u64(), work["right"].as_u64(), work["calls"].as_f64()), (Some(8), Some(3), Some(4.0)));
    assert_eq!((work["marks"]["parallel"].as_f64(), &work["marks"]["recovery"]), (Some(1.0), &Value::Null));
    assert!(work["output_tokens"].as_f64().unwrap() > 0.0);
    assert_eq!(board["service"][0]["succeeded"], 11);
    assert_eq!(board["accounts"][0]["used"], 11);

    let shown = bench.results(&id, "review.kettle").unwrap();
    assert!(shown["question"]["ask"].as_str().unwrap().contains("Harbour kettle"));
    let first = &shown["results"][0];
    assert_eq!(
        (first["right"].as_bool(), first["metrics"]["answer"].as_str()),
        (Some(false), Some("{\"broken\": [2, 4, 7]}"))
    );
    assert!(first["metrics"]["faults"][0].as_str().unwrap().contains("instead of [2,4,7,8]"), "{first}");

    let coding = lab.router.opinion(&id, "gpt-oss-20b", TaskKind::Coding).unwrap();
    let planning = lab.router.opinion(&id, "gpt-oss-20b", TaskKind::Orchestration).unwrap();
    let guess = |kind| crate::priors::prior("gpt-oss-20b").at(kind);
    assert!(coding.mark < guess(TaskKind::Coding) && planning.mark > guess(TaskKind::Orchestration));
    assert_eq!((coding.source, coding.tests), ("measured here", 1));

    // Nothing is asked twice within a month, unless somebody wants it.
    let refused = bench.start(&wish("quick")).unwrap_err().to_string();
    assert!(refused.contains("Tested in the last 30 days"), "{refused}");
    assert_eq!(bench.plan(&Wish { again: true, ..wish("quick") }).unwrap().tests, 8);
    bench.forget(Some(&id)).unwrap();
    assert_eq!(bench.board().unwrap()["results"], json!([]));
    assert_eq!(lab.router.opinion(&id, "gpt-oss-20b", TaskKind::Coding).unwrap().source, "starting guess");
}

#[tokio::test]
async fn the_budget_holds_and_the_next_day_goes_on_with_what_is_missing() {
    let clock = ManualClock::at_time("2026-12-24T08:00:00Z");
    let mut lab = Lab::at(clock.clone());
    lab.add(
        "one",
        DAILY,
        "",
        vec![listed("gpt-oss-20b", 128_000, ALL), listed("gemma-4-31b", 128_000, "response_format")],
    )
    .await;
    lab.mock("one").thinks(clever);
    lab.settings.change(|s| s.bench.requests_a_day = 5).unwrap();
    let bench = bench(&lab);
    let all = only(&["reasoning.stalls", "reasoning.gloves", "tools.open_orders", "planning.two_workers"]);
    let plan = bench.plan(&all).unwrap();
    assert_eq!((plan.tests, plan.requests, plan.today), (7, 10, 5));
    assert_eq!(
        (plan.left_out[0].model.as_str(), plan.left_out[0].why.as_str()),
        ("gemma-4-31b", "It cannot use tools.")
    );
    bench.start(&all).unwrap();
    let run = ended(&bench).await;
    assert_eq!(run["status"], "PARTIALLY_COMPLETED", "{run}");
    assert_eq!(
        count(&lab, "SELECT count(*) FROM model_requests"),
        4,
        "the test with tools would have gone over the budget"
    );
    let why: Vec<&str> =
        run["report"]["left_out"].as_array().unwrap().iter().filter_map(|l| l["why"].as_str()).collect();
    assert!(why.contains(&"The daily budget for tests is used up."), "{why:?}");
    // Both models got the same questions first.
    assert_eq!(
        count(&lab, "SELECT count(DISTINCT route_id) FROM benchmark_results WHERE benchmark_id = 'reasoning.gloves'"),
        2
    );
    clock.advance(DAY + 1);
    let plan = bench.plan(&all).unwrap();
    assert_eq!((plan.tests, plan.requests), (3, 6), "only what is missing");
}

#[tokio::test]
async fn half_of_every_allowance_stays_for_the_user() {
    let small = r#"{ metric = "requests", window = "day", limit = 10, scope = "account", source = "published_provider_default" }"#;
    let lab = school(small).await;
    let bench = bench(&lab);
    let four = only(&[
        "reasoning.stalls",
        "reasoning.gloves",
        "reasoning.tank",
        "reasoning.workdays",
        "planning.order",
        "coding.trace",
    ]);
    assert_eq!(bench.plan(&four).unwrap().today, 5);
    bench.start(&four).unwrap();
    let run = ended(&bench).await;
    assert_eq!((run["report"]["done"].as_u64(), run["report"]["planned"].as_u64()), (Some(5), Some(6)), "{run}");
    assert_eq!(run["report"]["left_out"][0]["why"], "50% of its 10 requests a day are kept for your own work.");
    let refused = bench.start(&four).unwrap_err().to_string();
    assert!(refused.contains("budget for tests is used up"), "{refused}");
    lab.settings.change(|s| s.bench.leave = 0.0).unwrap();
    assert_eq!(bench.plan(&four).unwrap().today, 1);
}

#[tokio::test]
async fn what_the_provider_does_wrong_is_not_held_against_the_model() {
    let lab = school(DAILY).await;
    lab.settings.change(|s| (s.bench.wait_seconds, s.routing.max_attempts) = (0, 1)).unwrap();
    let bench = bench(&lab);
    lab.mock("one").thinks(|_| Some(Reply::error(503, "down")));
    bench.start(&only(&["reasoning.stalls", "reasoning.gloves", "planning.order"])).unwrap();
    let run = ended(&bench).await;
    assert_eq!((run["status"].as_str(), run["report"]["done"].as_u64()), (Some("FAILED"), Some(0)), "{run}");
    let left: u64 = run["report"]["left_out"].as_array().unwrap().iter().map(|l| l["tests"].as_u64().unwrap()).sum();
    assert_eq!((left, bench.board().unwrap()["results"].as_array().unwrap().len()), (3, 0));
    assert!(lab.mock("one").seen().len() <= 2, "it is not asked again and again");
}

#[tokio::test]
async fn a_whole_provider_that_is_down_costs_three_requests_and_not_one_for_each_model() {
    let mut lab = Lab::empty();
    let models = ["gpt-oss-20b", "gpt-oss-120b", "qwen3-coder", "glm-5.3", "kimi-k2.7"];
    lab.add("one", DAILY, "", models.map(|m| listed(m, 128_000, ALL)).to_vec()).await;
    lab.settings.change(|s| s.bench.wait_seconds = 0).unwrap();
    lab.mock("one").thinks(|_| Some(Reply::error(503, "down")));
    let bench = bench(&lab);
    bench.start(&only(&["reasoning.stalls", "reasoning.gloves"])).unwrap();
    let run = ended(&bench).await;
    let report = &run["report"];
    assert_eq!((report["planned"].as_u64(), report["skipped"].as_u64()), (Some(10), Some(10)), "{run}");
    assert_eq!(report["left_out"].as_array().unwrap().len(), 5, "every model is named: {run}");
    assert_eq!(lab.mock("one").seen().len(), 3);
}

#[tokio::test]
async fn silence_and_refusals_are_the_models_own_doing() {
    let lab = school(DAILY).await;
    let bench = bench(&lab);
    lab.mock("one").thinks(|_| Some(Reply::Text(String::new())));
    bench.start(&only(&["reasoning.stalls"])).unwrap();
    let run = ended(&bench).await;
    assert_eq!((run["status"].as_str(), run["report"]["right"].as_u64()), (Some("COMPLETED"), Some(0)), "{run}");
    let shown = bench.results(&lab.route_id("one", "gpt-oss-20b"), "reasoning.stalls").unwrap();
    assert_eq!(shown["results"][0]["metrics"]["faults"][0], "The model sent an empty answer.");
    assert!(shown["results"][0]["metrics"]["input_tokens"].is_null(), "unknown is not zero");
}

#[tokio::test]
async fn a_stop_keeps_what_is_there() {
    let lab = school(DAILY).await;
    let bench = bench(&lab);
    lab.mock("one").thinks(|body| {
        if asked(body).contains("Six people") { clever(body) } else { Some(Reply::Hang("Let me see".into())) }
    });
    bench.start(&only(&["reasoning.stalls", "reasoning.gloves", "planning.order"])).unwrap();
    for _ in 0..500 {
        if lab.mock("one").seen().len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let now = bench.board().unwrap()["runs"][0]["report"]["now"][lab.account("one")].clone();
    assert_eq!((now["model"].as_str(), now["test"].as_str()), (Some("gpt-oss-20b"), Some("Gloves in the dark")));
    bench.stop();
    let run = ended(&bench).await;
    assert_eq!((run["status"].as_str(), run["report"]["done"].as_u64()), (Some("CANCELLED"), Some(1)), "{run}");
    assert_eq!(count(&lab, "SELECT count(*) FROM benchmark_results"), 1);
    assert_eq!(count(&lab, "SELECT count(*) FROM model_requests WHERE status = 'running'"), 0);
}

#[tokio::test]
async fn tests_stand_back_while_the_user_works() {
    let lab = school(DAILY).await;
    let bench = bench(&lab);
    let now = lab.clock.now();
    lab.db
        .write(|tx| {
            Ok(tx.execute(
                "INSERT INTO model_requests(id, route_id, provider_id, account_id, upstream_id, canonical_id, purpose, kind, status, created_at)
                 VALUES ('mine', 'r', 'one', 'a', 'm', 'm', 'chat', 'chat', 'running', ?1)",
                [now],
            )?)
        })
        .unwrap();
    bench.start(&only(&["reasoning.stalls"])).unwrap();
    tokio::time::sleep(Duration::from_millis(700)).await;
    let report = bench.board().unwrap()["runs"][0]["report"].clone();
    assert_eq!((report["now"][lab.account("one")]["waits"].as_bool(), lab.mock("one").seen().len()), (Some(true), 0));
    lab.db
        .write(|tx| {
            Ok(tx.execute("UPDATE model_requests SET status = 'succeeded', completed_at = 1 WHERE id = 'mine'", [])?)
        })
        .unwrap();
    let run = ended(&bench).await;
    assert_eq!(run["status"], "COMPLETED", "{run}");
}

#[tokio::test]
async fn practice_is_never_measured_and_a_closed_app_leaves_a_note() {
    let lab = Lab::empty();
    let practice = mock::Mock::start(Duration::ZERO).await.unwrap();
    lab.registry.add_practice(&practice.base_url()).unwrap();
    lab.registry.refresh(PRACTICE).await.unwrap();
    let bench = bench(&lab);
    let refused = bench.start(&wish("quick")).unwrap_err().to_string();
    assert!(refused.contains("Connect a provider first"), "{refused}");
    let id = lab.registry.routes(Which::NotPaid).unwrap()[0].route.id.clone();
    let refused = bench.start(&Wish { routes: vec![id], ..wish("quick") }).unwrap_err().to_string();
    assert!(refused.contains("made up"), "{refused}");
    assert!(bench.plan(&wish("nothing")).is_err() && bench.plan(&only(&["nothing"])).is_err());
    lab.db
        .write(|tx| {
            Ok(tx.execute(
                "INSERT INTO benchmark_runs(id, profile, status, created_at) VALUES ('b', 'quick', 'RUNNING', 5)",
                [],
            )?)
        })
        .unwrap();
    assert_eq!(bench.recover().unwrap(), 1);
    assert_eq!(bench.board().unwrap()["runs"][0]["status"], "INTERRUPTED");
}

#[tokio::test]
async fn it_only_starts_by_itself_when_it_may() {
    let lab = school(DAILY).await;
    let bench = bench(&lab);
    assert_eq!(bench.tick().unwrap(), 0);
    lab.settings.change(|s| s.bench.automatic = true).unwrap();
    assert_eq!(bench.tick().unwrap(), 1);
    assert_eq!(ended(&bench).await["profile"], "quick");
    assert_eq!(bench.tick().unwrap(), 0, "not again within the hour, and nothing is missing");
}

#[tokio::test]
async fn an_old_version_of_a_test_is_shown_but_no_longer_counts() {
    let lab = school(DAILY).await;
    let bench = bench(&lab);
    bench.start(&only(&["reasoning.gloves"])).unwrap();
    ended(&bench).await;
    let mine = "[[test]]\nid = \"reasoning.gloves\"\nversion = 2\nname = \"New\"\ngroup = \"reasoning\"\nask = \"2 + 2?\"\ncheck = { number = { is = 4 } }";
    std::fs::write(lab.folder.join("benchmarks.toml"), mine).unwrap();
    lab.reload_words();
    let result = bench.board().unwrap()["results"][0].clone();
    assert_eq!((result["version"].as_u64(), result["old"].as_bool()), (Some(1), Some(true)));
    assert_eq!(bench.plan(&only(&["reasoning.gloves"])).unwrap().tests, 1, "the new version was never asked");
}
