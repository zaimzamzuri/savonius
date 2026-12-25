use super::*;
use crate::approvals::Verdict;
use crate::runs::{Ask, Runs, Wish};
use crate::testkit::{Lab, asked, ended, question, results, use_tool, yes};
use crate::toolbox::{Done, Scope};
use domain::chat::{Role, ToolCall};
use domain::task::RunStatus;
use mock::Reply;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Files = BTreeMap<String, String>;

/// Every file under a folder with its content.
fn files(folder: &Path) -> Files {
    let mut out = Files::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(at) = open.pop() {
        for entry in std::fs::read_dir(at).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                open.push(path);
            } else {
                let name = path.strip_prefix(folder).unwrap().to_string_lossy().replace('\\', "/");
                out.insert(name, std::fs::read_to_string(path).unwrap());
            }
        }
    }
    out
}

/// Does what its arguments say: "+a.txt=text" writes a file, "-a.txt" deletes one, "?a.txt" waits for one, "!" fails.
const PROGRAM: &str = r#"
const fs = require("fs");
for (const what of process.argv.slice(2)) {
  const rest = what.slice(1);
  if (what[0] === "+") fs.writeFileSync(rest.split("=")[0], rest.split("=")[1]);
  if (what[0] === "-") fs.unlinkSync(rest);
  if (what[0] === "?") for (let n = 0; n < 2000 && !fs.existsSync(rest); n++) Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 10);
  if (what === "!") process.exit(1);
}
"#;

fn program(args: &[&str]) -> Value {
    let mut all = vec!["do.js"];
    all.extend(args);
    json!({ "program": "node", "args": all, "timeout_seconds": 60 })
}

