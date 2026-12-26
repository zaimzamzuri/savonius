use super::*;
use crate::testkit::{DAILY, Lab, asked, ended, listed, question, results, use_tool, yes};
use domain::clock::{Clock, ManualClock};
use mock::Reply;
use std::time::Duration;
use tools::permission::{Rule, Say};

fn say(text: &str) -> Ask {
    Ask { text: text.into(), ..Default::default() }
}

async fn until(what: &str, mut test: impl FnMut() -> bool) {
    for _ in 0..1_000 {
        if test() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("this never happens: {what}");
}

#[tokio::test]
async fn stop_keeps_what_was_written() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let runs = lab.runs();
    lab.mock("open").will("alpha", [Reply::Hang("Once upon a time there was a ".into())]);
    let run = runs.ask(&say("Tell me a story")).unwrap();
    assert!(
        runs.ask(&Ask { conversation_id: run.conversation_id.clone(), ..say("Another") }).is_err(),
        "one at a time"
    );
    let mut watch = lab.hub.watch(None);
    until("words arrive", || {
        while let Ok(i) = watch.next.try_recv() {
            if matches!(i.envelope.event, RunEvent::TextDelta { .. }) {
                return true;
            }
        }
        false
    })
    .await;
    runs.stop(&run.id).unwrap();
    let run = ended(&runs, &run.id).await;
    assert_eq!(run.status, RunStatus::Cancelled);
    let all = lab.chats.messages(run.conversation_id.as_ref().unwrap(), None, 10).unwrap();
    assert_eq!((all.len(), all[1].status.as_str()), (2, "partial"));
    assert!(runs.resume(&run.id).is_err());
    let events = lab.hub.history(&run.id, 0).unwrap();
    assert!(matches!(events.last().unwrap().event, RunEvent::RunCancelled {}));
}

#[tokio::test]
async fn an_empty_allowance_pauses_the_run_and_it_goes_on_by_itself() {
    let clock = ManualClock::at(1_798_000_000_000);
    let mut lab = Lab::at(clock.clone());
    lab.add("open", DAILY, "", vec![listed("alpha", 128_000, "tools")]).await;
    let runs = lab.runs();
    lab.mock("open").will("alpha", [Reply::limited("Rate limit exceeded: free requests per day", 7_200)]);
    let run = ended(&runs, &runs.ask(&say("Hello there")).unwrap().id).await;
    assert_eq!(run.status, RunStatus::WaitingForQuota);
    let at = run.options.resume_at.unwrap();
    assert!(at >= clock.now() + 7_200_000, "{at}");
    clock.advance(3_600_000);
    assert_eq!(runs.tick().unwrap(), 0, "not yet");
    clock.advance(3_700_000);
    lab.mock("open").will("alpha", [Reply::Text("Hello.".into())]);
    assert_eq!(runs.tick().unwrap(), 1);
    let run = ended(&runs, &run.id).await;
    assert_eq!((run.status, run.options.resume_at), (RunStatus::Completed, None), "{:?}", runs.detail(&run.id));
    assert_eq!(lab.chats.messages(run.conversation_id.as_ref().unwrap(), None, 10).unwrap().len(), 2);
}

