use super::*;
use serde_json::json;

fn check(text: &str) -> Check {
    #[derive(Deserialize)]
    struct Holder {
        check: Check,
    }
    toml::from_str::<Holder>(text).unwrap().check
}

fn score(rule: &str, text: &str) -> f64 {
    grade(&check(rule), None, text).score
}

#[test]
fn numbers_are_read_the_way_people_write_them() {
    let near = "check = { number = { is = 15.6, within = 0.05 } }";
    for good in [
        "Answer: 15.6",
        "It fills up.\n\n**Answer:** 15.6 minutes",
        "**Answer**: 15,6",
        "Answer: $15.6$",
        "answer : ≈ 15.6",
        "Answer: 9.6 + 6 = 15.6 minutes",
        "First I thought Answer: 12.\nAnswer: 15.6",
        "The tank is full after 15.6",
        "### Answer:\n15.60",
        "Answer: \\boxed{15.6}",
    ] {
        assert_eq!(score(near, good), 1.0, "{good}");
    }
    for bad in ["Answer: 15", "Answer: 156", "Answer: 1.56 or so", "", "I do not know", "15.6\nAnswer: 16"] {
        assert_eq!(score(near, bad), 0.0, "{bad}");
    }
    assert_eq!(
        numbers("1,234.5 and 1.234,5 and 1'234 and -3 and 1,234 and 12,5"),
        vec![vec![1234.5], vec![1234.5], vec![1234.0], vec![-3.0], vec![1.234, 1234.0], vec![12.5]]
    );
    let why = grade(&check(near), None, "Answer: 17").faults;
    assert_eq!(why, ["The right answer is 15.6, not \"17\"."]);
}

#[test]
fn words_may_come_in_any_dress_but_not_in_any_order() {
    let list = "check = { exact = [\"Dan, Ben, Ada\"] }";
    for good in
        ["Answer: Dan, Ben, Ada", "**Answer:** dan,ben, ada.", "Answer: `Dan, Ben, Ada`", "x\nAnswer:\n\nDan, Ben, Ada"]
    {
        assert_eq!(score(list, good), 1.0, "{good}");
    }
    assert_eq!(score(list, "Answer: Ben, Dan, Ada"), 0.0);
    let loud = "check = { exact = [\"STORM;EVERY\"] }";
    assert_eq!((score(loud, "Answer: STORM;EVERY"), score(loud, "Answer: Storm;Every")), (1.0, 0.0));
    assert_eq!(score("check = { exact = [\"[6, 3, 10]\"] }", "Answer: `[6, 3, 10]`"), 1.0);
}

