use super::*;
use crate::grade::{Stage, grade};
use domain::chat::ToolCall;
use domain::tokens::estimate_request;
use serde_json::json;
use std::collections::BTreeMap;

/// A right and a wrong answer to every test the app comes with, written as models write.
const ANSWERS: [(&str, &str, &str); 30] = [
    (
        "reasoning.stalls",
        "Finn has 4 …\n\n**Answer:** Dan, Ben, Ada, Finn, Eva, Cleo",
        "Answer: Ben, Dan, Ada, Finn, Eva, Cleo",
    ),
    ("reasoning.tank", "240 + 30·6 = 420, then 480 / 50 = 9.6.\n\nAnswer: 15.6 minutes", "Answer: 13.2"),
    ("reasoning.workdays", "Answer: 2026-04-07", "Answer: 2026-04-03"),
    ("reasoning.gloves", "In the worst case 12 gloves of one side each.\nAnswer: **13**", "Answer: 3"),
    (
        "coding.orders",
        "```sql\nSELECT o.customer, COALESCE((SELECT SUM(p.total) FROM orders p WHERE p.customer = o.customer AND p.status <> 'cancelled'), 0) AS sum\nFROM orders o\nWHERE o.status = 'cancelled' AND o.placed = (SELECT MAX(q.placed) FROM orders q WHERE q.customer = o.customer)\nORDER BY o.customer;\n```",
        "```sql\nSELECT customer, SUM(CASE WHEN status <> 'cancelled' THEN total ELSE 0 END) FROM orders o WHERE (SELECT status FROM orders WHERE customer = o.customer ORDER BY id DESC LIMIT 1) = 'cancelled' GROUP BY customer ORDER BY customer\n```",
    ),
    ("coding.pattern", "```\n[A-Z]{2}-[1-9]\\d{2,4}(\\.[a-f])?\n```", "```\n[A-Z]{2}-\\d{3,5}(\\.[a-f])?\n```"),
    ("coding.trace", "Answer: `[6, 3, 10]`", "Answer: [3, 10]"),
    ("debugging.window", "{\"line\": 3, \"result\": 17}", "{\"line\": 5, \"result\": 9}"),
    (
        "debugging.report",
        "```sql\nSELECT c.name, COUNT(DISTINCT o.id) AS orders, COALESCE(SUM(i.price * i.count), 0) AS total\nFROM customers c LEFT JOIN orders o ON o.customer_id = c.id LEFT JOIN items i ON i.order_id = o.id\nGROUP BY c.id, c.name ORDER BY c.name;\n```",
        "```sql\nSELECT c.name, count(*) AS orders, sum(i.price * i.count) AS total FROM customers c LEFT JOIN orders o ON o.customer_id = c.id LEFT JOIN items i ON i.order_id = o.id GROUP BY c.name ORDER BY c.name\n```",
    ),
    (
        "json.order",
        r#"{"date":"2026-05-03","customer":"Lena Okafor","payment":"card","address":{"street":"14 Harbour Lane","city":"Cork"},"items":[{"name":"blue mug","count":2,"price":7.5,"gift_wrap":false},{"name":"teapot","count":1,"price":32.0,"gift_wrap":true}]}"#,
        r#"{"date":"3 May 2026","customer":"Lena Okafor","payment":"card","address":"14 Harbour Lane, Cork","items":[]}"#,
    ),
    (
        "json.quotes",
        "{\"text\": \"He wrote: \\\"Look in C:\\\\new\\\\table\\\" and left.\\nNobody \\\"looked\\\".\", \"quotes\": 4}",
        "{\"text\": \"He wrote: \\\"Look in C:\\new\\table\\\" and left.\\nNobody \\\"looked\\\".\", \"quotes\": 4}",
    ),
    (
        "extraction.workshop",
        r#"{"weekday":"Thursday","day":16,"time":"14:30","people":10,"vegetarians":3,"floor":2,"email":"office@lindenhof.example"}"#,
        r#"{"weekday":"Tuesday","day":14,"time":"14:30","people":11,"vegetarians":3,"floor":2,"email":"office@lindenhof.example"}"#,
    ),
    (
        "extraction.expenses",
        r#"{"lena": 27.40, "omar": 19.00, "kai": 10.5}"#,
        r#"{"lena": 32.4, "omar": 19, "kai": 10.5}"#,
    ),
    ("documents.library", "Drill: 8 days, 3 free, 5 × 4 = 20. Ladder: 5 × 3 = 15.\nAnswer: 35", "Answer: 33"),
    ("long.store_rooms", "Room 17 was corrected to 38.\nAnswer: 84", "Answer: 129"),
    (
        "translation.spanish",
        "La tienda no abre los martes, pero puede recoger el paquete en casa del vecino hasta las seis de la tarde.",
        "La tienda no abre los jueves, pero puede recoger el parcel.",
    ),
    (
        "translation.japanese",
        "火曜日はお店が開いていませんが、夕方6時までお隣さんで荷物を受け取れます。",
        "水曜日は休みです。",
    ),
    (
        "translation.malay",
        "Kedai tidak dibuka pada hari Selasa, tetapi anda boleh mengambil bungkusan itu daripada jiran sehingga pukul enam petang.",
        "Kedai dibuka pada hari Isnin.",
    ),
    (
        "languages.french",
        "Les abeilles transportent le pollen d'une fleur à l'autre. Sans elles, beaucoup de plantes ne donnent ni fruits ni graines. Un jardin avec des abeilles est donc plus riche et plus vivant.",
        "Bees carry pollen. They matter.",
    ),
    (
        "languages.arabic",
        "عزيزي العميل، يسعدنا إبلاغك بأن طردك سيصل يوم الخميس. شكرًا لثقتك بنا.",
        "عزيزي العميل، سيصل طردك غدًا.",
    ),
    (
        "instructions.river",
        "- We start early in the cool morning\n- The path follows the river for miles\n- We rest under an old oak tree\n- Then we walk home happy and tired!",
        "- We start early, before the sun is up over the hills\n- The river is wide!\n- We cross the river",
    ),
    (
        "instructions.reverse",
        "Answer: STORM;EVERY;BEFORE;ONCE;BLINK;LIGHTS;HARBOUR;QUIET",
        "Answer: storm;big;every;before;once;blink;lights;harbour;quiet;the",
    ),
    (
        "instructions.bread",
        "in a warm place yeast eats sugar and makes gas. the gas is trapped in the dough and lifts it.",
        "Yeast makes the dough rise in about 60 minutes.",
    ),
    ("review.kettle", r#"{"broken": [2, 4, 7, 8]}"#, r#"{"broken": [2, 3, 7]}"#),
    ("review.ferry", r#"{"not_true": [2, 5, 6]}"#, r#"{"not_true": [2, 6]}"#),
    ("planning.two_workers", "Answer: 10 hours", "Answer: 9"),
    (
        "planning.order",
        "Answer: measure, buy, cut, invoice, sand, assemble, varnish, deliver",
        "Answer: measure, buy, cut, sand, invoice, assemble, varnish, deliver",
    ),
    ("vision.sign", "5 × 9.5 + 4 = 51.5\nAnswer: 51.5", "Answer: 47.5"),
    (
        "vision.shapes",
        r#"{"red_circles": 4, "blue_circles": 2, "red_squares": 1, "blue_squares": 3, "green_triangles": 2}"#,
        r#"{"red_circles": 5, "blue_circles": 2, "red_squares": 1, "blue_squares": 4, "green_triangles": 2}"#,
    ),
    ("vision.chart", r#"{"best_day": "Thu", "difference": 50}"#, r#"{"best_day": "Sat", "difference": 40}"#),
];

/// Right calls in the order a good model makes them, one line for each turn, and its last answer.
const PLAYS: [(&str, &[&[(&str, &str)]], &str); 6] = [
    (
        "tools.money",
        &[&[("convert_money", r#"{"amount":250,"from":"CHF","to":"JPY"}"#)]],
        "That is about ¥48,215 today.",
    ),
    ("tools.none", &[], "59 is the prime number."),
    (
        "tools.room",
        &[&[(
            "book_room",
            r#"{"room":"lake","date":"2026-05-01","from":"09:15","to":"12:00","people":12,"needs":["whiteboard","projector"]}"#,
        )]],
        "Done! The booking number is LK-4471.",
    ),
    (
        "tools.open_orders",
        &[
            &[("find_customer", r#"{"name":"Priya Nair"}"#)],
            &[("list_orders", r#"{"customer_id":"c_118"}"#)],
            &[("get_order", r#"{"order_id":"o_9"}"#), ("get_order", r#"{"order_id":"o_12"}"#)],
        ],
        "The two open orders come to €204.40.",
    ),
    (
        "tools.weather",
        &[&[
            ("get_weather", r#"{"city":"Oslo","date":"2026-06-24"}"#),
            ("get_weather", r#"{"city":"Lima, Peru","date":"2026-06-24"}"#),
            ("get_weather", r#"{"city":"Hanoi","date":"2026-06-24"}"#),
        ]],
        "Hanoi is the warmest with 36 °C.",
    ),
    (
        "tools.train",
        &[
            &[("train_times", r#"{"from":"Ghent","to":"Lille","day":"2026-06-24"}"#)],
            &[("train_times", r#"{"from":"Ghent","to":"Lille","day":"24/06/2026"}"#)],
        ],
        "The first train leaves at 07:42.",
    ),
];

fn able() -> Capabilities {
    Capabilities {
        input: vec![Modality::Text, Modality::Image],
        tools: Some(true),
        json_mode: Some(true),
        ..Default::default()
    }
}

#[test]
fn the_apps_own_tests_are_whole() {
    let (suite, problems) = Suite::load(None);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(suite.tests.len(), ANSWERS.len() + PLAYS.len());
    let mut ids: Vec<&str> = suite.tests.iter().map(|t| t.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), suite.tests.len(), "an id is there twice");
    for p in &suite.profiles {
        let tests = suite.of(p);
        assert!(!tests.is_empty() && p.tests.iter().all(|t| suite.test(t).is_some()), "{}", p.id);
        assert!(p.groups.iter().all(|g| g == "*" || suite.groups.iter().any(|x| x.id == *g)), "{}", p.id);
    }
    assert_eq!(suite.of(suite.profiles.iter().find(|p| p.id == "all").unwrap()).len(), suite.tests.len());
    let kinds: Vec<TaskKind> = suite.tests.iter().map(|t| suite.kind(t)).collect();
    assert!(TaskKind::ALL.iter().all(|k| kinds.contains(k)), "every kind of task the router knows is tested");
}

#[test]
fn every_test_takes_a_right_answer_and_marks_a_wrong_one_down() {
    let (suite, _) = Suite::load(None);
    for (id, right, wrong) in ANSWERS {
        let test = suite.test(id).unwrap_or_else(|| panic!("{id} is gone"));
        let good = grade(&test.check, test.form.as_ref(), right);
        assert!(good.is_right(), "{id}: {good:?}");
        let bad = grade(&test.check, test.form.as_ref(), wrong);
        assert!(bad.score < 0.8 && !bad.faults.is_empty(), "{id}: {bad:?}");
        assert!(grade(&test.check, test.form.as_ref(), "").score == 0.0, "{id}: silence is worth something");
    }
}

#[test]
fn every_test_with_tools_can_be_done_as_it_is_written() {
    let (suite, _) = Suite::load(None);
    for (id, turns, last) in PLAYS {
        let test = suite.test(id).unwrap_or_else(|| panic!("{id} is gone"));
        let Check::Tools(play) = &test.check else { panic!("{id} has no tools") };
        let tools = suite.offered(test);
        let mut stage = Stage::new(play, &tools);
        for turn in turns {
            let calls: Vec<ToolCall> = turn
                .iter()
                .map(|(name, args)| ToolCall { id: "c".into(), name: name.to_string(), arguments: args.to_string() })
                .collect();
            stage.answer(&calls);
        }
        let g = stage.grade(last);
        assert!(g.is_right(), "{id}: {g:?} {:?}", stage.acts);
        assert!(turns.len() < test.requests as usize || turns.is_empty(), "{id}: \"requests\" is too low");
    }
}

#[test]
fn a_question_goes_out_complete_and_only_with_what_the_model_can_do() {
    let (suite, _) = Suite::load(None);
    let of = |id: &str, caps: &Capabilities| suite.request(suite.test(id).unwrap(), caps);
    let long = of("long.store_rooms", &able());
    let text = long.last_user_text();
    assert!(!text.contains("{long}") && text.contains("Room 17: 83 crates") && text.contains("\nCorrection: room 17"));
    assert_eq!(text.matches("Room 17:").count(), 1);
    assert!((3_000..9_000).contains(&estimate_request(&long)), "{}", estimate_request(&long));
    assert_eq!(text, of("long.store_rooms", &able()).last_user_text(), "always the same text");
    let sign = of("vision.sign", &able());
    assert!(sign.modalities().contains(&Modality::Image));
    assert!(of("json.order", &able()).response_format.is_some());
    assert!(of("json.order", &Capabilities::default()).response_format.is_none());
    assert_eq!(of("tools.none", &able()).tools.len(), 8);
    let blind = Capabilities::default();
    assert_eq!(suite.lacks(suite.test("vision.sign").unwrap(), &blind), Some("It cannot see pictures."));
    assert_eq!(suite.lacks(suite.test("tools.none").unwrap(), &blind), Some("It cannot use tools."));
    assert_eq!(suite.lacks(suite.test("vision.sign").unwrap(), &able()), None);
}

#[test]
fn a_users_file_adds_replaces_and_says_what_is_wrong_with_it() {
    let folder = std::env::temp_dir().join(domain::ids::new_id("savsuite"));
    std::fs::create_dir_all(folder.join("benchmarks")).unwrap();
    std::fs::write(folder.join("benchmarks/mine.png"), b"png").unwrap();
    let mine = r#"
        [[group]]
        id = "mine"
        name = "My own"
        kind = "chat"
        [[profile]]
        id = "quick"
        name = "Mine only"
        groups = ["mine"]
        [[test]]
        id = "reasoning.tank"
        version = 2
        name = "Changed"
        group = "reasoning"
        ask = "2 + 2?"
        check = { number = { is = 4 } }
        [[test]]
        id = "mine.picture"
        version = 1
        name = "A picture"
        group = "mine"
        picture = "mine.png"
        ask = "What is this?"
        check = { exact = ["a cat"] }
        [[test]]
        id = "mine.lost"
        version = 1
        name = "A picture from elsewhere"
        group = "mine"
        picture = "../secret.png"
        ask = "What is this?"
        check = { exact = ["a cat"] }
        [[test]]
        id = "mine.sql"
        version = 1
        name = "Broken"
        group = "mine"
        ask = "?"
        check = { sql = { setup = "CREATE TABEL x", rows = [] } }
    "#;
    std::fs::write(folder.join("benchmarks.toml"), mine).unwrap();
    let (suite, problems) = Suite::load(Some(&folder));
    assert_eq!(suite.test("reasoning.tank").map(|t| t.version), Some(2));
    assert_eq!(suite.of(suite.profiles.iter().find(|p| p.id == "quick").unwrap()).len(), 1);
    assert!(
        suite.test("mine.picture").is_some() && suite.test("mine.lost").is_none() && suite.test("mine.sql").is_none()
    );
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems.iter().all(|p| p.starts_with("benchmarks.toml: ")));
    std::fs::write(folder.join("benchmarks.toml"), "[[test]]\nid = 3").unwrap();
    let (suite, problems) = Suite::load(Some(&folder));
    assert!(suite.tests.len() == ANSWERS.len() + PLAYS.len() && problems[0].contains("is not used"), "{problems:?}");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn nothing_in_a_shown_question_is_cut_where_it_matters() {
    let (suite, _) = Suite::load(None);
    let shown: BTreeMap<String, Value> = suite.tests.iter().map(|t| (t.id.clone(), suite.shown(t))).collect();
    assert!(shown["vision.chart"]["picture"].as_str().unwrap().starts_with("data:image/png;base64,iVBOR"));
    assert!(shown["long.store_rooms"]["ask"].as_str().unwrap().ends_with("and the number."));
    assert_eq!(shown["tools.none"]["tools"].as_array().unwrap().len(), 8);
    assert_eq!(shown["reasoning.tank"]["tools"], json!([]));
}