async fn until(what: &str, mut test: impl FnMut() -> bool) {
    for _ in 0..2_000 {
        if test() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("this never happens: {what}");
}

fn call(name: &str, args: Value) -> ToolCall {
    ToolCall { id: new_id("call"), name: name.into(), arguments: args.to_string() }
}

async fn run(lab: &Lab, scope: &Scope, args: Value) -> Done {
    let command = call("run_command", args);
    let (done, ()) = tokio::join!(lab.toolbox.call(&command, scope), async {
        lab.approvals.resolve(&question(lab).await.id, Verdict { yes: true, ..Default::default() }).unwrap();
    });
    done
}

/// What the ledger says a call has changed: (path, whether it was there, whether it is there).
fn changes(lab: &Lab, id: &str) -> Vec<(String, bool, bool)> {
    let text: String = lab
        .db
        .read(|c| Ok(c.query_row("SELECT result_json FROM tool_executions WHERE id = ?1", [id], |r| r.get(0))?))
        .unwrap();
    let changes: Vec<Change> =
        serde_json::from_value(serde_json::from_str::<Value>(&text).unwrap()["changes"].clone()).unwrap_or_default();
    changes.into_iter().map(|c| (c.path, c.before.is_some(), c.after_hash.is_some())).collect()
}

#[tokio::test]
async fn what_a_program_did_to_the_files_can_be_taken_back_and_brought_back() {
    let lab = Lab::empty();
    let scope = lab.project(
        &[("do.js", PROGRAM), ("a.txt", "one"), ("b.txt", "two"), ("made/x.txt", "x"), (".gitignore", "made/\n")],
        "WORKSPACE_WRITE",
    );
    let (root, w) = (lab.folder.join("project"), scope.workspace.clone().unwrap());
    let before = files(&root);
    // A program that fails has done something, too. So has one that was stopped.
    let cases = [
        (program(&["+a.txt=ONE", "-b.txt", "+c.txt=three", "+made/y.txt=y"]), ExecutionStatus::Succeeded),
        (program(&["+a.txt=ONE", "-b.txt", "+c.txt=three", "+made/y.txt=y", "!"]), ExecutionStatus::Succeeded),
        (
            json!({ "program": "node", "args": ["do.js", "+a.txt=ONE", "-b.txt", "+c.txt=three", "+made/y.txt=y", "?never.txt"], "timeout_seconds": 5 }),
            ExecutionStatus::Failed,
        ),
    ];
    for (args, status) in cases {
        let done = run(&lab, &scope, args).await;
        assert_eq!(done.status, status, "{}", done.text);
        let after = files(&root);
        let told = changes(&lab, &done.execution_id);
        let should = [("a.txt", true, true), ("b.txt", true, false), ("c.txt", false, true)];
        assert_eq!(
            told,
            should.map(|(p, a, b)| (p.to_string(), a, b)),
            "what .gitignore leaves out is not the project's"
        );
        assert_eq!(lab.toolbox.undo(&done.execution_id, &w).unwrap(), ["a.txt", "b.txt", "c.txt"]);
        let made = |mut f: Files| {
            f.remove("made/y.txt");
            f
        };
        assert_eq!(made(files(&root)), before);
        assert!(lab.toolbox.undo(&done.execution_id, &w).is_err(), "only once");
        assert_eq!(lab.toolbox.redo(&done.execution_id, &w).unwrap().len(), 3);
        assert_eq!(files(&root), after);
        // Somebody works on one of the files. Then none of them is touched.
        std::fs::write(root.join("c.txt"), "mine").unwrap();
        let now = files(&root);
        assert!(lab.toolbox.undo(&done.execution_id, &w).unwrap_err().to_string().contains("c.txt"));
        assert_eq!(files(&root), now);
        std::fs::write(root.join("c.txt"), "three").unwrap();
        lab.toolbox.undo(&done.execution_id, &w).unwrap();
    }

    // Switched off, nobody knows, and there is no copy of the project any more.
    lab.settings.change(|s| s.tools.watch_files = false).unwrap();
    lab.toolbox.forget_files();
    assert!(!lab.folder.join("mirror").exists());
    let done = run(&lab, &scope, program(&["+a.txt=1"])).await;
    assert!(done.ok() && changes(&lab, &done.execution_id).is_empty());
    assert!(!lab.folder.join("mirror").exists());
}

#[tokio::test]
async fn nobody_is_blamed_for_what_somebody_else_does_at_the_same_time() {
    let lab = Lab::empty();
    let scope = lab.project(&[("do.js", PROGRAM), ("a.txt", "one")], "WORKSPACE_WRITE");
    let root = lab.folder.join("project");
    let before = files(&root);
    // The first one writes, waits for the second one, and writes again.
    let first = run(&lab, &scope, program(&["+1.txt=1", "?go.txt", "+a.txt=two", "+2.txt=2"]));
    let rest = async {
        until("the first one is at work", || root.join("1.txt").exists()).await;
        let write = call("write_file", json!({ "path": "tool.txt", "content": "by a tool" }));
        let tool = lab.toolbox.call(&write, &scope).await;
        let second = run(&lab, &scope, program(&["+3.txt=3", "+go.txt="])).await;
        (tool, second)
    };
    let (first, (tool, second)) = tokio::join!(first, rest);
    let of = |done: &Done| changes(&lab, &done.execution_id).into_iter().map(|c| c.0).collect::<Vec<_>>();
    assert_eq!(of(&tool), ["tool.txt"]);
    let mut both = [of(&first), of(&second)].concat();
    both.sort();
    assert_eq!(both, ["1.txt", "2.txt", "3.txt", "a.txt", "go.txt"], "each of them once, and none is missed");
    let w = scope.workspace.clone().unwrap();
    // Whichever of the two programs was done first may have been told everything.
    for done in [&first, &second, &tool].into_iter().filter(|d| !of(d).is_empty()) {
        lab.toolbox.undo(&done.execution_id, &w).unwrap();
    }
    assert_eq!(files(&root), before);
}

/// A conversation with two questions about a project. Returns also how the files were each time the model was asked.
async fn talk(lab: &Lab, scope: &Scope) -> (Arc<Runs>, String, Vec<Files>) {
    let runs = lab.runs();
    let root = lab.folder.join("project");
    let seen: Arc<Mutex<Vec<Files>>> = Arc::default();
    let (now, folder) = (seen.clone(), root.clone());
    lab.mock("open").thinks(move |b| {
        now.lock().unwrap().push(files(&folder));
        let write = |path: &str, text: &str| use_tool("write_file", json!({ "path": path, "content": text }));
        Some(match (asked(b).contains("second"), results(b)) {
            (false, 0) => write("a.txt", "a2"),
            (false, 1) => use_tool("run_command", program(&["+a.txt=a3", "+b.txt=b2", "-c.txt", "+new.txt=n1"])),
            (false, 2) => use_tool("read_file", json!({ "path": "a.txt" })),
            (false, 3) => use_tool("move_file", json!({ "from": "b.txt", "to": "sub/b.txt" })),
            (false, _) => Reply::Text("The first part is done.".into()),
            (true, 0) => write("new.txt", "n2"),
            (true, 1) => use_tool("delete_file", json!({ "path": "a.txt" })),
            (true, 2) => write("a.txt", "a4"),
            (true, _) => Reply::Text("All is done.".into()),
        })
    });
    let ask = Ask {
        conversation_id: scope.conversation_id.clone(),
        project_id: scope.project.as_ref().map(|p| p.id.clone()),
        text: "Do the first part".into(),
        ..Default::default()
    };
    let desk = lab.desk.clone();
    let says_yes = tokio::spawn(async move {
        loop {
            let q = question(&desk).await;
            yes(&desk, &q, true);
        }
    });
    for text in ["Do the first part", "Do the second part"] {
        let run = ended(&runs, &runs.ask(&Ask { text: text.into(), ..ask.clone() }).unwrap().id).await;
        assert_eq!(run.status, RunStatus::Completed, "{:?}", run.error);
    }
    says_yes.abort();
    let seen = seen.lock().unwrap().clone();
    (runs, scope.conversation_id.clone().unwrap(), seen)
}

const START: [(&str, &str); 5] =
    [("do.js", PROGRAM), ("a.txt", "a1"), ("b.txt", "b1"), ("c.txt", "c1"), ("other.txt", "nobody touches this")];

#[tokio::test]
async fn everything_is_as_it_was_before_any_step() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let scope = lab.project(&START, "WORKSPACE_WRITE");
    let (root, w) = (lab.folder.join("project"), scope.workspace.clone().unwrap());
    let (runs, chat, seen) = talk(&lab, &scope).await;
    let end = files(&root);
    let all = lab.chats.messages(&chat, None, 100).unwrap();
    assert_eq!((all.len(), seen.len()), (18, 9), "two questions, seven steps with a result, two answers");
    let steps = |all: &[Stored]| all.iter().filter(|m| m.message.role == Role::Assistant).count();
    for (i, m) in all.iter().enumerate().filter(|(_, m)| m.message.role != Role::Tool) {
        let at = steps(&all[..i]);
        let back = runs.would_go_back(&chat, m.n).unwrap();
        assert_eq!(files(&root), end, "a look changes nothing");
        assert!(back.files.iter().all(|f| !f.others && !f.lost), "{at}: {back:?}");
        assert_eq!(back.messages, all.len() - i);
        let ran = back.stays.iter().map(|s| (s.what.contains("do.js"), s.unseen)).collect::<Vec<_>>();
        assert_eq!(ran, if at < 2 { vec![(true, false)] } else { vec![] }, "what a program did elsewhere stays");
        let went = runs.go_back(&chat, m.n, &Wish { files: true, ..Default::default() }).unwrap();
        assert_eq!(files(&root), seen[at], "before step {at}");
        assert_eq!(went.execution.is_some(), seen[at] != end);
        // The files are there already, so there is nothing more to do.
        assert_eq!(runs.would_go_back(&chat, m.n).unwrap().files, []);
        // And back to the end, as if nothing had been.
        if let Some(id) = went.execution {
            lab.toolbox.undo(&id, &w).unwrap();
            assert!(lab.toolbox.undo(&id, &w).is_err());
        }
        assert_eq!(files(&root), end);
        assert_eq!(lab.toolbox.undone(&chat).unwrap().len(), 0);
    }
    // One step after the other, each from where the last one had gone.
    for (i, m) in all.iter().enumerate().rev().filter(|(_, m)| m.message.role == Role::Assistant) {
        runs.go_back(&chat, m.n, &Wish { files: true, chat: true, ..Default::default() }).unwrap();
        assert_eq!(files(&root), seen[steps(&all[..i])]);
        assert_eq!(lab.chats.messages(&chat, None, 100).unwrap().len(), i);
    }
}