/// A model that stops after the first of two steps. Then the allowance is used up, or the app is closed.
#[tokio::test]
async fn work_that_stopped_halfway_goes_on_after_a_wait_and_after_a_restart() {
    let clock = ManualClock::at(1_798_000_000_000);
    let mut lab = Lab::at(clock.clone());
    lab.add("open", DAILY, "", vec![listed("alpha", 128_000, "tools")]).await;
    let runs = lab.runs();
    let plan = |first: &str, second: &str| {
        let steps = [("Look around", first), ("Tell the user", second)].map(|(t, s)| json!({ "text": t, "state": s }));
        use_tool("update_plan", json!({ "steps": steps }))
    };
    let begin = || [plan("done", "todo"), Reply::Text("I looked around. Next I tell you.".into())];
    let end = || [plan("done", "done")];
    let ask = Ask { mode: Some(Mode::Smart), ..say("Look around and tell me, and make a plan for the task first") };

    // The allowance ends between the two steps. Later it goes on by itself, from there.
    let gone = Reply::limited("Rate limit exceeded: free requests per day", 7_200);
    lab.mock("open").will("alpha", begin().into_iter().chain([gone]));
    let run = ended(&runs, &runs.ask(&ask).unwrap().id).await;
    assert_eq!(run.status, RunStatus::WaitingForQuota, "{:?}", runs.detail(&run.id));
    clock.advance(7_300_000);
    lab.mock("open").will("alpha", end());
    assert_eq!(runs.tick().unwrap(), 1);
    let run = ended(&runs, &run.id).await;
    assert_eq!(run.status, RunStatus::Completed, "{:?}", runs.detail(&run.id));
    let last = asked(&lab.mock("open").seen().last().unwrap().body);
    assert!(last.contains("steps of your plan are still open:\n- Tell the user"), "{last}");
    let count = lab.mock("open").calls_to("alpha");
    assert_eq!(count, 4, "the plan was only brought up to date, so the answer stands");

    // The app was closed right after the first answer.
    lab.settings.change(|s| s.agents.keep_going = false).unwrap();
    lab.mock("open").will("alpha", begin());
    let id = ended(&runs, &runs.ask(&ask).unwrap().id).await.id;
    lab.settings.change(|s| s.agents.keep_going = true).unwrap();
    let closed = async || {
        let was = "UPDATE runs SET status = 'INTERRUPTED' WHERE id = ?1";
        lab.db.write(|tx| Ok(tx.execute(was, [&id])?)).unwrap();
        runs.resume(&id).unwrap();
        let run = ended(&runs, &id).await;
        assert_eq!(run.status, RunStatus::Completed, "{:?}", runs.detail(&id));
        lab.mock("open").calls_to("alpha") - count
    };
    lab.mock("open").will("alpha", end());
    assert_eq!(closed().await, 3, "it was asked to go on");
    // And once more, between the last word and the note that it was the last.
    assert_eq!(closed().await, 3, "there is nothing left to ask");
}

#[tokio::test]
async fn a_question_is_shown_in_the_state_of_the_run() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let runs = lab.runs();
    let scope = lab.project(&[], "ASK_BEFORE_WRITE");
    lab.mock("open").thinks(|b| {
        Some(if results(b) == 0 {
            use_tool("write_file", json!({ "path": "a.txt", "content": "x\n" }))
        } else {
            Reply::Text("Done.".into())
        })
    });
    let ask = Ask {
        conversation_id: scope.conversation_id.clone(),
        project_id: scope.project.as_ref().map(|p| p.id.clone()),
        ..say("Write a.txt")
    };
    let id = runs.ask(&ask).unwrap().id;
    let q = question(&lab).await;
    until("the run waits", || runs.get(&id).unwrap().status == RunStatus::WaitingForApproval).await;
    yes(&lab, &q, true);
    assert_eq!((ended(&runs, &id).await.status, lab.file("a.txt").as_str()), (RunStatus::Completed, "x\n"));
    // Another program asks, and nobody is there to say yes.
    let alone = Ask { options: Options { alone: true, ..Default::default() }, ..ask };
    lab.mock("open").thinks(|b| {
        Some(if results(b) == 0 {
            use_tool("write_file", json!({ "path": "b.txt", "content": "x\n" }))
        } else {
            Reply::Text("I may not.".into())
        })
    });
    ended(&runs, &runs.ask(&alone).unwrap().id).await;
    assert!(lab.file("b.txt").starts_with('('));
}

#[tokio::test]
async fn pause_waits_and_going_on_goes_on() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let runs = lab.runs();
    let late = |r: Reply| Reply::Late(Duration::from_millis(200), Box::new(r));
    let scope = lab.project(&[("a.txt", "one\n")], "READ_ONLY");
    lab.mock("open")
        .will("alpha", [late(use_tool("read_file", json!({ "path": "a.txt" }))), Reply::Text("One.".into())]);
    let ask = Ask { conversation_id: scope.conversation_id.clone(), ..say("Read the file a.txt") };
    let id = runs.ask(&ask).unwrap().id;
    until("it is asked", || lab.mock("open").calls_to("alpha") == 1).await;
    runs.pause(&id).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        (runs.get(&id).unwrap().status, lab.mock("open").calls_to("alpha")),
        (RunStatus::Paused, 1),
        "the step ends, then nothing"
    );
    runs.resume(&id).unwrap();
    assert_eq!(ended(&runs, &id).await.status, RunStatus::Completed);
}

