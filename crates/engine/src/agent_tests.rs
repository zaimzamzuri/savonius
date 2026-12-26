use super::*;
use crate::skills::{Book, Input, USE};
use crate::testkit::{DAILY, Lab, listed};
use domain::task::TaskKind;
use mock::Reply;
use serde_json::json;
use std::sync::Mutex;

#[derive(Default)]
struct Notes(Mutex<Vec<Message>>, Mutex<Folded>);

impl Diary for Notes {
    fn note(&self, message: &Message, _: Option<&Answer>) -> store::Result<()> {
        self.0.lock().unwrap().push(message.clone());
        Ok(())
    }
    fn fold(&self, folded: &Folded) -> store::Result<()> {
        self.1.lock().unwrap().clone_from(folded);
        Ok(())
    }
}

fn brief(lab: &Lab, scope: Scope, text: &str) -> Brief {
    Brief {
        system: "You help.".into(),
        before: vec![],
        whole: None,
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
        folded: Folded::default(),
    }
}

fn tool(name: &str, args: Value) -> Reply {
    Reply::Tools(vec![(name.into(), args.to_string())])
}

struct Outcome {
    report: Result<Report, ProviderError>,
    notes: Vec<Message>,
    folded: Folded,
}

async fn work(lab: &Lab, brief: Brief) -> Outcome {
    work_with(lab, brief, &Arc::new(Control::new(0, 0, i64::MAX))).await
}

async fn work_with(lab: &Lab, brief: Brief, control: &Arc<Control>) -> Outcome {
    let notes = Notes::default();
    let report = Agent { desk: &lab.desk, control, diary: &notes }.work(brief).await;
    Outcome { report, notes: notes.0.into_inner().unwrap(), folded: notes.1.into_inner().unwrap() }
}