#[tokio::test]
async fn what_somebody_else_has_changed_stays_until_the_user_says_otherwise() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let scope = lab.project(&START, "WORKSPACE_WRITE");
    let (root, w) = (lab.folder.join("project"), scope.workspace.clone().unwrap());
    let (runs, chat, seen) = talk(&lab, &scope).await;
    std::fs::write(root.join("a.txt"), "by hand").unwrap();
    std::fs::write(root.join("mine.txt"), "mine").unwrap();
    let end = files(&root);
    let first = lab.chats.messages(&chat, None, 1_000).unwrap()[0].n;
    let back = runs.would_go_back(&chat, first).unwrap();
    let by_hand: Vec<&str> = back.files.iter().filter(|f| f.others).map(|f| f.path.as_str()).collect();
    assert_eq!(by_hand, ["a.txt"]);
    let kinds: Vec<(&str, Kind)> = back.files.iter().map(|f| (f.path.as_str(), f.kind)).collect();
    use Kind::{Changed, Gone, New};
    assert_eq!(kinds, [("a.txt", Changed), ("b.txt", New), ("c.txt", New), ("new.txt", Gone), ("sub/b.txt", Gone)]);

    let went = runs.go_back(&chat, first, &Wish { files: true, ..Default::default() }).unwrap();
    let mut should = seen[0].clone();
    should.insert("a.txt".into(), "by hand".into());
    should.insert("mine.txt".into(), "mine".into());
    assert_eq!(files(&root), should);
    lab.toolbox.undo(&went.execution.unwrap(), &w).unwrap();
    assert_eq!(files(&root), end);

    let went = runs.go_back(&chat, first, &Wish { files: true, others: true, chat: false }).unwrap();
    should.insert("a.txt".into(), "a1".into());
    assert_eq!(files(&root), should, "what the steps never touched is not touched now");
    lab.toolbox.undo(&went.execution.unwrap(), &w).unwrap();
    assert_eq!(files(&root), end, "the user's version was kept");

    // Somebody changed it between two steps, and the last step wrote over that.
    std::fs::write(root.join("a.txt"), "a4").unwrap();
    let ledger = |sql: &str| lab.db.write(|tx| Ok(tx.execute(sql, [])?)).unwrap();
    ledger(
        "UPDATE tool_executions SET result_json = json_set(result_json, '$.changes[0].after_hash', 'x') WHERE tool = 'write_file' AND arguments_json LIKE '%a2%'",
    );
    assert!(runs.would_go_back(&chat, first).unwrap().files[0].others);
    // What nobody has kept cannot come back, and is said.
    ledger("DELETE FROM artifacts WHERE name = 'c.txt'");
    let back = runs.would_go_back(&chat, first).unwrap();
    let lost: Vec<&str> = back.files.iter().filter(|f| f.lost).map(|f| f.path.as_str()).collect();
    assert_eq!(lost, ["c.txt"]);
}