#[tokio::test]
async fn a_long_file_can_be_read_on_in_with_the_next_question_as_well() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let runs = lab.runs();
    let text: String = (1..=5_000).map(|i| format!("entry {i}\n")).collect();
    let file = lab.shelf.add(&Default::default(), "list.txt", "text/plain", text.as_bytes()).unwrap();
    let find = use_tool("read_attachment", json!({ "name": "list.txt", "find": "entry 4321" }));
    let answers = [Reply::Text("A long list.".into()), find, Reply::Text("Yes, in line 4321.".into())];
    lab.mock("open").will("alpha", answers);
    let first = runs.ask(&Ask { files: vec![file.id], ..say("What is this?") }).unwrap();
    let chat = ended(&runs, &first.id).await.conversation_id;
    let next = runs.ask(&Ask { conversation_id: chat, ..say("Is the entry 4321 in it?") }).unwrap();
    assert_eq!(ended(&runs, &next.id).await.status, RunStatus::Completed);
    let seen = lab.mock("open").seen();
    let said = seen.last().unwrap().body["messages"].as_array().unwrap().last().unwrap()["content"].clone();
    assert!(said.as_str().unwrap().ends_with("4321: entry 4321"), "{said}");
}

#[tokio::test]
async fn asking_again_takes_away_the_old_answer() {
    let lab = Lab::with(&[("open", "alpha"), ("other", "beta")]).await;
    let runs = lab.runs();
    for (m, text) in [("open", "From alpha."), ("other", "From beta.")] {
        lab.mock(m).thinks(move |b| Some(Reply::Text(format!("{text} {}", asked(b)))));
    }
    let run = ended(&runs, &runs.ask(&say("Why is the sky blue?")).unwrap().id).await;
    let c = run.conversation_id.unwrap();
    let old = lab.chats.messages(&c, None, 10).unwrap();
    // A stronger one, which must not be the same again.
    let harder = Ask { options: Options { harder: true, ..Default::default() }, ..Default::default() };
    ended(&runs, &runs.ask_again(&c, old[1].n, harder).unwrap().id).await;
    let new = lab.chats.messages(&c, None, 10).unwrap();
    assert_eq!((new.len(), new[0].message.text().as_str()), (2, "Why is the sky blue?"));
    assert_ne!(new[1].route_id, old[1].route_id);
    ended(&runs, &runs.ask_again(&c, new[0].n, say("Why is it red?")).unwrap().id).await;
    let new = lab.chats.messages(&c, None, 10).unwrap();
    assert!(new.len() == 2 && new[1].message.text().ends_with("Why is it red?"));
}

#[tokio::test]
async fn what_the_app_has_told_does_not_become_the_words_of_the_user() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let runs = lab.runs();
    lab.mock("open").thinks(|b| Some(Reply::Text(asked(b))));
    let first = Ask { told: Some("- a.txt".into()), ..say("Look at what is new") };
    let c = ended(&runs, &runs.ask(&first).unwrap().id).await.conversation_id.unwrap();
    let question = || lab.chats.messages(&c, None, 9).unwrap().remove(0);
    let texts = || {
        let text = |p: &Part| if let Part::Text { text } = p { Some(text.clone()) } else { None };
        question().message.parts.iter().filter_map(text).collect::<Vec<_>>()
    };
    assert_eq!(texts(), ["Look at what is new", "- a.txt"]);
    ended(&runs, &runs.ask_again(&c, question().n, Ask::default()).unwrap().id).await;
    assert_eq!(texts(), ["Look at what is new", "- a.txt"]);
    ended(&runs, &runs.ask_again(&c, question().n, say("What is it?")).unwrap().id).await;
    assert_eq!(texts(), ["What is it?", "- a.txt"]);
}