/// Every message of a request, as text.
fn said(body: &Value) -> String {
    body["messages"].as_array().unwrap().iter().map(|m| m["content"].to_string()).collect::<Vec<_>>().join("\n")
}
/// Also those that were written down in plain words.
fn results_in(body: &Value) -> usize {
    let messages = body["messages"].as_array().unwrap();
    messages.iter().filter(|m| m["role"] == "tool").count() + said(body).matches(" returned:]").count()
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
    let sum = ToolCall {
        id: "c0".into(),
        name: "calculator".into(),
        arguments: json!({ "expression": "6 * 7" }).to_string(),
    };
    let summed = lab.toolbox.call(&sum, &scope).await;
    std::fs::write(lab.folder.join("project/one.txt"), "changed by the user since\n").unwrap();
    let mut b = brief(&lab, scope, "Write two files");
    let mut asked = Message::assistant("");
    asked.tool_calls = vec![sum, call("c1", "one.txt"), call("c2", "two.txt")];
    b.turn.push(asked);
    lab.mock("open").will("alpha", [Reply::Text("Both are there.".into())]);
    let out = work(&lab, b).await;
    assert_eq!((out.report.unwrap().text.as_str(), out.notes.len()), ("Both are there.", 4));
    assert!(out.notes[0].text().contains("42") && summed.kept_as.is_some());
    assert_eq!(out.notes[0].kept_as, summed.kept_as, "it can still be read again");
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

/// A project with files of about 600 tokens each, and a model that reads them one after the other.
async fn long_work(context: u32, files: usize) -> (Lab, Scope) {
    let mut lab = Lab::empty();
    lab.add("open", "", "", vec![listed("alpha", context, "tools")]).await;
    let texts: Vec<(String, String)> =
        (0..files).map(|i| (format!("f{i}.txt"), format!("This is file {i}. {}", "word ".repeat(600)))).collect();
    let texts: Vec<(&str, &str)> = texts.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let mut scope = lab.project(&texts, "READ_ONLY");
    lab.db
        .write(|tx| Ok(tx.execute("INSERT INTO runs(id, mode, status, objective, created_at, updated_at) VALUES ('r', 'smart', 'RUNNING', '-', 0, 0)", [])?))
        .unwrap();
    scope.run_id = Some("r".into());
    (lab, scope)
}

/// Which file comes next, by the newest one that was read.
fn next_file(body: &Value, files: usize) -> Reply {
    let calls = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .flat_map(|m| m["tool_calls"].as_array().cloned().unwrap_or_default());
    let newest = calls
        .filter_map(|c| {
            c["function"]["arguments"].as_str()?.split_once("\"f")?.1.split('.').next()?.parse::<usize>().ok()
        })
        .next();
    match newest.map_or(0, |n| n + 1) {
        n if n < files => tool("read_file", json!({ "path": format!("f{n}.txt") })),
        _ => Reply::Text("I have read them all.".into()),
    }
}

#[tokio::test]
async fn the_instructions_of_a_skill_hold_until_long_work_is_done() {
    const FILES: usize = 40;
    const LONG: &str = "Use flour first.";
    let (lab, mut scope) = long_work(14_000, FILES).await;
    let words = "word ".repeat(2_600);
    for (name, text) in [("tea", "Boil the water first.".to_string()), ("cake", format!("{LONG} {words}"))] {
        let [name, about, text] = [name, "For this", &text].map(|t| Some(t.to_string()));
        lab.skills.save(None, &Input { name, about, text, by_hand: None }).unwrap();
    }
    scope.helpers.push(Arc::new(Book::of(&lab.desk, scope.project.as_deref(), None, false).unwrap()));
    lab.mock("open").thinks(|b| {
        Some(match said(b) {
            _ if b["tools"].is_null() => Reply::Text("Only words.".into()),
            text if !text.contains("the skill \\\"tea\\\"") => tool(USE, json!({ "name": "tea" })),
            text if !text.contains("the skill \\\"cake\\\"") && !text.contains("the skill cake") => {
                tool(USE, json!({ "name": "cake" }))
            }
            _ => next_file(b, FILES),
        })
    });
    let mut b = brief(&lab, scope, "Read all the files");
    b.limits = Limits { model_calls: 100, tool_calls: 100, minutes: 5 };
    let out = work(&lab, b).await;
    let report = out.report.unwrap();
    assert_eq!((report.text.as_str(), report.tool_calls), ("I have read them all.", FILES as u32 + 2));
    let steps: Vec<Value> =
        lab.mock("open").seen().into_iter().filter(|s| !s.body["tools"].is_null()).map(|s| s.body).collect();
    let times = |b: &Value, words: &str| said(b).matches(words).count();
    assert!(steps[2..].iter().all(|b| times(b, "Boil the water first.") == 1), "it stands there in every step");
    let last = steps.last().unwrap();
    assert!(results_in(last) < 25 && out.folded.upto > 10, "the first steps are gone");
    // There is no room for the long one beside the work. So a word stands there how to get it again.
    assert_eq!(
        (times(last, LONG), times(last, "The instructions of the skill cake do not stand here any more.")),
        (0, 1)
    );
}

#[tokio::test]
async fn work_that_gets_longer_than_the_model_can_hold_goes_on_with_a_card() {
    const FILES: usize = 40;
    let (lab, scope) = long_work(14_000, FILES).await;
    lab.mock("open").thinks(|b| {
        Some(if b["tools"].is_null() {
            Reply::Text("Every file has only words in it.".into())
        } else {
            next_file(b, FILES)
        })
    });
    let mut b = brief(&lab, scope, "Read all the files");
    b.limits = Limits { model_calls: 100, tool_calls: 100, minutes: 5 };
    let out = work(&lab, b).await;
    let report = out.report.unwrap();
    assert_eq!((report.text.as_str(), report.tool_calls, report.limited), ("I have read them all.", 40, None));
    let seen: Vec<Value> =
        lab.mock("open").seen().into_iter().filter(|s| s.path.contains("chat")).map(|s| s.body).collect();
    let steps: Vec<&Value> = seen.iter().filter(|b| !b["tools"].is_null()).collect();
    assert_eq!(steps.len(), FILES + 1, "every file was asked for once");
    // The first steps are gone, but not what they were.
    let last = said(steps.last().unwrap());
    let head = last.lines().take(2).collect::<Vec<_>>().join("\n");
    for part in ["Read all the files", "Read f0.txt", "Every file has only words"] {
        assert!(head.contains(part), "{part} is not in {head}");
    }
    assert!(results_in(steps.last().unwrap()) < 25 && last.contains("This is file 39."));
    // The card stands in the question, so what a request begins with stays the same from step to step.
    let first = |b: &Value| b["messages"][1]["content"].as_str().unwrap().to_string();
    let changes = steps.windows(2).filter(|w| first(w[0]) != first(w[1])).count();
    assert!((1..=9).contains(&changes), "{changes}");
    let notes = seen.len() - steps.len();
    assert_eq!(notes, changes, "each time once");
    assert!(out.folded.upto > 10 && out.folded.found == "Every file has only words in it.");

    // The app was closed here: with what was written down the work goes on from the same place.
    let (lab, scope) = long_work(14_000, FILES).await;
    lab.mock("open").thinks(|b| Some(next_file(b, FILES)));
    let mut b = brief(&lab, scope, "Read all the files");
    b.turn.extend(out.notes[..out.notes.len() - 1].iter().cloned());
    b.folded = out.folded.clone();
    let report = work(&lab, b).await.report.unwrap();
    assert_eq!((report.text.as_str(), report.tool_calls), ("I have read them all.", 0));
    let again = lab.mock("open").seen().last().unwrap().body.clone();
    assert_eq!((first(&again), results_in(&again)), (first(steps.last().unwrap()), results_in(steps.last().unwrap())));
}

/// A project with these files, and a model that asks for all of them at once, and then for the ones it has not seen whole.
async fn asks_for_all(files: &[(String, String)]) -> (Lab, Scope, Arc<Mutex<Vec<String>>>) {
    let (lab, scope) = long_work(14_000, 0).await;
    files.iter().for_each(|(name, text)| std::fs::write(lab.folder.join("project").join(name), text).unwrap());
    let all: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
    let whole: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = whole.clone();
    lab.mock("open").thinks(move |body| {
        if body["tools"].is_null() {
            return Some(Reply::Text("Noted.".into()));
        }
        let mut seen = seen.lock().unwrap();
        for m in body["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool") {
            let text = m["content"].as_str().unwrap();
            let whole = |name: &str| text.contains(&format!("Start {name}.")) && text.contains(&format!("End {name}."));
            for name in all.iter().filter(|n| whole(n) && !text.contains("left out here")) {
                if !seen.contains(name) {
                    seen.push(name.clone());
                }
            }
        }
        let open: Vec<&String> = all.iter().filter(|name| !seen.contains(name)).collect();
        let read = |name: &&String| ("read_file".to_string(), json!({ "path": name }).to_string());
        Some(if open.is_empty() { Reply::Text("Read.".into()) } else { Reply::Tools(open.iter().map(read).collect()) })
    });
    (lab, scope, whole)
}

#[tokio::test]
async fn when_a_step_brings_too_much_the_first_results_come_whole_and_the_others_wait() {
    let file =
        |i: usize| (format!("big{i}.txt"), format!("Start big{i}.txt. {}End big{i}.txt.", "word ".repeat(3_500)));
    let all: Vec<(String, String)> = (0..8).map(file).collect();
    let (lab, scope, whole) = asks_for_all(&all).await;
    let report = work(&lab, brief(&lab, scope, "Read the big ones")).await.report.unwrap();
    // Asking again for what was not shown is neither going in circles nor a reason to come to an end.
    assert_eq!((report.text.as_str(), report.limited.as_deref()), ("Read.", None));
    assert!(report.tool_calls > 20, "{}", report.tool_calls);
    let names: Vec<String> = all.into_iter().map(|f| f.0).collect();
    assert_eq!(*whole.lock().unwrap(), names, "each of them once, and in this order");
    let seen = lab.mock("open").seen();
    let (steps, notes): (Vec<_>, Vec<_>) =
        seen.iter().filter(|s| s.path.contains("chat")).partition(|s| !s.body["tools"].is_null());
    for text in steps.iter().map(|s| said(&s.body)) {
        assert!(!text.contains("left out here"), "nobody gets scraps");
        assert!(!text.contains("Asked for, but not shown"), "the newest step asked for all of them again");
    }
    // Whoever only hears of a file without seeing it writes down that there is nothing in it.
    assert!(!notes.is_empty());
    for text in notes.iter().map(|n| said(&n.body)) {
        let unseen = names.iter().filter(|n| text.contains(n.as_str()) && !text.contains(&format!("Start {n}")));
        assert_eq!(unseen.count(), 0, "{}", text.replace("word ", ""));
        assert!(!text.contains("Not shown yet"));
    }
}

/// The whole job by what was done so far: two files are read, one is written, one is read again.
#[tokio::test]
async fn notes_are_made_from_whole_results_and_for_the_job() {
    every_number_is_noted_once(14_000, false).await;
    // Here it gets tight long before the memory is full.
    every_number_is_noted_once(40_000, false).await;
}

#[tokio::test]
async fn what_a_model_copies_from_the_notes_before_does_not_stand_there_twice() {
    every_number_is_noted_once(14_000, true).await;
}

/// `copies`: the model writes the notes from before down again each time, although it should not.
async fn every_number_is_noted_once(context: u32, copies: bool) {
    const FILES: usize = 24;
    let (lab, scope) = long_work(context, 0).await;
    let number = |i: usize| format!("The number of file {i} is {}.", 100 + i * 7);
    for i in 0..FILES {
        let words = "word ".repeat(500);
        let text = format!("This is file {i}. {words}{} {words}", number(i));
        std::fs::write(lab.folder.join("project").join(format!("f{i}.txt")), text).unwrap();
    }
    lab.mock("open").thinks(move |body| {
        let text = said(body);
        let steps = text.split_once("The steps after them:").filter(|_| !copies).map_or(text.as_str(), |(_, new)| new);
        let there: Vec<String> = (0..FILES).map(number).filter(|n| steps.contains(n)).collect();
        Some(if body["tools"].is_null() { Reply::Text(there.join("\n")) } else { next_file(body, FILES) })
    });
    let mut b = brief(&lab, scope, "Which number does each file have?");
    b.limits = Limits { model_calls: 100, tool_calls: 100, minutes: 5 };
    work(&lab, b).await.report.unwrap();
    let seen = lab.mock("open").seen();
    let (steps, notes): (Vec<_>, Vec<_>) =
        seen.iter().filter(|s| s.path.contains("chat")).partition(|s| !s.body["tools"].is_null());
    // Each number stands in the middle of its file, and every one of them is still there at the end, once.
    let last = said(&steps.last().unwrap().body);
    let gone: Vec<String> = (0..FILES).map(number).filter(|n| last.matches(n.as_str()).count() != 1).collect();
    assert!(gone.is_empty() && notes.len() > 1, "{gone:?}, {} notes", notes.len());
    assert!(notes.iter().all(|n| said(&n.body).contains("Which number does each file have?")));
    assert!(steps.iter().all(|s| !said(&s.body).contains("only a part")), "nothing is cut without a word about it");
}

#[tokio::test]
async fn long_notes_are_made_shorter_now_and_then() {
    let found = long_notes(Reply::Text("All of it in short.".into())).await;
    assert!(found.starts_with("All of it in short."), "{found}");
}

#[tokio::test]
async fn long_notes_do_not_grow_for_ever_when_nobody_makes_them_shorter() {
    let found = long_notes(Reply::error(400, "No.")).await;
    assert!(found.contains("number 0:") && found.contains("left out here"), "{found}");
    assert!(estimate_text(&found) < 4_000, "{}", estimate_text(&found));
}

/// Only when all of the notes together are too long is a model asked to write them anew. What is there at the end of a job
/// with many of them, when it says this.
async fn long_notes(says: Reply) -> String {
    const FILES: usize = 40;
    let (lab, scope) = long_work(14_000, FILES).await;
    let count = AtomicU32::new(0);
    lab.mock("open").thinks(move |b| {
        let text = said(b);
        Some(match b["tools"].is_null() {
            false => next_file(b, FILES),
            true if text.contains("too long") => says.clone(),
            true => {
                let n = count.fetch_add(1, Ordering::Relaxed);
                Reply::Text(format!("- A long line, number {n}: {}", "note ".repeat(300)))
            }
        })
    });
    let mut b = brief(&lab, scope, "Read all the files");
    b.limits = Limits { model_calls: 100, tool_calls: 100, minutes: 5 };
    let out = work(&lab, b).await;
    assert_eq!(out.report.unwrap().text, "I have read them all.");
    let seen = lab.mock("open").seen();
    let shorter: Vec<String> = seen.iter().map(|s| said(&s.body)).filter(|t| t.contains("too long")).collect();
    let notes = seen.iter().filter(|s| s.path.contains("chat") && s.body["tools"].is_null()).count();
    assert!(!shorter.is_empty() && shorter.len() < notes / 2, "{} of {notes}", shorter.len());
    assert!(shorter.iter().all(|t| t.contains("Read all the files") && t.contains("A long line")));
    out.folded.found
}

#[tokio::test]
async fn after_a_long_conversation_steps_are_not_put_away_one_by_one() {
    const FILES: usize = 30;
    let (lab, scope) = long_work(40_000, FILES).await;
    lab.mock("open")
        .thinks(|b| Some(if b["tools"].is_null() { Reply::Text("Only words.".into()) } else { next_file(b, FILES) }));
    let mut b = brief(&lab, scope, "Read all the files");
    b.limits = Limits { model_calls: 100, tool_calls: 100, minutes: 5 };
    b.before = (0..10)
        .flat_map(|i| [Message::user(format!("Question {i}")), Message::assistant("long ".repeat(1_500))])
        .collect();
    let out = work(&lab, b).await;
    assert_eq!(out.report.unwrap().text, "I have read them all.");
    let seen = lab.mock("open").seen();
    let notes = seen.iter().filter(|s| s.path.contains("chat") && s.body["tools"].is_null()).count();
    assert!((2..=8).contains(&notes), "{notes} times for {FILES} steps");
    let last = said(&seen.last().unwrap().body);
    assert!(last.contains("Question 9") && last.contains("This is file 29.") && last.contains("Only words."));
}

/// Nobody has an allowance left for the small work: then the steps stay as long as there is room, only shorter.
#[tokio::test]
async fn without_notes_the_steps_stay_as_long_as_they_can() {
    const FILES: usize = 26;
    let (lab, scope) = long_work(40_000, FILES).await;
    lab.mock("open")
        .thinks(|b| Some(if b["tools"].is_null() { Reply::error(400, "Not today.") } else { next_file(b, FILES) }));
    let mut b = brief(&lab, scope, "Read all the files");
    b.limits = Limits { model_calls: 100, tool_calls: 100, minutes: 5 };
    let out = work(&lab, b).await;
    assert_eq!(out.report.unwrap().text, "I have read them all.");
    assert_eq!(out.folded, Folded::default(), "nothing was put away");
    let seen = lab.mock("open").seen();
    let last = &seen.last().unwrap().body;
    assert_eq!((results_in(last), said(last).contains("This is file 0.")), (FILES, true));
    let whole = last["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "tool" && !m["content"].to_string().contains("only a part"))
        .count();
    assert!((2..FILES).contains(&whole), "{whole} of them are whole");
    let asked = seen.iter().filter(|s| s.path.contains("chat") && s.body["tools"].is_null()).count();
    assert!((1..=2).contains(&asked), "asked {asked} times in vain");
}

fn job_step(body: &Value) -> Reply {
    match results_in(body) {
        0 => tool("read_file", json!({ "path": "a.txt" })),
        1 => tool("read_file", json!({ "path": "b.txt" })),
        2 => tool("write_file", json!({ "path": "c.txt", "content": "one two\n" })),
        3 => tool("read_file", json!({ "path": "c.txt" })),
        _ => Reply::Text("It says one two.".into()),
    }
}

/// What a tool was used for, and how often.
fn ledger(lab: &Lab) -> Vec<(String, u32)> {
    lab.db
        .read(|c| {
            let mut s = c.prepare("SELECT tool || ' ' || json_extract(arguments_json, '$.path'), count(*) FROM tool_executions WHERE status = 'SUCCEEDED' GROUP BY 1 ORDER BY min(id)")?;
            Ok(s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
        })
        .unwrap()
}

#[tokio::test]
async fn another_model_can_take_over_at_every_point() {
    let faults: [(&str, fn() -> Reply); 6] = [
        ("an outage", || Reply::error(500, "boom")),
        ("no allowance", || Reply::limited("Rate limit exceeded: free requests per day", 7_200)),
        ("a refusal", || Reply::error(400, "I do not like this")),
        ("a model that is gone", || Reply::error(404, "model not found")),
        ("words that break off", || Reply::Cut("I am going to ".into())),
        ("a call that breaks off", || {
            Reply::CutCall("Let me see. ".into(), "write_file".into(), r#"{"path": "c.txt", "content": "half"}"#.into())
        }),
    ];
    let whole = [("read_file a.txt", 1), ("read_file b.txt", 1), ("write_file c.txt", 1), ("read_file c.txt", 1)]
        .map(|(t, n)| (t.to_string(), n));
    for (what, fault) in faults {
        for point in 0..5 {
            let lab = Lab::with(&[("open", "alpha"), ("other", "beta")]).await;
            let scope = lab.project(&[("a.txt", "one\n"), ("b.txt", "two\n")], "WORKSPACE_WRITE");
            let fault = Mutex::new(Some(fault()));
            lab.mock("open").thinks(move |b| {
                let due = results_in(b) == point;
                Some(due.then(|| fault.lock().unwrap().take()).flatten().unwrap_or_else(|| job_step(b)))
            });
            lab.mock("other").thinks(|b| Some(job_step(b)));
            let mut b = brief(&lab, scope, "Join a.txt and b.txt in c.txt");
            b.job.prefer = vec!["open".into()];
            let out = work(&lab, b).await;
            let report = out.report.unwrap_or_else(|e| panic!("{what} at {point}: {e:?}"));
            assert!(report.text.ends_with("It says one two."), "{what} at {point}: {}", report.text);
            assert_eq!((report.limited, report.cut.is_none()), (None, true), "{what} at {point}");
            assert_eq!(ledger(&lab), whole, "{what} at {point}: everything is done, and nothing twice");
            assert_eq!(lab.file("c.txt"), "one two\n");
            // Whoever takes over in the middle is told how far everything is. The other one never needs that.
            match lab.mock("other").seen().into_iter().find(|s| s.path.contains("chat")).map(|s| said(&s.body)) {
                Some(first) => assert_eq!(first.contains("Another model"), point > 0, "{what} at {point}: {first}"),
                // It could have been about the steps, and they can be written down in another way.
                None => assert!(what == "a refusal" && point > 0, "{what} at {point}"),
            }
            // Words can be carried on by another model. A call that broke off is made anew, or it might never be made.
            let go_on = lab.words().texts.fill("go_on", &[]);
            let carried = lab.mock("other").seen().iter().any(|s| said(&s.body).contains(&go_on));
            assert_eq!(carried, what == "words that break off", "{what} at {point}");
            let own = |s: &mock::Seen| s.path.contains("chat") && results_in(&s.body) <= point;
            let told =
                lab.mock("open").seen().iter().filter(|s| own(s)).any(|s| said(&s.body).contains("Another model"));
            assert!(!told, "{what} at {point}: nobody is told about their own work");
        }
    }
}

#[tokio::test]
async fn a_model_with_less_room_goes_on_when_the_big_one_fails() {
    goes_on_with_less_room(|| Reply::error(503, "down"), 0).await;
    // Whoever may wait for hours does not have to: the small one is there now.
    let ten_minutes = || Reply::limited("Too many requests, slow down", 600);
    let work = goes_on_with_less_room(ten_minutes, 10_800_000);
    tokio::time::timeout(Duration::from_secs(20), work).await.expect("it waits for the big one");
}

async fn goes_on_with_less_room(fault: fn() -> Reply, wait: i64) {
    let mut lab = Lab::empty();
    lab.add("open", DAILY, "", vec![listed("alpha", 128_000, "tools")]).await;
    lab.add("small", DAILY, "", vec![listed("beta", 20_000, "tools")]).await;
    let files: Vec<(String, String)> =
        (0..12).map(|i| (format!("f{i}.txt"), format!("This is file {i}. {}", "word ".repeat(2_500)))).collect();
    let texts: Vec<(&str, &str)> = files.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let scope = lab.project(&texts, "READ_ONLY");
    lab.mock("open").thinks(move |b| Some(if results_in(b) == 9 { fault() } else { next_file(b, 12) }));
    lab.mock("small")
        .thinks(|b| Some(if b["tools"].is_null() { Reply::Text("Words.".into()) } else { next_file(b, 12) }));
    let mut b = brief(&lab, scope, "Read all the files");
    b.job.prefer = vec!["open".into()];
    b.limits = Limits { model_calls: 40, tool_calls: 40, minutes: 5 };
    b.wait = wait;
    let out = work(&lab, b).await;
    let report = out.report.unwrap();
    assert_eq!(
        (report.text.as_str(), report.tool_calls, report.route.as_str()),
        ("I have read them all.", 12, "beta at small")
    );
}

#[tokio::test]
async fn the_model_the_user_picks_takes_over_at_the_next_step() {
    for point in 0..5 {
        let lab = Lab::with(&[("open", "alpha"), ("other", "beta"), ("third", "gamma")]).await;
        let scope = lab.project(&[("a.txt", "one\n"), ("b.txt", "two\n")], "WORKSPACE_WRITE");
        let control = Arc::new(Control::new(0, 0, i64::MAX));
        let (wish, route) = (control.clone(), lab.route_id("other", "beta"));
        for m in ["open", "other", "third"] {
            let (wish, route) = (wish.clone(), route.clone());
            lab.mock(m).thinks(move |b| {
                if results_in(b) == point && wish.chosen().is_none() {
                    wish.change_model(Some(route.clone()));
                }
                Some(job_step(b))
            });
        }
        let mut b = brief(&lab, scope, "Join a.txt and b.txt in c.txt");
        b.job.pinned = Some(lab.route_id("open", "alpha"));
        let out = work_with(&lab, b, &control).await;
        let report = out.report.unwrap();
        assert_eq!((report.text.as_str(), ledger(&lab).len()), ("It says one two.", 4), "{point}");
        // The answer that was being written is the last one of the old model.
        let asked = |m: &str| lab.mock(m).seen().iter().filter(|s| s.path.contains("chat")).count();
        assert_eq!((asked("open"), asked("other"), asked("third")), (point + 1, 4 - point, 0));
        let needs = control.needs().unwrap();
        assert!(needs.tools && !needs.pictures && needs.least > 1_000, "{needs:?}");
    }
}

#[tokio::test]
async fn a_new_choice_ends_a_long_wait() {
    let lab = Lab::with(&[("open", "alpha"), ("other", "beta")]).await;
    lab.mock("open").will("alpha", [Reply::limited("Too many requests, slow down", 600)]);
    lab.mock("other").will("beta", [Reply::Text("Here I am.".into())]);
    let control = Arc::new(Control::new(0, 0, i64::MAX));
    let mut b = brief(&lab, Scope::default(), "Hello");
    b.job.pinned = Some(lab.route_id("open", "alpha"));
    b.wait = 10_800_000;
    let (wish, route) = (control.clone(), lab.route_id("other", "beta"));
    let mut watch = lab.hub.watch(None);
    tokio::spawn(async move {
        while let Ok(i) = watch.next.recv().await {
            if matches!(i.envelope.event, RunEvent::Waiting { .. }) {
                wish.change_model(Some(route));
                return;
            }
        }
    });
    let out = tokio::time::timeout(Duration::from_secs(10), work_with(&lab, b, &control)).await.expect("it waits on");
    assert_eq!(out.report.unwrap().text, "Here I am.");
}

/// The plan of a job with three files. Steps by one letter each: "x" done, ">" being done, "." still to do.
fn plan(steps: &str) -> Reply {
    let state = |c: char| ["done", "doing", "todo"][usize::from(c != 'x') + usize::from(c == '.')];
    let steps: Vec<Value> = steps
        .chars()
        .zip(["Write a.txt", "Write b.txt", "Write c.txt"])
        .map(|(c, text)| json!({ "text": text, "state": state(c) }))
        .collect();
    tool("update_plan", json!({ "steps": steps }))
}

/// A model that plays its part word for word, with the tools of the app.
async fn planned(replies: impl IntoIterator<Item = Reply>) -> (Lab, Scope) {
    let mut lab = Lab::empty();
    lab.add("open", DAILY, "", vec![listed("alpha", 128_000, "tools")]).await;
    let mut scope = lab.project(&[], "WORKSPACE_WRITE");
    scope.helpers.push(Arc::new(Planner));
    lab.mock("open").will("alpha", replies);
    (lab, scope)
}

/// Keeps a plan, as the app's own tool does.
struct Planner;

impl crate::toolbox::Helper for Planner {
    fn offers(&self, _: &Scope) -> Vec<Offer> {
        crate::helpers::known(&Default::default()).into_iter().filter(|o| o.name == "update_plan").collect()
    }
    fn plan(&self, _: &str, _: &Value, _: &Scope) -> tools::Result<tools::Plan> {
        Ok(tools::Plan::new(tools::Access::Free, "The plan"))
    }
    fn run<'a>(&'a self, _: &'a str, _: &'a Value, _: &'a tools::Plan, _: &'a Scope) -> crate::toolbox::Work<'a> {
        Box::pin(async { Ok(tools::Output::new("", "Noted.")) })
    }
}

const ASKED: &str = "these steps of your plan are still open:";

#[tokio::test]
async fn a_model_that_stops_halfway_is_asked_to_go_on() {
    let write = |name: &str| tool("write_file", json!({ "path": name, "content": "words\n" }));
    let (lab, scope) = planned([
        plan(">.."),
        write("a.txt"),
        plan("x.."),
        Reply::Text("a.txt is there. Next I write b.txt.".into()),
        write("b.txt"),
        write("c.txt"),
        plan("xxx"),
        Reply::Text("All three are there.".into()),
    ])
    .await;
    let mut told = lab.hub.watch(None);
    let out = work(&lab, brief(&lab, Scope { run_id: Some("r".into()), ..scope }, "Write three files")).await;
    let report = out.report.unwrap();
    assert_eq!((report.text.as_str(), report.model_calls, report.limited), ("All three are there.", 8, None));
    assert_eq!(lab.file("c.txt"), "words\n");
    let seen: Vec<Value> = lab.mock("open").seen().into_iter().map(|s| s.body).collect();
    let messages = |i: usize| seen[i]["messages"].as_array().unwrap().clone();
    let asked = messages(4).last().unwrap().clone();
    let words = asked["content"].as_str().unwrap();
    assert!(
        asked["role"] == "user" && words.contains(ASKED) && words.contains("- Write b.txt\n- Write c.txt"),
        "{words}"
    );
    assert!(!words.contains("- Write a.txt"));
    // It stays where it was asked, so each request begins with the one before it.
    for i in 1..seen.len() {
        assert_eq!(messages(i)[..messages(i - 1).len()], messages(i - 1)[..], "{i}");
    }
    // In the conversation it would be a word of the user.
    assert!(out.notes.iter().all(|m| m.role != Role::User && !m.text().contains(ASKED)));
    let mut says_so = false;
    while let Ok(item) = told.next.try_recv() {
        says_so |= matches!(&item.envelope.event, RunEvent::Loading { reason } if reason.contains("asked to go on"));
    }
    assert!(says_so, "the user sees why it writes twice");
}

#[tokio::test]
async fn a_model_that_only_forgot_its_plan_does_not_write_the_answer_again() {
    let done = || Reply::Text("All three are there.".into());
    let (lab, scope) = planned([plan("x.."), done(), plan("xxx")]).await;
    let out = work(&lab, brief(&lab, scope, "Write three files")).await;
    let report = out.report.unwrap();
    assert_eq!((report.text.as_str(), report.model_calls, report.limited), ("All three are there.", 3, None));

    // Whoever does not want to go on is not asked twice.
    let (lab, scope) = planned([plan("x.."), done(), Reply::Text("The others are not needed.".into())]).await;
    let report = work(&lab, brief(&lab, scope, "Write three files")).await.report.unwrap();
    assert_eq!((report.text.as_str(), report.model_calls), ("The others are not needed.", 3));

    // The user may not want it at all.
    let (lab, scope) = planned([plan("x.."), done()]).await;
    lab.settings.change(|s| s.agents.keep_going = false).unwrap();
    assert_eq!(work(&lab, brief(&lab, scope, "Write three files")).await.report.unwrap().model_calls, 2);
}

#[tokio::test]
async fn an_answer_stays_when_the_rest_of_the_plan_cannot_be_done() {
    let first = || Reply::Text("a.txt is there.".into());
    // There is no room for another request.
    let (lab, scope) = planned([plan("x.."), first()]).await;
    let mut b = brief(&lab, scope, "Write three files");
    // The step that is done does not count.
    b.limits.model_calls = 2;
    let report = work(&lab, b).await.report.unwrap();
    assert_eq!((report.text.as_str(), report.model_calls), ("a.txt is there.", 2));
    assert!(report.limited.unwrap().contains("model calls"));

    // Something is wrong for which no waiting helps.
    let broken = (0..6).map(|_| Reply::error(400, "I do not understand this."));
    let (lab, scope) = planned([plan("x.."), first()].into_iter().chain(broken)).await;
    let report = work(&lab, brief(&lab, scope, "Write three files")).await.report.unwrap();
    assert!(report.text == "a.txt is there." && report.cut.is_some(), "{report:?}");
}

#[test]
fn a_call_that_was_written_as_text() {
    let tools = ["read_file", "remember"].map(String::from);
    for call in [
        "<tool_call>\n<function=read_file>\n<parameter=path>",
        r#"<tool_call>\n{"name": "read_file", "arguments": {}}"#,
        r#"[{"tool_name":"read_file", "parameters": {}}]"#,
        r#"<|tools_prefix|>[{"read_file": {}}]"#,
        "<tool_call>read_file<arg_key>path</arg_key>",
        "<|tool_call>call:read_file{path:<|",
        "[TOOL_CALLS]read_file[ARGS]{}",
        r#"<invoke name="read_file">"#,
        "<|tool_call_start|>[read_file(path='a.txt')]<|tool_call_end|>",
        "to=functions.read_file<|channel|>commentary json",
        "<｜tool▁call▁begin｜>read_file<｜tool▁sep｜>",
    ] {
        assert!(calls_in_words(&format!("I look into it.\n{call}"), &tools), "{call}");
    }
    for note in [
        "Tools that were used: read_file, search_in_files.",
        "`read_file` said that a.txt is not there, and \"read_file\" does not read folders.",
        "main.rs:12 calls read_files().\nremember: the price is in tea.md",
        "colour=remembered",
        "",
    ] {
        assert!(!calls_in_words(note, &tools), "{note}");
    }
}