#[tokio::test]
async fn the_conversation_ends_there_and_the_model_knows_what_is_gone() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let scope = lab.project(&START, "WORKSPACE_WRITE");
    let root = lab.folder.join("project");
    let (runs, chat, seen) = talk(&lab, &scope).await;
    let all = lab.chats.messages(&chat, None, 100).unwrap();
    let second = all.iter().filter(|m| m.message.role == Role::User).nth(1).unwrap().clone();
    let told = |lab: &Lab| lab.mock("open").seen().last().unwrap().body["messages"].to_string();
    let ask = |text: &str| Ask { conversation_id: Some(chat.clone()), text: text.into(), ..Default::default() };

    // Only the files: the steps are still told, with a word about it.
    let last_write = all.iter().rfind(|m| m.message.role == Role::Tool).unwrap().message.tool_call_id.clone().unwrap();
    runs.go_back(&chat, second.n, &Wish { files: true, ..Default::default() }).unwrap();
    assert!(lab.toolbox.undone(&chat).unwrap().iter().any(|(_, call)| *call == last_write));
    lab.mock("open").thinks(|_| Some(Reply::Text("I see.".into())));
    ended(&runs, &runs.ask(&ask("What now?")).unwrap().id).await;
    assert_eq!(told(&lab).matches("the user took this back").count(), 3, "{}", told(&lab));
    ended(&runs, &runs.ask(&ask("And now?")).unwrap().id).await;
    assert_eq!(told(&lab).matches("the user took this back").count(), 1, "the steps are gone, but the answer is not");

    // The conversation as well: it ends before the second question, and the archive has all of it.
    let went = runs.go_back(&chat, second.n, &Wish { files: true, chat: true, ..Default::default() }).unwrap();
    assert_eq!(went.execution, None, "the files are there already");
    let left = lab.chats.messages(&chat, None, 100).unwrap();
    assert_eq!(left.last().unwrap().message.text(), "The first part is done.");
    let copy = lab.chats.get(&went.kept.unwrap()).unwrap();
    assert!(copy.archived && copy.title.contains("before you went back"), "{copy:?}");
    assert_eq!(lab.chats.messages(&copy.id, None, 100).unwrap().len(), all.len() + 4);
    assert_eq!(files(&root), seen[5]);

    // Asked again, a question starts from the files it had.
    let begun: Arc<Mutex<Vec<Files>>> = Arc::default();
    let (now, folder) = (begun.clone(), root.clone());
    lab.mock("open").thinks(move |_| {
        now.lock().unwrap().push(files(&folder));
        Some(Reply::Text("Once more.".into()))
    });
    let first = left[0].n;
    let run = runs.ask_again(&chat, first, Ask { put_back: true, ..Default::default() }).unwrap();
    ended(&runs, &run.id).await;
    assert_eq!(begun.lock().unwrap()[0], seen[0]);
}