#[tokio::test]
async fn a_failed_run_says_why_and_can_be_tried_again() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let runs = lab.runs();
    lab.mock("open").will("alpha", (0..4).map(|_| Reply::error(400, "This request makes no sense.")));
    let run = ended(&runs, &runs.ask(&say("Hello there")).unwrap().id).await;
    assert_eq!(run.status, RunStatus::Failed);
    assert!(run.error.as_ref().unwrap().contains("makes no sense"), "{:?}", run.error);
    lab.mock("open").stage().script.clear();
    lab.mock("open").thinks(|_| Some(Reply::Text("Hello.".into())));
    runs.resume(&run.id).unwrap();
    let run = ended(&runs, &run.id).await;
    assert_eq!((run.status, run.error), (RunStatus::Completed, None));
    runs.remove(&run.id).unwrap();
    assert!(runs.get(&run.id).is_err() && runs.list(&RunFilter::default()).unwrap().is_empty());
}

#[tokio::test]
async fn a_run_goes_on_later_also_when_nobody_says_when() {
    let lab = Lab::with(&[("open", "alpha"), ("other", "beta")]).await;
    let runs = lab.runs();
    lab.settings.change(|s| (s.routing.max_wait_seconds, s.routing.max_attempts) = (0, 2)).unwrap();
    for (m, model) in [("open", "alpha"), ("other", "beta")] {
        lab.mock(m).will(model, [Reply::error(429, "Too many requests.")]);
    }
    let run = ended(&runs, &runs.ask(&say("Hello there")).unwrap().id).await;
    assert_eq!(run.status, RunStatus::WaitingForQuota);
    let wait = run.options.resume_at.unwrap() - lab.clock.now();
    assert!((1..=10 * 60_000).contains(&wait), "{wait}");
}

#[tokio::test(flavor = "multi_thread")]
async fn two_clicks_at_once_start_it_once() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let runs = lab.runs();
    lab.mock("open").will("alpha", (0..4).map(|_| Reply::error(400, "This request makes no sense.")));
    let run = ended(&runs, &runs.ask(&say("Hello there")).unwrap().id).await;
    lab.mock("open").stage().script.clear();
    lab.mock("open").thinks(|_| Some(Reply::Late(Duration::from_millis(300), Box::new(Reply::Text("Hello.".into())))));
    let before = lab.mock("open").calls_to("alpha");
    let clicks: Vec<_> = (0..6)
        .map(|_| {
            let (runs, id) = (runs.clone(), run.id.clone());
            std::thread::spawn({
                let on = tokio::runtime::Handle::current();
                move || {
                    let _on = on.enter();
                    runs.resume(&id).map(|_| ())
                }
            })
        })
        .collect();
    for c in clicks {
        c.join().unwrap().unwrap();
    }
    assert_eq!(ended(&runs, &run.id).await.status, RunStatus::Completed);
    assert_eq!(lab.mock("open").calls_to("alpha") - before, 1);
}

