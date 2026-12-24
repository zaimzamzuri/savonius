use super::*;
use crate::testkit::Lab;
use domain::task::TaskKind;
use mock::Reply;
use serde_json::json;
use std::sync::Mutex;

#[derive(Default)]
struct Notes(Mutex<Vec<Message>>);

impl Diary for Notes {
    fn note(&self, message: &Message, _: Option<&Answer>) -> store::Result<()> {
        self.0.lock().unwrap().push(message.clone());
        Ok(())
    }
}

fn brief(lab: &Lab, scope: Scope, text: &str) -> Brief {
    Brief {
        system: "You help.".into(),
        before: vec![],
        turn: vec![Message::user(text)],
        offers: lab.toolbox.offers(&scope),
        scope,
        job: Job { kind: TaskKind::Coding, ..Default::default() },
        purpose: "chat".into(),
        quiet: false,
        pick: None,
        limits: Limits { model_calls: 15, tool_calls: 20, minutes: 5 },
        room: 60_000,
        wait: 0,
        effort: None,
        delivered: None,
    }
}

fn tool(name: &str, args: Value) -> Reply {
    Reply::Tools(vec![(name.into(), args.to_string())])
}

struct Outcome {
    report: Result<Report, ProviderError>,
    notes: Vec<Message>,
}

async fn work(lab: &Lab, brief: Brief) -> Outcome {
    let control = Arc::new(Control::new(0, 0, i64::MAX));
    let notes = Notes::default();
    let report = Agent { desk: &lab.desk, control: &control, diary: &notes }.work(brief).await;
    Outcome { report, notes: notes.0.into_inner().unwrap() }
}

#[tokio::test]
async fn reads_changes_and_answers() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let scope = lab.project(&[("a.txt", "one\n"), ("b.txt", "two\n")], "WORKSPACE_WRITE");
    let two = vec![
        ("read_file".to_string(), json!({ "path": "a.txt" }).to_string()),
        ("read_file".to_string(), json!({ "path": "b.txt" }).to_string()),
    ];
    lab.mock("open").will(
        "alpha",
        [
            Reply::Tools(two),
            tool("write_file", json!({ "path": "c.txt", "content": "one two\n" })),
            Reply::Text("Joined them.".into()),
        ],
    );
    let out = work(&lab, brief(&lab, scope, "Join a.txt and b.txt")).await;
    let report = out.report.unwrap();
    assert_eq!((report.text.as_str(), report.model_calls, report.tool_calls), ("Joined them.", 3, 3));
    assert_eq!((lab.file("c.txt").as_str(), report.route.as_str()), ("one two\n", "alpha at open"));
    let roles: Vec<Role> = out.notes.iter().map(|m| m.role).collect();
    assert_eq!(roles, [Role::Assistant, Role::Tool, Role::Tool, Role::Assistant, Role::Tool, Role::Assistant]);
    assert!(out.notes[1].text().contains("one") && out.notes[2].text().contains("two"), "results keep their order");
}

#[tokio::test]
async fn a_model_that_goes_in_circles_is_stopped() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let scope = lab.project(&[("a.txt", "one\n")], "WORKSPACE_WRITE");
    let again = || tool("read_file", json!({ "path": "a.txt" }));
    lab.mock("open").will("alpha", (0..5).map(|_| again()).chain([Reply::Text("I give up.".into())]));
    let out = work(&lab, brief(&lab, scope.clone(), "Read a.txt")).await;
    let report = out.report.unwrap();
    assert_eq!((report.text.as_str(), report.tool_calls), ("I give up.", 2));
    assert!(report.limited.unwrap().contains("again and again"));
    assert!(out.notes[5].text().contains("exactly this call"), "{:?}", out.notes[5]);
    let last = lab.mock("open").seen().last().unwrap().body.clone();
    assert_eq!(last["tool_choice"], "none");

    // After a change it makes sense to look again.
    lab.mock("open").will(
        "alpha",
        [
            again(),
            again(),
            tool("write_file", json!({ "path": "a.txt", "content": "two\n" })),
            again(),
            Reply::Text("ok".into()),
        ],
    );
    let report = work(&lab, brief(&lab, scope, "Read a.txt")).await.report.unwrap();
    assert_eq!((report.tool_calls, report.limited), (4, None));
}