#[tokio::test]
async fn work_that_waits_does_not_go_on_with_what_was_taken_back() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let runs = lab.runs();
    lab.settings.change(|s| (s.routing.max_wait_seconds, s.agents.model_calls) = (0, 1)).unwrap();
    let scope = lab.project(&START, "WORKSPACE_WRITE");
    let chat = scope.conversation_id.clone().unwrap();
    let ask = |text: &str| Ask { conversation_id: Some(chat.clone()), text: text.into(), ..Default::default() };
    lab.mock("open").will("alpha", [Reply::Hang("Once upon".into())]);
    let run = runs.ask(&ask("Tell me a story")).unwrap();
    until("the model is asked", || lab.mock("open").calls_to("alpha") == 1).await;
    let n = lab.chats.messages(&chat, None, 10).unwrap()[0].n;
    let why = runs.go_back(&chat, n, &Wish { chat: true, ..Default::default() }).unwrap_err().to_string();
    assert!(why.contains("still being written"), "{why}");
    runs.stop(&run.id).unwrap();
    ended(&runs, &run.id).await;

    lab.mock("open").will("alpha", [Reply::limited("Rate limit exceeded: free requests per day", 72_000)]);
    let run = ended(&runs, &runs.ask(&ask("Another one")).unwrap().id).await;
    assert_eq!(run.status, RunStatus::WaitingForQuota);
    runs.go_back(&chat, n, &Wish { chat: true, ..Default::default() }).unwrap();
    assert!(lab.chats.messages(&chat, None, 10).unwrap().is_empty());
    assert_eq!(runs.get(&run.id).unwrap().status, RunStatus::Cancelled);
    assert!(runs.would_go_back(&chat, n).unwrap_err().to_string().contains("no longer there"));

    // One that was not finished could go on. Without its question it cannot.
    lab.db
        .write(|tx| Ok(tx.execute("UPDATE runs SET status = 'PARTIALLY_COMPLETED' WHERE id = ?1", [&run.id])?))
        .unwrap();
    assert!(runs.resume(&run.id).unwrap_err().to_string().contains("was taken back"));
}