/// The program dies in the middle of a job for a team. The next start goes on where it was.
#[test]
fn after_a_crash_nothing_is_lost_and_nothing_is_done_twice() {
    let step = |key: &str, on: &[&str]| json!({ "key": key, "title": format!("Part {key}"), "role": "coder", "objective": format!("Do the part called {key}."), "depends_on": on, "files": [format!("{key}.txt")], "done_when": [] });
    let plan = json!({ "summary": "-", "tasks": [step("a", &[]), step("b", &["a"]), step("c", &["b"])] });
    let servers = tokio::runtime::Runtime::new().unwrap();
    let lab = servers.block_on(Lab::with(&[("open", "alpha")]));
    let stuck = Arc::new(Mutex::new(true));
    let calls: Arc<Mutex<Vec<String>>> = Arc::default();
    let (s, log) = (stuck.clone(), calls.clone());
    lab.mock("open").thinks(move |body| {
        use crate::testkit::has_tool;
        if has_tool(body, "submit_plan") {
            log.lock().unwrap().push("plan".into());
            return Some(use_tool("submit_plan", plan.clone()));
        }
        if has_tool(body, "submit_review") {
            return Some(use_tool("submit_review", json!({ "ok": true, "problems": [] })));
        }
        let text = asked(body);
        let Some((_, rest)) = text.split_once("Your task: Part ") else { return Some(Reply::Text("All done.".into())) };
        let name = rest[..1].to_string();
        let n = results(body);
        log.lock().unwrap().push(format!("{name}{n}"));
        if n == 0 {
            return Some(use_tool(
                "write_file",
                json!({ "path": format!("{name}.txt"), "content": format!("{name}\n") }),
            ));
        }
        // The second task has written its file and is about to report when the program dies.
        Some(if name == "b" && *s.lock().unwrap() {
            Reply::Hang("Almost ".into())
        } else {
            Reply::Text(format!("Report of {name}."))
        })
    });
    let scope = lab.project(&[], "WORKSPACE_WRITE");
    let ask = Ask {
        conversation_id: scope.conversation_id.clone(),
        project_id: scope.project.as_ref().map(|p| p.id.clone()),
        mode: Some(Mode::DeepWork),
        ..say("Write three files")
    };

    let first = tokio::runtime::Runtime::new().unwrap();
    let id = first.block_on(async {
        let runs = lab.runs();
        let id = runs.ask(&ask).unwrap().id;
        until("the second task reports", || calls.lock().unwrap().contains(&"b1".to_string())).await;
        id
    });
    first.shutdown_background();
    std::thread::sleep(Duration::from_millis(100));

    let desk = lab.start_again();
    *stuck.lock().unwrap() = false;
    servers.block_on(async {
        let runs = Arc::new(Runs::new(desk.clone()));
        desk.quotas.recover().unwrap();
        desk.gateway.recover().unwrap();
        desk.toolbox.recover().unwrap();
        desk.approvals.recover().unwrap();
        assert_eq!(runs.recover().unwrap(), 1);
        assert_eq!(runs.get(&id).unwrap().status, RunStatus::Interrupted);
        runs.resume(&id).unwrap();
        let run = ended(&runs, &id).await;
        assert_eq!(run.status, RunStatus::Completed, "{:?}", runs.detail(&id));
        assert_eq!(*calls.lock().unwrap(), ["plan", "a0", "a1", "b0", "b1", "b1", "c0", "c1"]);
        for name in ["a", "b", "c"] {
            assert_eq!(lab.file(&format!("{name}.txt")), format!("{name}\n"));
        }
        let writes = desk.toolbox.executions(&id).unwrap().iter().filter(|e| e["tool"] == "write_file").count();
        assert_eq!(writes, 3);
        assert_eq!(runs.sweep_copies().unwrap(), 0);
    });
}

/// Whoever looks at a run sees it at work or over, never something in between.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_that_is_not_at_work_has_its_last_state() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let runs = lab.runs();
    lab.mock("open").thinks(|_| Some(Reply::Text("Done.".into())));
    for n in 0..40 {
        let id = runs.ask(&say(&format!("Question {n}"))).unwrap().id;
        let looks = runs.clone();
        let seen = tokio::task::spawn_blocking(move || {
            loop {
                let seen = looks.detail(&id).unwrap();
                if seen["at_work"] == false {
                    return seen["run"]["status"].clone();
                }
            }
        });
        assert_eq!(seen.await.unwrap(), "COMPLETED", "question {n}");
    }
}

/// The last answer in the conversation of a run.
fn answer(lab: &Lab, run: &Run) -> String {
    let all = lab.chats.messages(run.conversation_id.as_ref().unwrap(), None, 500).unwrap();
    all.last().unwrap().message.text()
}

/// The app dies in the middle of a job that has outgrown its model. The next start goes on with the same card.
#[test]
fn a_job_longer_than_its_model_goes_on_after_a_crash() {
    outgrown(Mode::Smart);
}

#[test]
fn a_task_of_a_team_longer_than_its_model_does_as_well() {
    outgrown(Mode::DeepWork);
}