#[test]
fn json_gets_points_for_every_value_and_half_of_them_in_the_wrong_shape() {
    let c = check(
        "check = { json = { expect = [{ at = \"/a\", is = 32 }, { at = \"/b/0/name\", has = \"mug\" }, { at = \"/c\", set = [2, 4] }, { at = \"/d\", exactly = \"x\\ny\" }] } }",
    );
    let form = json!({ "type": "object", "additionalProperties": false, "required": ["a", "b", "c", "d"],
        "properties": { "a": { "type": "number" }, "b": { "type": "array" }, "c": { "type": "array" }, "d": { "type": "string" } } });
    let of = |text: &str| grade(&c, Some(&form), text);
    let right = r#"{"a": 32.0, "b": [{"name": "Blue Mug"}], "c": [4, 2], "d": "x\ny"}"#;
    assert_eq!(of(right), Grade::right());
    assert_eq!(of(&format!("Here you are:\n```json\n{right}\n```")).score, 1.0);
    let half = of(r#"{"a": 32, "b": [{"name": "blue mug"}], "c": [4, 2], "d": "x\ny", "more": 1}"#);
    assert!(half.score == 0.5 && half.faults[0].contains("shape"), "{half:?}");
    let two = of(r#"{"a": 31, "b": [{"name": "blue mug"}], "c": [4, 2, 5], "d": "x\ny"}"#);
    assert_eq!((two.score, two.faults.len()), (0.5, 2));
    assert_eq!(two.faults[0], "a: 31 instead of 32.");
    assert_eq!(of("I cannot do that.").score, 0.0);
}

#[test]
fn queries_and_patterns_are_really_run() {
    let c = check(
        "[check.sql]\nsetup = \"CREATE TABLE t(a TEXT, n INTEGER); INSERT INTO t VALUES ('x', 1), ('y', 2);\"\nrows = [[\"y\", 2], [\"x\", 1]]",
    );
    let of = |text: &str| grade(&c, None, text);
    assert_eq!(of("```sql\nSELECT a, n FROM t ORDER BY n DESC;\n```").score, 1.0);
    assert_eq!(
        of("First try:\n```\nSELECT 1\n```\nBetter:\n```sql\nSELECT a, n * 1.0 FROM t ORDER BY a DESC\n```").score,
        1.0
    );
    assert_eq!(of("SELECT a, n FROM t ORDER BY n DESC").score, 1.0);
    assert!(of("```sql\nSELECT a, n FROM t\n```").faults[0].contains("gives \"x 1, y 2\" instead of \"y 2, x 1\""));
    assert!(of("```sql\nDROP TABLE t\n```").faults[0].contains("cannot be used"));

    let c = check("check = { pattern = { yes = [\"AB-1\"], no = [\"AB-\", \"xAB-1\", \"AB-1x\"] } }");
    let of = |text: &str| grade(&c, None, text);
    for good in ["```\n[A-Z]{2}-\\d\n```", "```regex\n^[A-Z]{2}-[0-9]$\n```", "`[A-Z]{2}-\\d+`", "/^[A-Z][A-Z]-\\d$/"] {
        assert_eq!(of(good).score, 1.0, "{good}");
    }
    assert_eq!(of("```\n[A-Z]{2}-\\d*\n```").faults, ["It lets in \"AB-\"."]);
    assert_eq!(of("```\n(?=AB)AB-1\n```").score, 0.0, "look-ahead was not allowed");
    assert_eq!(of("").score, 0.0);
}

#[test]
fn rules_are_counted_one_by_one() {
    let c = "check = { rules = [{ lines = 2 }, { each_starts = \"- \" }, { words_per_line = 4 }, { in_one_line = \"river\" }, { without = [\",\"] }, { only_last_ends = \"!\" }] }";
    assert_eq!(score(c, "- Walk to the river\n- Come home again!"), 1.0);
    assert_eq!(score(c, "```\n- Walk to the river\n- Come home again!\n```"), 1.0);
    let bad = grade(&check(c), None, "- Walk along the riverbank slowly, today!\nCome home!");
    assert_eq!((bad.score, bad.faults.len()), (1.0 / 6.0, 5), "{:?}", bad.faults);
    assert_eq!(score(c, ""), 0.0);

    let small = "check = { rules = [{ words_max = 5 }, { small_letters = true }, { has = [\"gas\"] }] }";
    assert_eq!((score(small, "warm gas makes bread rise"), score(small, "Warm air")), (1.0, 1.0 / 3.0));
}

#[test]
fn sentences_and_languages() {
    assert_eq!(sentences("One. Two! Three? 2.5 is a number… Yes"), 5);
    assert_eq!(sentences("مرحبا بك. سيصل الطرد يوم الخميس؟"), 2);
    assert_eq!(sentences("今日は休みです。また明日。"), 2);
    assert_eq!(sentences("..."), 0);
    let french = "Les abeilles visitent les fleurs du jardin et les aident à donner des fruits.";
    let malay = "Kedai tidak dibuka pada hari Selasa, tetapi anda boleh mengambil bungkusan dari jiran.";
    assert!(is_language("fr", french) && !is_language("en", french) && !is_language("es", french));
    assert!(is_language("ms", malay) && !is_language("fr", malay));
    assert!(
        is_language("en", "The bees are good for the garden and for us.") && !is_language("fr", "Bees matter a lot.")
    );
    assert!(is_language("ar", "عميلنا العزيز، سيصل طردك يوم الخميس.") && !is_language("ar", "Dear customer"));
    assert!(is_language("ja", "火曜日は休みです") && !is_language("fr", "") && !knows_language("xx"));
}

#[test]
fn a_translation_keeps_its_facts() {
    let c = "check = { words = { has = [[\"martes\"], [\"seis\", \"6\"]], without = [\"tuesday\"] } }";
    assert_eq!(score(c, "Los martes hasta las SEIS"), 1.0);
    let bad = grade(&check(c), None, "Tuesday hasta las 6");
    assert!((bad.score - 1.0 / 3.0).abs() < 1e-9 && bad.faults.len() == 2, "{bad:?}");
    assert_eq!(score(c, ""), 0.0);
}

// Tools ------------------------------------------------------------------------------------------

fn tool(name: &str, field: &str) -> ToolSpec {
    let parameters = json!({ "type": "object", "additionalProperties": false, "required": [field], "properties": { field: { "type": "string" } } });
    ToolSpec { name: name.into(), description: "-".into(), parameters }
}

fn call(name: &str, args: &str) -> ToolCall {
    ToolCall { id: "c".into(), name: name.into(), arguments: args.into() }
}

fn play(text: &str) -> Play {
    match check(text) {
        Check::Tools(play) => play,
        _ => panic!("no tools"),
    }
}

const SHOP: &str = r#"
[check.tools]
answer = [["204.40", "204,40"]]
[[check.tools.calls]]
tool = "find"
args = { name = { any = ["ada", "ada lee"] } }
gives = "c1"
[[check.tools.calls]]
tool = "order"
args = { id = "o1" }
gives = "84.50"
together = "x"
[[check.tools.calls]]
tool = "order"
args = { id = "o2" }
gives = "119.90"
together = "x"
[[check.tools.calls]]
tool = "order"
args = { id = "o3" }
gives = "1.00"
allowed = true
"#;

#[test]
fn a_perfect_play_gets_everything_and_what_was_not_asked_for_is_not_marked() {
    let (play, tools) = (play(SHOP), [tool("find", "name"), tool("order", "id"), tool("mail", "to")]);
    let mut stage = Stage::new(&play, &tools);
    assert_eq!(stage.answer(&[call("find", r#"{"name":"Ada Lee"}"#)]), ["c1"]);
    assert_eq!(
        stage.answer(&[
            call("order", r#"{"id":"o2"}"#),
            call("order", r#"{"id":"o1"}"#),
            call("order", r#"{"id":"o3"}"#)
        ]),
        ["119.90", "84.50", "1.00"]
    );
    let g = stage.grade("Together they come to €204.40.");
    assert!(g.is_right() && g.faults.is_empty(), "{g:?}");
    assert!(!g.marks.contains_key("recovery"), "nothing went wrong, so nothing is known about recovery");
    let g = stage.grade("About 200.");
    assert!(g.marks["results"] == 0.0 && g.faults[0].contains("204.40"), "{g:?}");
}

#[test]
fn slips_cost_points_and_getting_over_them_brings_some_back() {
    let (play, tools) = (play(SHOP), [tool("find", "name"), tool("order", "id"), tool("mail", "to")]);
    let mut stage = Stage::new(&play, &tools);
    assert!(stage.answer(&[call("find", "{oops")])[0].contains("not valid JSON"));
    assert!(stage.answer(&[call("find", r#"{"who":"ada"}"#)])[0].starts_with("Error: "));
    assert_eq!(stage.answer(&[call("find", r#"{"name":"ada"}"#)]), ["c1"]);
    assert!(stage.answer(&[call("mail", r#"{"to":"ada"}"#), call("fax", "{}")])[1].contains("no tool named fax"));
    stage.answer(&[call("order", r#"{"id":"o1"}"#)]);
    stage.answer(&[call("order", r#"{"id":"o1"}"#), call("order", r#"{"id":"o2"}"#)]);
    let g = stage.grade("204,40 euros");
    assert_eq!(g.marks["selection"], 3.0 / 5.0);
    assert!((g.marks["arguments"] - 2.5 / 3.0).abs() < 1e-9, "{:?}", g.marks);
    assert_eq!(
        (g.marks["completion"], g.marks["results"], g.marks["parallel"], g.marks["recovery"]),
        (1.0, 1.0, 0.0, 1.0)
    );
    assert!(g.score > 0.7 && g.score < 0.8, "{}", g.score);
    assert!(g.faults.iter().any(|f| f.contains("one after the other")), "{:?}", g.faults);
    let g = stage.grade("");
    assert_eq!((g.marks["completion"], g.marks["recovery"]), (0.0, 0.0));
}

#[test]
fn an_answer_from_the_blue_is_worth_little() {
    let (play, tools) = (play(SHOP), [tool("find", "name"), tool("order", "id")]);
    let stage = Stage::new(&play, &tools);
    let g = stage.grade("I would say 204.40.");
    assert_eq!(
        (g.marks["selection"], g.marks["arguments"], g.marks["completion"], g.marks["parallel"]),
        (0.0, 0.0, 0.0, 0.0)
    );
    assert!(g.score < 0.2, "{g:?}");
}

#[test]
fn a_tool_that_wants_it_differently_is_no_fault_of_the_model() {
    let play = play(
        "[check.tools]\nanswer = [[\"07:42\"]]\n[[check.tools.calls]]\ntool = \"train\"\nargs = { day = \"24/06/2026\" }\ngives = \"07:42\"\notherwise = \"Error: the day must be written as DD/MM/YYYY.\"",
    );
    let tools = [tool("train", "day")];
    let mut stage = Stage::new(&play, &tools);
    assert!(stage.answer(&[call("train", r#"{"day":"2026-06-24"}"#)])[0].contains("DD/MM/YYYY"));
    let lost = stage.grade("I could not find it.");
    assert_eq!((lost.marks["recovery"], lost.marks["completion"]), (0.0, 0.0));
    assert_eq!(stage.answer(&[call("train", r#"{"day":"24/06/2026"}"#)]), ["07:42"]);
    let g = stage.grade("At 07:42.");
    assert!(g.is_right() && g.marks["arguments"] == 1.0 && g.marks["recovery"] == 1.0, "{g:?}");
}

#[test]
fn no_tool_needed_means_no_tool_used() {
    let (play, tools) = (play("[check.tools]\nanswer = [[\"59\"]]"), [tool("find", "name")]);
    assert!(Stage::new(&play, &tools).grade("It is 59.").is_right());
    let mut stage = Stage::new(&play, &tools);
    assert_eq!(stage.answer(&[call("find", r#"{"name":"59"}"#)]), ["Nothing was found."]);
    let g = stage.grade("It is 59.");
    assert!(g.marks["selection"] == 0.0 && g.faults[0].contains("No tool was needed"), "{g:?}");
    assert!(g.score > 0.5 && g.score < 0.6);
}

#[test]
fn amounts_are_found_however_they_are_grouped() {
    let play = play("[check.tools]\nanswer = [[\"48215\"]]");
    for text in ["48,215 yen", "48 215 ¥", "¥48215", "48.215 JPY", "48\u{202f}215"] {
        assert!(Stage::new(&play, &[]).grade(text).is_right(), "{text}");
    }
    assert!(!Stage::new(&play, &[]).grade("48,000 yen").is_right());
}