#[tokio::test]
async fn limits_end_the_work_with_an_answer() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let scope = lab.project(&[("a.txt", "one\n")], "READ_ONLY");
    let find = |i: i32| tool("search_in_files", json!({ "query": format!("word {i}") }));
    lab.mock("open").will("alpha", [find(1), find(2), Reply::Text("That is all I have.".into())]);
    let mut b = brief(&lab, scope.clone(), "Search");
    b.limits.model_calls = 3;
    let report = work(&lab, b).await.report.unwrap();
    assert_eq!((report.text.as_str(), report.model_calls), ("That is all I have.", 3));
    assert!(report.limited.unwrap().contains("model calls"));

    // More calls at once than are left.
    let many =
        (0..6).map(|i| ("search_in_files".to_string(), json!({ "query": format!("w{i}") }).to_string())).collect();
    lab.mock("open").will("alpha", [Reply::Tools(many), Reply::Text("Done.".into())]);
    let mut b = brief(&lab, scope, "Search");
    b.limits.tool_calls = 4;
    let out = work(&lab, b).await;
    assert_eq!(out.report.unwrap().tool_calls, 4);
    assert_eq!(out.notes.iter().filter(|m| m.text().contains("limit of tool calls")).count(), 2);
}

#[tokio::test]
async fn a_long_answer_is_finished_and_put_together() {
    let lab = Lab::with(&[("open", "alpha"), ("other", "beta")]).await;
    let part = |text: &str, why: &str| {
        let line = json!({ "choices": [{ "index": 0, "delta": { "content": text }, "finish_reason": null }] });
        let end = json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": why }], "usage": { "prompt_tokens": 10, "completion_tokens": 5 } });
        Reply::sse(&format!("data: {line}\n\ndata: {end}\n\ndata: [DONE]\n\n"))
    };
    let first = |lab: &Lab| {
        let order = |m: &str| lab.mock(m).seen().iter().filter(|s| s.path.contains("chat")).count();
        (order("open"), order("other"))
    };
    for m in ["open", "other"] {
        let model = if m == "open" { "alpha" } else { "beta" };
        lab.mock(m).will(
            model,
            [part("The first half of the story ", "length"), part("half of the story and its end.", "stop")],
        );
    }
    let out = work(&lab, brief(&lab, Scope::default(), "Tell a story")).await;
    let report = out.report.unwrap();
    assert_eq!(report.text, "The first half of the story and its end.");
    assert_eq!((report.model_calls, out.notes.len()), (2, 1));
    assert!(matches!(first(&lab), (2, 0) | (0, 2)), "the same model goes on: {:?}", first(&lab));
}

#[tokio::test]
async fn when_a_connection_breaks_another_model_finishes_the_answer() {
    let lab = Lab::with(&[("open", "alpha"), ("other", "beta")]).await;
    let route = lab.route_id("open", "alpha");
    lab.mock("open").will("alpha", [Reply::Cut("Once upon a time there was ".into())]);
    lab.mock("other").will("beta", [Reply::Text("a fox.".into())]);
    let mut b = brief(&lab, Scope::default(), "Tell a story");
    b.job.stay = Some(route);
    b.job.prefer = vec!["open".into()];
    let report = work(&lab, b).await.report.unwrap();
    assert_eq!((report.text.as_str(), report.cut.is_none()), ("Once upon a time there was a fox.", true));
    assert_eq!(report.route, "beta at other");
}

#[tokio::test]
async fn a_model_that_cannot_handle_tools_is_replaced() {
    let lab = Lab::with(&[("open", "alpha"), ("other", "beta")]).await;
    let scope = lab.project(&[("a.txt", "one\n")], "READ_ONLY");
    let wrong = |i: i32| tool("read_file", json!({ "file": format!("a{i}.txt") }));
    lab.mock("open").will("alpha", [wrong(1), wrong(2), wrong(3)]);
    lab.mock("other").will("beta", [tool("read_file", json!({ "path": "a.txt" })), Reply::Text("It says one.".into())]);
    let mut b = brief(&lab, scope, "Read a.txt");
    b.job.prefer = vec!["open".into()];
    let report = work(&lab, b).await.report.unwrap();
    assert_eq!((report.text.as_str(), report.route.as_str()), ("It says one.", "beta at other"));
}

#[tokio::test]
async fn a_model_picked_by_hand_is_never_replaced() {
    let lab = Lab::with(&[("open", "alpha"), ("other", "beta")]).await;
    let scope = lab.project(&[("a.txt", "one\n")], "READ_ONLY");
    let pinned = Some(lab.route_id("open", "alpha"));
    // It cannot handle the tools, so it answers without them.
    let wrong = |i: i32| tool("read_file", json!({ "file": format!("a{i}.txt") }));
    lab.mock("open").will("alpha", [wrong(1), wrong(2), wrong(3), Reply::Text("I could not read it.".into())]);
    let mut b = brief(&lab, scope, "Read a.txt");
    b.job.pinned = pinned.clone();
    let report = work(&lab, b).await.report.unwrap();
    assert_eq!(report.text, "I could not read it.");
    assert!(report.limited.unwrap().contains("wrong again and again"));

    // Its connection breaks, so it goes on after a short pause.
    lab.mock("open").will("alpha", [Reply::Cut("Once upon a time there was ".into()), Reply::Text("a fox.".into())]);
    let mut b = brief(&lab, Scope::default(), "Tell a story");
    b.job.pinned = pinned;
    b.wait = 10_000;
    let report = work(&lab, b).await.report.unwrap();
    assert_eq!((report.text.as_str(), report.cut.is_none()), ("Once upon a time there was a fox.", true));
    assert!(lab.mock("other").seen().iter().all(|s| !s.path.contains("chat")));
}