fn outgrown(mode: Mode) {
    use crate::testkit::has_tool;
    const FILES: usize = 40;
    let servers = tokio::runtime::Runtime::new().unwrap();
    let mut lab = Lab::empty();
    servers.block_on(lab.add("open", "", "", vec![listed("alpha", 10_000, "tools")]));
    lab.settings.change(|s| s.agents.model_calls = 60).unwrap();
    lab.settings.change(|s| s.agents.tool_calls = 60).unwrap();
    // The first time it comes to the file in the middle, it says no more.
    let stuck = Arc::new(Mutex::new(0));
    let s = stuck.clone();
    lab.mock("open").thinks(move |b| {
        if has_tool(b, "submit_plan") {
            let task = json!({ "key": "a", "title": "Part a", "role": "coder", "objective": "Read all the files.", "depends_on": [], "files": [], "done_when": [] });
            return Some(use_tool("submit_plan", json!({ "summary": "-", "tasks": [task] })));
        }
        if has_tool(b, "submit_review") {
            return Some(use_tool("submit_review", json!({ "ok": true, "problems": [] })));
        }
        if !has_tool(b, "read_file") {
            return Some(Reply::Text("Only words so far.".into()));
        }
        let calls = b["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m["tool_calls"][0]["function"]["arguments"].as_str());
        let number = |c: &str| c.split_once("\"f")?.1.split('.').next()?.parse::<usize>().ok();
        let next = calls.filter_map(number).next_back().map_or(0, |n| n + 1);
        let mut stuck = s.lock().unwrap();
        Some(match next {
            32 if *stuck == 0 => {
                *stuck = 1;
                Reply::Hang("Now ".into())
            }
            FILES => Reply::Text("I have read them all.".into()),
            n => use_tool("read_file", json!({ "path": format!("f{n}.txt") })),
        })
    });
    let texts: Vec<(String, String)> =
        (0..FILES).map(|i| (format!("f{i}.txt"), format!("This is file {i}. {}", "word ".repeat(600)))).collect();
    let texts: Vec<(&str, &str)> = texts.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let scope = lab.project(&texts, "READ_ONLY");
    let ask = Ask {
        conversation_id: scope.conversation_id.clone(),
        project_id: scope.project.as_ref().map(|p| p.id.clone()),
        mode: Some(mode),
        ..say("Read all the files")
    };
    let steps = |lab: &Lab| -> Vec<serde_json::Value> {
        let seen =
            lab.mock("open").seen().into_iter().filter(|s| s.path.contains("chat") && has_tool(&s.body, "read_file"));
        seen.map(|s| s.body).collect()
    };
    let card = |b: &serde_json::Value| b["messages"][1]["content"].as_str().unwrap().to_string();

    let first = tokio::runtime::Runtime::new().unwrap();
    let id = first.block_on(async {
        let runs = lab.runs();
        let id = runs.ask(&ask).unwrap().id;
        until("it is in the middle", || *stuck.lock().unwrap() == 1).await;
        id
    });
    first.shutdown_background();
    std::thread::sleep(Duration::from_millis(100));
    let many = steps(&lab).len();
    let before = card(steps(&lab).last().unwrap());
    assert!(before.contains("Read f0.txt") && before.contains("Only words so far."), "{before}");
    let asked = lab.mock("open").seen().len();

    let desk = lab.start_again();
    servers.block_on(async {
        let runs = Arc::new(Runs::new(desk.clone()));
        desk.quotas.recover().unwrap();
        desk.gateway.recover().unwrap();
        desk.toolbox.recover().unwrap();
        assert_eq!(runs.recover().unwrap(), 1);
        runs.resume(&id).unwrap();
        let run = ended(&runs, &id).await;
        assert_eq!(run.status, RunStatus::Completed, "{:?}", run.error);
        assert_eq!(card(&steps(&lab)[many]), before, "it starts from the same card");
        let next = lab.mock("open").seen().into_iter().skip(asked).find(|s| s.path.contains("chat")).unwrap();
        assert!(has_tool(&next.body, "read_file"), "nothing has to be put into words a second time");
        let read = desk.toolbox.executions(&id).unwrap().iter().filter(|e| e["tool"] == "read_file").count();
        assert_eq!(read, FILES, "no file was read twice");
        if mode == Mode::DeepWork {
            return;
        }
        // In the chat every step is still there.
        let all = desk.chats.messages(run.conversation_id.as_ref().unwrap(), None, 500).unwrap();
        assert!(all.iter().filter(|m| m.message.role == domain::chat::Role::Tool).count() == FILES);
        // The next question gets the finished work in short.
        runs.ask(&Ask { text: "Thank you, and now?".into(), ..ask.clone() }).unwrap();
        until("the next answer", || runs.at_work() == 0).await;
        let next = steps(&lab).last().unwrap().clone();
        assert!(next.to_string().contains("Read f0.txt") && next.to_string().contains("I have read them all."));
    });
}

#[tokio::test]
async fn a_plan_that_moves_on_gives_the_work_its_limits_again() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let runs = lab.runs();
    lab.settings.change(|s| (s.agents.model_calls, s.agents.tool_calls) = (5, 5)).unwrap();
    let scope = lab.project(&[("a.txt", "one\n")], "READ_ONLY");
    let find = |i: usize| use_tool("search_in_files", json!({ "query": format!("word {i}") }));
    let plan = |done: usize| {
        let state = |i: usize| if i < done { "done" } else { "todo" };
        let steps: Vec<_> = (0..4).map(|i| json!({ "text": format!("Part {i}"), "state": state(i) })).collect();
        use_tool("update_plan", json!({ "steps": steps }))
    };
    let ask = Ask {
        conversation_id: scope.conversation_id.clone(),
        project_id: scope.project.as_ref().map(|p| p.id.clone()),
        ..say("Do the four parts")
    };
    let moving = (0..=4).flat_map(|done| [plan(done), find(2 * done), find(2 * done + 1)]);
    lab.mock("open").will("alpha", moving.chain([Reply::Text("All four parts.".into())]));
    let run = ended(&runs, &runs.ask(&ask).unwrap().id).await;
    assert_eq!((run.status, answer(&lab, &run).as_str()), (RunStatus::Completed, "All four parts."), "{run:?}");
    assert_eq!(lab.toolbox.executions(&run.id).unwrap().len(), 15);
    let told = lab.mock("open").seen()[2].body["messages"].to_string();
    assert!(told.contains("The plan is kept. Next: Part 0"), "{told}");

    // The same plan again and again is no progress.
    lab.mock("open").will("alpha", (0..8).flat_map(|i| [plan(0), find(100 + i)]));
    lab.mock("open").thinks(|_| Some(Reply::Text("I stop here.".into())));
    let run = ended(&runs, &runs.ask(&ask).unwrap().id).await;
    assert_eq!(run.status, RunStatus::PartiallyCompleted, "{run:?}");
    assert!(lab.toolbox.executions(&run.id).unwrap().len() <= 5);
}

