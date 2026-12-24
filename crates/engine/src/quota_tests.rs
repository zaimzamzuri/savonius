use super::*;
use crate::testkit::{calendar, limit, route};
use domain::clock::{Clock, ManualClock, SECOND, parse_time};
use domain::quota::{ReportItem, Scope, Weights};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Kit {
    db: Arc<Db>,
    clock: Arc<ManualClock>,
    quotas: Quotas,
}

fn kit() -> Kit {
    let db = Arc::new(Db::memory().unwrap());
    let clock = ManualClock::at_time("2026-12-23T10:00:00Z");
    Kit { quotas: Quotas::new(db.clone(), clock.clone()), db, clock }
}

impl Kit {
    fn hold(&self, route: &ModelRoute, input: u32, output: u32) -> std::result::Result<Hold, Refusal> {
        self.quotas.try_hold(route, &Need::tokens(input, output), "req", MINUTE).unwrap()
    }
    fn left(&self, route: &ModelRoute, metric: Metric) -> f64 {
        self.quotas.levels(route).unwrap().iter().find(|l| l.metric == metric).unwrap().remaining.unwrap()
    }
}

fn usage(input: u64, output: u64) -> Usage {
    Usage { input_tokens: Some(input), output_tokens: Some(output), ..Default::default() }
}

#[test]
fn a_hold_becomes_what_was_really_used() {
    let k = kit();
    let r = route(
        &k.db,
        "p",
        "m",
        vec![
            limit(Metric::Requests, "day", 100.0, Scope::Model),
            limit(Metric::TokensTotal, "day", 10_000.0, Scope::Model),
        ],
    );
    let hold = k.hold(&r, 1_000, 2_000).unwrap();
    assert_eq!((k.left(&r, Metric::Requests), k.left(&r, Metric::TokensTotal)), (99.0, 7_000.0));
    k.quotas.settle(&hold, Outcome::Used(&usage(900, 100))).unwrap();
    assert_eq!((k.left(&r, Metric::Requests), k.left(&r, Metric::TokensTotal)), (99.0, 9_000.0));
    k.quotas.settle(&hold, Outcome::Used(&usage(9_999, 0))).unwrap();
    assert_eq!(k.left(&r, Metric::TokensTotal), 9_000.0, "settling twice changes nothing");
}