#[tokio::test]
async fn work_goes_on_after_a_crash_without_doing_anything_twice() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let mut scope = lab.project(&[], "WORKSPACE_WRITE");
    lab.db
        .write(|tx| Ok(tx.execute("INSERT INTO runs(id, mode, status, objective, created_at, updated_at) VALUES ('r', 'smart', 'RUNNING', '-', 0, 0)", [])?))
        .unwrap();
    scope.run_id = Some("r".into());
    let call = |id: &str, name: &str| ToolCall {
        id: id.into(),
        name: "write_file".into(),
        arguments: json!({ "path": name, "content": "from the first time\n" }).to_string(),
    };
    // The first call was finished before the crash, the second one never started.
    assert!(lab.toolbox.call(&call("c1", "one.txt"), &scope).await.ok());
    std::fs::write(lab.folder.join("project/one.txt"), "changed by the user since\n").unwrap();
    let mut b = brief(&lab, scope, "Write two files");
    let mut asked = Message::assistant("");
    asked.tool_calls = vec![call("c1", "one.txt"), call("c2", "two.txt")];
    b.turn.push(asked);
    lab.mock("open").will("alpha", [Reply::Text("Both are there.".into())]);
    let out = work(&lab, b).await;
    assert_eq!((out.report.unwrap().text.as_str(), out.notes.len()), ("Both are there.", 3));
    assert_eq!(lab.file("one.txt"), "changed by the user since\n");
    assert_eq!(lab.file("two.txt"), "from the first time\n");
}

#[tokio::test]
async fn more_tools_come_when_the_model_asks() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let scope = lab.project(&[("a.txt", "one\n")], "READ_ONLY");
    lab.mock("open").will(
        "alpha",
        [
            tool(MORE, json!({ "group": "helpers" })),
            tool("calculator", json!({ "expression": "6*7" })),
            Reply::Text("42".into()),
        ],
    );
    let mut b = brief(&lab, scope, "Tell me about this folder");
    b.pick = Some(Pick { text: "Tell me about this folder".into(), mode: Mode::Smart, opened: BTreeSet::new() });
    let out = work(&lab, b).await;
    assert_eq!(out.report.unwrap().text, "42");
    assert!(out.notes[3].text().contains("42"));
    let tools = |i: usize| lab.mock("open").seen()[lab.mock("open").seen().len() - 3 + i].body["tools"].to_string();
    assert!(!tools(0).contains("\"calculator\"") && tools(1).contains("\"calculator\""));
}

#[tokio::test]
async fn pause_and_stop() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let control = Arc::new(Control::new(0, 0, i64::MAX));
    control.pause(true);
    let (desk, c) = (lab.desk.clone(), control.clone());
    let b = brief(&lab, Scope { cancel: control.cancel.clone(), ..Default::default() }, "Hi");
    let work = tokio::spawn(async move { Agent { desk: &desk, control: &c, diary: &Notes::default() }.work(b).await });
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    assert_eq!(lab.mock("open").calls_to("alpha"), 0);
    lab.mock("open").will("alpha", [Reply::Hang("Hello, this is ".into())]);
    control.pause(false);
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    control.cancel.cancel();
    // What was already written stays.
    let report = work.await.unwrap().unwrap();
    assert_eq!(report.text.trim(), "Hello, this is");
    assert_eq!(report.cut.unwrap().kind, ErrorKind::Cancelled);
}

#[tokio::test]
async fn a_request_that_is_too_long_is_sent_again_with_less() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let too_long = || {
        Reply::error(
            400,
            "This model's maximum context length is 8192 tokens. Please reduce the length of the messages.",
        )
    };
    lab.mock("open").will("alpha", [too_long(), Reply::Text("Now it fits.".into())]);
    let mut b = brief(&lab, Scope::default(), "The question");
    b.offers.clear();
    b.before = vec![Message::user("old ".repeat(3_000)), Message::assistant("older answer")];
    let report = work(&lab, b).await.report;
    let text = report.map(|r| r.text).map_err(|e| (e.kind, e.message));
    assert_eq!(text, Ok("Now it fits.".into()));
    assert!(!lab.mock("open").seen().last().unwrap().body.to_string().contains("old old"));
}