#[tokio::test]
async fn the_user_gives_a_running_job_to_another_model() {
    let mut lab = Lab::with(&[("open", "alpha"), ("other", "beta")]).await;
    lab.add("small", DAILY, "", vec![listed("tiny", 2_000, "tools"), listed("mute", 128_000, "")]).await;
    let runs = lab.runs();
    let scope = lab.project(&[("a.txt", "one\n")], "READ_ONLY");
    let (alpha, beta) = (lab.route_id("open", "alpha"), lab.route_id("other", "beta"));
    lab.mock("open").thinks(|b| {
        let next = if results(b) == 0 {
            use_tool("read_file", json!({ "path": "a.txt" }))
        } else {
            Reply::Text("One, says alpha.".into())
        };
        Some(Reply::Late(Duration::from_millis(400), Box::new(next)))
    });
    lab.mock("other").thinks(|_| Some(Reply::Text("One, says beta.".into())));
    let options = Options { route_id: Some(alpha.clone()), ..Default::default() };
    let ask =
        Ask { conversation_id: scope.conversation_id.clone(), options: options.clone(), ..say("Read the file a.txt") };
    let id = runs.ask(&ask).unwrap().id;
    until("alpha is asked", || lab.mock("open").calls_to("alpha") == 1).await;
    // What cannot do it is refused with the reason, and nothing changes.
    for (route, why) in [("tiny", "tokens"), ("mute", "Tool calling"), ("gone", "no longer in the list")] {
        let error = runs.change_model(&id, Some(&lab.route_id("small", route))).unwrap_err().to_string();
        assert!(error.contains(why), "{route}: {error}");
    }
    assert_eq!(runs.get(&id).unwrap().options.route_id.as_ref(), Some(&alpha));
    runs.change_model(&id, Some(&beta)).unwrap();
    let run = ended(&runs, &id).await;
    assert_eq!((run.status, answer(&lab, &run).as_str()), (RunStatus::Completed, "One, says beta."), "{run:?}");
    assert_eq!((lab.mock("open").calls_to("alpha"), lab.mock("other").calls_to("beta")), (1, 1));
    let chat = lab.chats.get(run.conversation_id.as_ref().unwrap()).unwrap();
    assert_eq!(chat.route_id.as_ref(), Some(&beta), "the next question goes there, too");
    assert!(runs.change_model(&id, None).unwrap_err().to_string().contains("over"));

    // The allowance of the one that was picked is used up until tomorrow. With another one it goes on now.
    lab.settings.change(|s| s.routing.max_wait_seconds = 0).unwrap();
    lab.mock("open").thinks(|_| Some(Reply::limited("Rate limit exceeded: free requests per day", 72_000)));
    let id = runs.ask(&Ask { options, ..ask }).unwrap().id;
    assert_eq!(ended(&runs, &id).await.status, RunStatus::WaitingForQuota);
    runs.change_model(&id, None).unwrap();
    let run = ended(&runs, &id).await;
    assert_eq!((run.status, answer(&lab, &run).as_str()), (RunStatus::Completed, "One, says beta."), "{run:?}");
}