#[test]
fn the_third_agent_has_to_wait() {
    // The example that the plan began with: 50,000 left, three agents that want 20,000 each.
    let k = kit();
    let r = route(&k.db, "p", "m", vec![calendar(limit(Metric::TokensTotal, "day", 50_000.0, Scope::Account), "UTC")]);
    k.hold(&r, 10_000, 10_000).unwrap();
    k.hold(&r, 10_000, 10_000).unwrap();
    match k.hold(&r, 10_000, 10_000).unwrap_err() {
        Refusal::Later { message, at, .. } => {
            assert!(message.contains("20,000") && message.contains("10,000 of 50,000"), "{message}");
            assert_eq!(at, parse_time("2026-12-24T00:00:00Z"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn many_requests_at_once_never_take_more_than_there_is() {
    let folder = std::env::temp_dir().join(domain::ids::new_id("savtest"));
    let path = folder.join("app.db");
    let clock = ManualClock::at_time("2026-12-23T10:00:00Z");
    // Two programs on the same file, eight threads each, all wanting the same allowance.
    let programs: Vec<Arc<Quotas>> =
        (0..2).map(|_| Arc::new(Quotas::new(Arc::new(Db::open(&path).unwrap()), clock.clone()))).collect();
    let r = Arc::new(route(
        &programs[0].db,
        "p",
        "m",
        vec![
            limit(Metric::TokensTotal, "day", 50_000.0, Scope::Account),
            limit(Metric::Concurrent, "in_flight", 40.0, Scope::Account),
        ],
    ));
    let won = Arc::new(AtomicUsize::new(0));
    let threads: Vec<_> = (0..16)
        .map(|i| {
            let (q, r, won) = (programs[i % 2].clone(), r.clone(), won.clone());
            std::thread::spawn(move || {
                for _ in 0..10 {
                    if q.try_hold(&r, &Need::tokens(1_000, 1_000), "req", MINUTE).unwrap().is_ok() {
                        won.fetch_add(1, Ordering::SeqCst);
                    }
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    assert_eq!(won.load(Ordering::SeqCst), 25, "50,000 tokens are exactly 25 requests of 2,000");
    drop(programs);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn models_in_one_pool_share_one_allowance() {
    let k = kit();
    let pool = || vec![limit(Metric::Requests, "day", 2.0, Scope::Pool)];
    let (a, b) = (route(&k.db, "p", "a", pool()), route(&k.db, "p", "b", pool()));
    k.hold(&a, 1, 1).unwrap();
    k.hold(&b, 1, 1).unwrap();
    assert!(k.hold(&a, 1, 1).is_err());
    let elsewhere = route(&k.db, "q", "a", pool());
    assert!(k.hold(&elsewhere, 1, 1).is_ok(), "another provider has its own");
}

#[test]
fn every_window_has_to_agree() {
    let k = kit();
    let r = route(
        &k.db,
        "p",
        "m",
        vec![
            limit(Metric::Requests, "minute", 2.0, Scope::Model),
            calendar(limit(Metric::Requests, "day", 3.0, Scope::Model), "UTC"),
        ],
    );
    for _ in 0..2 {
        k.quotas.settle(&k.hold(&r, 1, 1).unwrap(), Outcome::Used(&usage(1, 1))).unwrap();
    }
    let minute = k.hold(&r, 1, 1).unwrap_err();
    assert_eq!(minute.at(), Some(k.clock.now() + MINUTE));
    k.clock.advance(MINUTE);
    k.quotas.settle(&k.hold(&r, 1, 1).unwrap(), Outcome::Used(&usage(1, 1))).unwrap();
    k.clock.advance(MINUTE);
    assert_eq!(k.hold(&r, 1, 1).unwrap_err().at(), parse_time("2026-12-24T00:00:00Z"));
}

#[test]
fn nothing_is_held_when_one_window_is_full() {
    let k = kit();
    let r = route(
        &k.db,
        "p",
        "m",
        vec![
            limit(Metric::Requests, "day", 10.0, Scope::Model),
            limit(Metric::TokensTotal, "minute", 100.0, Scope::Model),
        ],
    );
    k.hold(&r, 40, 40).unwrap();
    k.hold(&r, 40, 40).unwrap_err();
    assert_eq!(k.left(&r, Metric::Requests), 9.0);
}

#[test]
fn a_new_day_begins_at_the_providers_midnight() {
    let k = kit();
    let r = route(
        &k.db,
        "g",
        "m",
        vec![calendar(limit(Metric::Requests, "day", 1.0, Scope::Project), "America/Los_Angeles")],
    );
    k.clock.set(parse_time("2026-12-24T07:59:00Z").unwrap());
    k.quotas.settle(&k.hold(&r, 1, 1).unwrap(), Outcome::Used(&usage(1, 1))).unwrap();
    let refusal = k.hold(&r, 1, 1).unwrap_err();
    assert_eq!(refusal.at(), parse_time("2026-12-24T08:00:00Z"), "midnight in Los Angeles, not in London");
    k.clock.set(parse_time("2026-12-24T08:00:00Z").unwrap());
    k.hold(&r, 1, 1).unwrap();
}

#[test]
fn a_rolling_window_frees_up_piece_by_piece() {
    let k = kit();
    let r = route(&k.db, "p", "m", vec![limit(Metric::TokensTotal, "5h", 100.0, Scope::Account)]);
    let start = k.clock.now();
    for tokens in [60, 30] {
        k.quotas.settle(&k.hold(&r, tokens, 0).unwrap(), Outcome::Used(&usage(tokens as u64, 0))).unwrap();
        k.clock.advance(HOUR);
    }
    assert_eq!(k.hold(&r, 50, 0).unwrap_err().at(), Some(start + 5 * HOUR), "the first 60 come back first");
    assert_eq!(k.hold(&r, 90, 0).unwrap_err().at(), Some(start + 6 * HOUR), "90 need both");
    k.clock.set(start + 5 * HOUR);
    k.hold(&r, 50, 0).unwrap();
}

#[test]
fn a_request_bigger_than_the_whole_allowance_never_fits() {
    let k = kit();
    let r = route(&k.db, "p", "m", vec![limit(Metric::TokensTotal, "minute", 8_000.0, Scope::Model)]);
    assert!(matches!(k.hold(&r, 7_000, 2_000).unwrap_err(), Refusal::Never { .. }));
    assert!(matches!(k.quotas.check(&r, &Need::tokens(9_000, 0)).unwrap(), Some(Refusal::Never { .. })));
}

#[test]
fn heavy_models_take_several_units() {
    let k = kit();
    let r = route(&k.db, "p", "m", vec![limit(Metric::RequestUnits, "day", 10.0, Scope::Account)]);
    let need = Need { units: 4.0, ..Need::tokens(1, 1) };
    k.quotas.try_hold(&r, &need, "1", MINUTE).unwrap().unwrap();
    k.quotas.try_hold(&r, &need, "2", MINUTE).unwrap().unwrap();
    assert!(k.quotas.try_hold(&r, &need, "3", MINUTE).unwrap().is_err());
}

#[test]
fn unknown_usage_counts_as_everything_that_was_planned() {
    let k = kit();
    let r = route(&k.db, "p", "m", vec![limit(Metric::TokensTotal, "day", 10_000.0, Scope::Model)]);
    k.quotas.settle(&k.hold(&r, 1_000, 2_000).unwrap(), Outcome::Used(&Usage::default())).unwrap();
    assert_eq!(k.left(&r, Metric::TokensTotal), 7_000.0);
}

#[test]
fn what_never_left_the_computer_is_given_back_and_a_refusal_costs_one_request() {
    let k = kit();
    let r = route(
        &k.db,
        "p",
        "m",
        vec![
            limit(Metric::Requests, "day", 10.0, Scope::Model),
            limit(Metric::TokensTotal, "day", 1_000.0, Scope::Model),
        ],
    );
    k.quotas.settle(&k.hold(&r, 100, 100).unwrap(), Outcome::NotSent).unwrap();
    assert_eq!((k.left(&r, Metric::Requests), k.left(&r, Metric::TokensTotal)), (10.0, 1_000.0));
    k.quotas.settle(&k.hold(&r, 100, 100).unwrap(), Outcome::Rejected).unwrap();
    assert_eq!((k.left(&r, Metric::Requests), k.left(&r, Metric::TokensTotal)), (9.0, 1_000.0));
}

#[test]
fn after_a_crash_the_hold_counts_as_used_and_the_place_is_free_again() {
    let k = kit();
    let r = route(
        &k.db,
        "p",
        "m",
        vec![
            limit(Metric::TokensTotal, "day", 1_000.0, Scope::Model),
            limit(Metric::Concurrent, "in_flight", 1.0, Scope::Account),
        ],
    );
    let lost = k.hold(&r, 300, 300).unwrap();
    assert!(k.hold(&r, 1, 1).is_err(), "one at a time");
    k.clock.advance(MINUTE);
    assert_eq!(k.quotas.recover().unwrap(), 2);
    assert_eq!(k.left(&r, Metric::TokensTotal), 400.0);
    k.hold(&r, 100, 100).unwrap();
    // The answer arrives after all.
    k.quotas.settle(&lost, Outcome::Used(&usage(300, 10))).unwrap();
    assert_eq!(k.left(&r, Metric::TokensTotal), 1_000.0 - 310.0 - 200.0);
}

#[test]
fn the_providers_own_count_wins_when_it_is_lower() {
    let k = kit();
    let r = route(&k.db, "p", "m", vec![limit(Metric::TokensTotal, "minute", 8_000.0, Scope::Model)]);
    let hold = k.hold(&r, 100, 100).unwrap();
    k.clock.advance(SECOND);
    let reset = k.clock.now() + 20 * SECOND;
    // Another program used most of the minute.
    let item = ReportItem {
        metric: Metric::TokensTotal,
        window: Some(Window::Seconds(60)),
        limit: Some(8_000.0),
        remaining: Some(1_000.0),
        reset_at: Some(reset),
    };
    k.quotas.report(&r, &QuotaReport { items: vec![item] }).unwrap();
    k.quotas.settle(&hold, Outcome::Used(&usage(100, 100))).unwrap();
    assert_eq!(k.left(&r, Metric::TokensTotal), 1_000.0);
    k.clock.advance(SECOND);
    k.hold(&r, 300, 300).unwrap();
    assert_eq!(k.left(&r, Metric::TokensTotal), 400.0, "what we use after the report still counts");
    assert_eq!(k.hold(&r, 500, 500).unwrap_err().at(), Some(reset));
    k.clock.set(reset);
    assert_eq!(k.left(&r, Metric::TokensTotal), 8_000.0 - 800.0, "after the reset only our own count is left");
}

#[test]
fn a_limit_the_provider_reports_replaces_the_published_one() {
    let k = kit();
    let mut r = route(&k.db, "p", "m", vec![limit(Metric::Requests, "day", 50.0, Scope::Account)]);
    let item = ReportItem {
        metric: Metric::Requests,
        window: Some(Window::Day),
        limit: Some(1_000.0),
        remaining: Some(990.0),
        reset_at: None,
    };
    k.quotas.report(&r, &QuotaReport { items: vec![item] }).unwrap();
    assert_eq!(k.left(&r, Metric::Requests), 990.0);
    k.hold(&r, 1, 1).unwrap();
    assert_eq!(k.quotas.levels(&r).unwrap()[0].limit, Some(1_000.0), "using it does not bring the old number back");
    r.constraints[0].limit = Some(20.0);
    k.hold(&r, 1, 1).unwrap();
    assert_eq!(k.quotas.levels(&r).unwrap()[0].limit, Some(20.0), "a new profile does");
}

#[test]
fn a_daily_refusal_closes_the_day_and_nothing_else() {
    let k = kit();
    let r = route(
        &k.db,
        "p",
        "m",
        vec![
            limit(Metric::Requests, "minute", 10.0, Scope::Model),
            calendar(limit(Metric::Requests, "day", 100.0, Scope::Model), "UTC"),
        ],
    );
    let until = k
        .quotas
        .used_up(&r, Some(LimitHint { metric: Some(Metric::Requests), window: Some(Window::Day) }), None)
        .unwrap();
    assert_eq!(until, parse_time("2026-12-24T00:00:00Z"));
    let levels = k.quotas.levels(&r).unwrap();
    assert_eq!((levels[0].remaining, levels[1].remaining), (Some(10.0), Some(0.0)));
    k.clock.set(until.unwrap());
    k.hold(&r, 1, 1).unwrap();
    // A refusal that does not say which allowance it was closes none.
    assert_eq!(k.quotas.used_up(&r, None, Some(123)).unwrap(), Some(123));
    k.hold(&r, 1, 1).unwrap();
}

#[test]
fn too_many_at_once_closes_nothing() {
    let k = kit();
    let r = route(
        &k.db,
        "p",
        "m",
        vec![
            limit(Metric::Concurrent, "in_flight", 2.0, Scope::Account),
            limit(Metric::Requests, "day", 100.0, Scope::Account),
        ],
    );
    let hint = LimitHint { metric: Some(Metric::Concurrent), window: Some(Window::InFlight) };
    assert_eq!(k.quotas.used_up(&r, Some(hint), None).unwrap(), None);
    k.clock.advance(3 * domain::clock::DAY);
    k.hold(&r, 1, 1).unwrap();
}

#[test]
fn cached_tokens_can_count_less() {
    let k = kit();
    let mut c = limit(Metric::TokensTotal, "week", 1_000.0, Scope::Account);
    c.weights = Some(Weights { input: 1.0, cached: 0.1, output: 1.0 });
    let r = route(&k.db, "p", "m", vec![c]);
    let used = Usage { cached_tokens: Some(400), ..usage(500, 0) };
    k.quotas.settle(&k.hold(&r, 500, 0).unwrap(), Outcome::Used(&used)).unwrap();
    assert_eq!(k.left(&r, Metric::TokensTotal), 860.0);
}

#[test]
fn old_rows_go_but_a_trial_is_never_forgotten() {
    let k = kit();
    let r = route(
        &k.db,
        "p",
        "m",
        vec![
            limit(Metric::Requests, "day", 10.0, Scope::Account),
            limit(Metric::RequestUnits, "total", 10.0, Scope::Account),
        ],
    );
    k.quotas.settle(&k.hold(&r, 1, 1).unwrap(), Outcome::Used(&usage(1, 1))).unwrap();
    k.clock.advance(60 * DAY);
    assert_eq!(k.quotas.prune().unwrap(), 1);
    assert_eq!((k.left(&r, Metric::Requests), k.left(&r, Metric::RequestUnits)), (10.0, 9.0));
}

#[test]
fn an_allowance_nobody_published_does_not_block() {
    let k = kit();
    let mut c = limit(Metric::Requests, "day", 0.0, Scope::Project);
    c.limit = None;
    let r = route(&k.db, "p", "m", vec![c]);
    k.hold(&r, 1, 1).unwrap();
    assert_eq!(k.quotas.levels(&r).unwrap()[0].remaining, None);
}

#[test]
fn numbers_read_well() {
    assert_eq!(
        [amount(1_234_567.0), amount(999.0), amount(1_000.0), amount(2.5), amount(-1_500.0)],
        ["1,234,567", "999", "1,000", "2.50", "-1,500"]
    );
}