#[tokio::test]
async fn a_text_for_a_website_is_only_ready_once_its_run_has_ended() {
    let lab = Lab::empty();
    let runs = lab.runs();
    let options = Options { route_id: Some("web:chatgpt".into()), ..Default::default() };
    let run = ended(&runs, &runs.ask(&Ask { options, ..say("Which tea is green?") }).unwrap().id).await;
    assert_eq!(run.status, RunStatus::WaitingForAnswer);
    let errand = lab.errands.open_of(&run.id).unwrap().unwrap();
    // The moment between the last word of the text and the end of the run.
    let control = Arc::new(Control::new(0, 0, i64::MAX));
    runs.live().insert(run.id.clone(), control.clone());
    let answer = Brought { text: "Sencha.".into(), ..Default::default() };
    assert!(matches!(runs.bring(&errand.id, &answer), Err(Error::Conflict(_))));
    assert!(matches!(runs.begin_anew(&errand.id), Err(Error::Conflict(_))));
    assert_eq!(lab.chats.messages(run.conversation_id.as_ref().unwrap(), None, 9).unwrap().len(), 1);
    // Stop is pressed right then.
    control.cancel.cancel();
    let waits = ProviderError::not_sent(ErrorKind::InterventionRequired, "Take the text to ChatGPT.");
    runs.close(&run.id, Err(waits)).unwrap();
    assert_eq!(runs.get(&run.id).unwrap().status, RunStatus::Cancelled);
    assert!(lab.errands.open().unwrap().is_empty());
}

/// A job that another program has handed in: nobody is asked, nobody sits in front of it, and the user finds it again by the
/// key it came with.
#[tokio::test]
async fn a_job_of_another_program_leaves_nothing_running() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let serve =
        "setInterval(() => require('fs').appendFileSync('server.log', 'x'), 20); setTimeout(process.exit, 60000)";
    let place = lab.project(&[("serve.js", serve)], "APPROVED_AUTOMATION");
    let rule = Rule { tool: "run_command".into(), subject: Some("node serve.js".into()), say: Say::Allow };
    lab.approvals.add_rule(&rule, None, None, None).unwrap();
    let start = json!({ "program": "node", "args": ["serve.js"], "background": true });
    lab.mock("open").thinks(move |body| {
        Some(if results(body) == 0 { use_tool("run_command", start.clone()) } else { Reply::Text("It runs.".into()) })
    });
    let runs = lab.runs();
    let project_id = place.project.map(|p| p.id.clone());
    let program = |key: &str| Some(Program { key: key.into(), name: "Claude Code".into() });
    let mut last = String::new();
    for program in [program("one"), None] {
        let options = Options { alone: true, program: program.clone(), ..Default::default() };
        let run = runs.ask(&Ask { project_id: project_id.clone(), options, ..say("Start the server") }).unwrap();
        assert_eq!(ended(&runs, &run.id).await.status, RunStatus::Completed);
        let of = |id: &str| lab.toolbox.processes.list().iter().any(|p| p.owner == id && p.running);
        if program.is_some() {
            until("its program ends with it", || !of(&run.id)).await;
            last = run.id;
        } else {
            assert!(of(&run.id), "the user's own server goes on");
            lab.toolbox.processes.stop_all_of(&run.id);
        }
    }
    assert!(!lab.file("server.log").is_empty());
    let with = |key: &str| runs.list(&RunFilter { key: Some(key.into()), ..Default::default() }).unwrap();
    assert_eq!(with("one").iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), [last.as_str()]);
    assert!(with("two").is_empty());
}
