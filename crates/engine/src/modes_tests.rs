use super::*;
use crate::runs::{Ask, Run, Runs};
use crate::skills::Input;
use crate::testkit::{DAILY, Lab, asked, browser, ended, has_tool, listed, question, results, site, use_tool, yes};
use mock::Reply;
use std::time::Duration;

const TOOLS: &str = "tools response_format structured_outputs";

fn ask(scope: &crate::toolbox::Scope, mode: Mode, text: &str) -> Ask {
    Ask {
        conversation_id: scope.conversation_id.clone(),
        text: text.into(),
        mode: Some(mode),
        project_id: scope.project.as_ref().map(|p| p.id.clone()),
        ..Default::default()
    }
}

fn last_answer(lab: &Lab, run: &Run) -> String {
    let all = lab.chats.messages(run.conversation_id.as_ref().unwrap(), None, 100).unwrap();
    all.last().unwrap().message.text()
}

fn step(key: &str, role: &str, on: &[&str], file: &str) -> Value {
    let files: Vec<&str> = if file.is_empty() { vec![] } else { vec![file] };
    json!({ "key": key, "title": format!("Part {key}"), "role": role, "objective": format!("Do the part called {key}."),
            "depends_on": on, "files": files, "done_when": ["It is there."] })
}

/// Which part of the plan a request is about.
fn part(text: &str) -> Option<String> {
    text.split_once("Your task: Part ").map(|(_, rest)| rest.lines().next().unwrap_or("").trim().to_string())
}

/// Plays a whole team: plans, writes one file for each part, checks, and tells the user.
fn team(plan: Vec<Value>, mut review: Vec<Value>) -> impl FnMut(&Value) -> Option<Reply> + Send + 'static {
    move |body| {
        let text = asked(body);
        if has_tool(body, "submit_plan") {
            return Some(use_tool("submit_plan", json!({ "summary": "All parts.", "tasks": plan })));
        }
        if has_tool(body, "submit_review") {
            let good = json!({ "ok": true, "problems": [] });
            return Some(use_tool("submit_review", if review.is_empty() { good } else { review.remove(0) }));
        }
        if text.contains("A team of agents worked on this goal") {
            return Some(Reply::Text("Everything is done.".into()));
        }
        let name = part(&text)?;
        let late = |r: Reply| Reply::Late(Duration::from_millis(120), Box::new(r));
        Some(match results(body) {
            0 if has_tool(body, "write_file") => late(use_tool(
                "write_file",
                json!({ "path": format!("{name}.txt"), "content": format!("made by {name}\n") }),
            )),
            _ => late(Reply::Text(format!("Report of {name}."))),
        })
    }
}

async fn three_lines() -> Lab {
    let mut lab = Lab::empty();
    for (id, model) in [("one", "alpha"), ("two", "beta"), ("three", "gamma")] {
        lab.add(id, DAILY, "", vec![listed(model, 128_000, TOOLS)]).await;
    }
    lab
}

#[tokio::test]
async fn one_agent_answers_with_tools_and_the_conversation_keeps_it() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let runs = lab.runs();
    let scope = lab.project(&[("a.txt", "the secret word is plum\n")], "WORKSPACE_WRITE");
    lab.mock("open").thinks(|body| {
        Some(match results(body) {
            0 => use_tool("read_file", json!({ "path": "a.txt" })),
            1 => use_tool("write_file", json!({ "path": "b.txt", "content": "plum\n" })),
            _ => Reply::Text("I wrote it into b.txt.".into()),
        })
    });
    let run =
        ended(&runs, &runs.ask(&ask(&scope, Mode::Smart, "Copy the secret word of a.txt into b.txt")).unwrap().id)
            .await;
    assert_eq!(
        (run.status, run.result["changed"][0]["path"].as_str()),
        (RunStatus::Completed, Some("b.txt")),
        "{run:?}"
    );
    assert_eq!((lab.file("b.txt").as_str(), run.result["requests"].as_u64()), ("plum\n", Some(3)));
    let all = lab.chats.messages(run.conversation_id.as_ref().unwrap(), None, 100).unwrap();
    assert_eq!(all.len(), 6);
    assert_eq!(all[5].route_label.as_deref(), Some("alpha at open"));
    assert!(all.iter().all(|m| m.run_id.as_ref() == Some(&run.id)));

    // The next question knows what was said before, but not the text of the files.
    lab.mock("open").thinks(|_| Some(Reply::Text("You are welcome.".into())));
    let second = ended(&runs, &runs.ask(&ask(&scope, Mode::Instant, "Thank you!")).unwrap().id).await;
    assert_eq!(second.status, RunStatus::Completed);
    let body = lab.mock("open").seen().last().unwrap().body.clone();
    assert!(body["messages"].to_string().contains("I wrote it into b.txt."));
    assert!(body["tools"].is_null(), "a thank you needs no tools");
}

#[tokio::test]
async fn without_a_model_that_uses_tools_there_is_still_an_answer() {
    let mut lab = Lab::empty();
    lab.add("plain", DAILY, "", vec![listed("alpha", 32_000, "")]).await;
    let runs = lab.runs();
    let scope = lab.project(&[("whale.txt", "The blue whale is the largest animal of all.\n")], "READ_ONLY");
    lab.mock("plain").thinks(|_| Some(Reply::Text("It is a whale.".into())));
    let run =
        ended(&runs, &runs.ask(&ask(&scope, Mode::Smart, "Which animal is the largest, blue whale?")).unwrap().id)
            .await;
    assert_eq!(run.status, RunStatus::Completed);
    let events = lab.hub.history(&run.id, 0).unwrap();
    assert!(events.iter().any(|e| matches!(&e.event, RunEvent::Warning { code, .. } if code == "no_tools")));
    // It cannot open files, so the places that fit go along whole.
    assert!(asked(&lab.mock("plain").seen().last().unwrap().body).contains("largest animal of all"));
}

#[tokio::test]
async fn a_team_follows_the_skill_that_the_user_calls() {
    const RULE: &str = "Every file ends with a full stop.";
    let lab = Lab::with(&[("open", "alpha")]).await;
    let runs = lab.runs();
    let scope = lab.project(&[], "WORKSPACE_WRITE");
    let words = |t: &str| Some(t.to_string());
    let style = Input { name: words("style"), about: words("How files look"), text: words(RULE), by_hand: Some(true) };
    lab.skills.save(None, &style).unwrap();
    let mut plays = team(vec![step("a", "coder", &[], "a.txt")], vec![]);
    lab.mock("open").thinks(move |body| {
        // Whoever gets a part of the work reads the skill before anything else.
        let reads = part(&asked(body)).is_some() && results(body) == 0;
        if reads { Some(use_tool(USE, json!({ "name": "style" }))) } else { plays(body) }
    });
    let run = ended(&runs, &runs.ask(&ask(&scope, Mode::DeepWork, "/style Build part a")).unwrap().id).await;
    assert_eq!(run.status, RunStatus::Completed, "{:?}", runs.detail(&run.id));
    let seen: Vec<Value> =
        lab.mock("open").seen().into_iter().map(|s| s.body).filter(|b| b["messages"].is_array()).collect();
    let find = |test: &dyn Fn(&Value) -> bool| seen.iter().find(|b| test(b)).unwrap().clone();
    let plans = find(&|b| has_tool(b, "submit_plan"));
    assert!(asked(&plans).contains(RULE), "whoever plans has read it: {plans}");
    let works = find(&|b| part(&asked(b)).is_some());
    let goal = works["messages"].to_string();
    assert!(
        goal.contains("The user calls the skill \\\"style\\\" for this. use_skill shows its instructions."),
        "{goal}"
    );
    assert!(has_tool(&works, USE) && !goal.contains(RULE));
    let read = find(&|b| part(&asked(b)).is_some() && results(b) == 1);
    assert!(read["messages"].to_string().contains(RULE));
    let tells = find(&|b| asked(b).contains("A team of agents worked on this goal"));
    assert!(asked(&tells).contains(RULE), "it can also say how the answer has to look: {tells}");
}

#[tokio::test]
async fn whoever_plans_works_checks_or_has_an_opinion_can_read_skills() {
    let lab = three_lines().await;
    let runs = lab.runs();
    let scope = lab.project(&[], "WORKSPACE_WRITE");
    let words = |t: &str| Some(t.to_string());
    let tea = Input { name: words("tea"), about: words("Brews tea"), text: words("Boil it."), by_hand: None };
    lab.skills.save(None, &tea).unwrap();
    for on in [true, false] {
        // It is a tool like others: the user can switch it off. Then nobody hears of any skills.
        lab.settings.change(|s| s.tools.off = if on { vec![] } else { vec![USE.into()] }).unwrap();
        for mode in [Mode::DeepWork, Mode::Consensus] {
            let part = if on { "a" } else { "b" };
            for m in ["one", "two", "three"] {
                let mut plays = team(vec![step(part, "coder", &[], &format!("{part}.txt"))], vec![]);
                lab.mock(m).thinks(move |body| plays(body).or(Some(Reply::Text("Seven.".into()))));
            }
            let run = ended(&runs, &runs.ask(&ask(&scope, mode, "Build it")).unwrap().id).await;
            assert_eq!(run.status, RunStatus::Completed, "{:?}", runs.detail(&run.id));
        }
    }
    let sent: Vec<Value> = ["one", "two", "three"].iter().flat_map(|m| lab.mock(m).seen()).map(|s| s.body).collect();
    let knows = |b: &Value| (has_tool(b, USE), b["messages"][0].to_string().contains("- tea: Brews tea"));
    let of = |test: &dyn Fn(&Value) -> bool| -> Vec<(bool, bool)> {
        let mut all: Vec<_> = sent.iter().filter(|b| b["tools"].is_array() && test(b)).map(knows).collect();
        all.sort();
        all
    };
    let (yes, no) = ((true, true), (false, false));
    assert_eq!(of(&|b| has_tool(b, "submit_plan")), [no, yes]);
    assert_eq!(of(&|b| has_tool(b, "submit_review")), [no, yes]);
    let works = of(&|b| part(&asked(b)).is_some());
    assert!(works.contains(&yes) && works.contains(&no) && works.iter().all(|w| [yes, no].contains(w)), "{works:?}");
    let speaks = of(&|b| part(&asked(b)).is_none() && !has_tool(b, "submit_plan") && !has_tool(b, "submit_review"));
    assert!(speaks.iter().filter(|s| **s == yes).count() == 3, "each of the three opinions: {speaks:?}");
    assert!(speaks.iter().all(|s| [yes, no].contains(s)), "{speaks:?}");
}

#[tokio::test]
async fn a_team_works_side_by_side_and_asks_once() {
    let lab = three_lines().await;
    let runs = lab.runs();
    let scope = lab.project(&[("old.txt", "old\n")], "ASK_BEFORE_WRITE");
    let plan = || {
        vec![
            step("api", "coder", &[], "api.txt"),
            step("ui", "coder", &[], "ui.txt"),
            step("docs", "documenter", &["api", "ui"], "docs.txt"),
        ]
    };
    for m in ["one", "two", "three"] {
        lab.mock(m).thinks(team(plan(), vec![]));
    }
    let id = runs.ask(&ask(&scope, Mode::DeepWork, "Build all three parts")).unwrap().id;
    let q = question(&lab).await;
    assert_eq!(
        (q.question.tool.as_str(), runs.get(&id).unwrap().status),
        ("apply_changes", RunStatus::WaitingForApproval)
    );
    assert_eq!(q.question.details["files"].as_array().unwrap().len(), 3);
    assert!(q.question.details["files"][0]["diff"].as_str().unwrap().contains("+made by api"));
    assert!(lab.file("api.txt").starts_with('('), "nothing reaches the project before the yes");
    yes(&lab, &q, true);
    let run = ended(&runs, &id).await;
    assert_eq!((run.status, run.result["applied"].as_bool()), (RunStatus::Completed, Some(true)), "{run:?}");
    assert_eq!((lab.file("docs.txt").as_str(), lab.file("old.txt").as_str()), ("made by docs\n", "old\n"));
    assert_eq!(last_answer(&lab, &run), "Everything is done.");
    assert!(!lab.folder.join("copies").join(&id).exists(), "the copy is gone");

    let tasks = runs.tasks.of_run(&id).unwrap();
    let t = |key: &str| tasks.iter().find(|t| t.key == key).unwrap();
    assert!(t("api").started_at < t("ui").completed_at && t("ui").started_at < t("api").completed_at, "side by side");
    assert!(t("docs").started_at >= t("api").completed_at.max(t("ui").completed_at));
    let seen: Vec<_> =
        ["one", "two", "three"].iter().flat_map(|m| lab.mock(m).seen()).filter(|s| s.path.contains("chat")).collect();
    let docs = seen.iter().map(|s| asked(&s.body)).find(|t| part(t).as_deref() == Some("docs")).unwrap();
    assert!(docs.contains("Report of api.") && docs.contains("Report of ui."), "{docs}");
    let (reads, reads_on): (Vec<_>, Vec<_>) = ["read_file", crate::results::READ_ON]
        .map(|tool| seen.iter().filter(|s| has_tool(&s.body, tool)).map(|s| asked(&s.body)).collect::<Vec<_>>())
        .into();
    assert!(!reads.is_empty() && reads == reads_on, "planning and checking, too: {reads_on:?}");
    // Another line of models does the check than the ones that did the work.
    let who = |key: &str| t(key).output.clone().unwrap().lineage;
    assert!(
        ![who("api"), who("ui"), who("docs")].contains(&who("~check1"))
            || seen.iter().map(|s| s.model().to_string()).collect::<BTreeSet<_>>().len() == 1
    );
    // All of it can be taken back with one click.
    let exec = lab.toolbox.executions(&id).unwrap().into_iter().find(|e| e["tool"] == "apply_changes").unwrap();
    assert_eq!(lab.toolbox.undo(exec["id"].as_str().unwrap(), scope.workspace.as_ref().unwrap()).unwrap().len(), 3);
    assert!(lab.file("api.txt").starts_with('('));
    assert_eq!(lab.shelf.of_run(&id).unwrap().iter().filter(|a| a.name == "changes.patch").count(), 1);
}

#[tokio::test]
async fn a_project_that_may_work_alone_is_tested_and_changed_without_a_question() {
    let lab = three_lines().await;
    let runs = lab.runs();
    let scope = lab.project(&[("all.js", "console.log('all is well')")], "APPROVED_AUTOMATION");
    let settings = serde_json::json!({ "commands": { "test": ["node", "all.js"] } }).as_object().cloned();
    let input = crate::projects::ProjectInput { settings, ..Default::default() };
    lab.projects.change(&scope.project.as_ref().unwrap().id, &input).unwrap();
    for m in ["one", "two", "three"] {
        lab.mock(m).thinks(team(vec![step("a", "coder", &[], "a.txt")], vec![]));
    }
    let run = ended(&runs, &runs.ask(&ask(&scope, Mode::DeepWork, "Write the file a.txt")).unwrap().id).await;
    assert_eq!((run.status, lab.file("a.txt").as_str()), (RunStatus::Completed, "made by a\n"), "{run:?}");
    let done = lab.toolbox.executions(&run.id).unwrap();
    let tests = done.iter().find(|e| e["tool"] == "run_tests").unwrap();
    assert_eq!(tests["status"], "SUCCEEDED");
    assert!(done.iter().all(|e| e["approval_id"].is_null()), "nobody was asked");
}

#[tokio::test]
async fn a_team_that_deletes_asks_even_where_it_may_change_files() {
    let lab = three_lines().await;
    let runs = lab.runs();
    let scope = lab.project(&[("old.txt", "old\n")], "WORKSPACE_WRITE");
    for m in ["one", "two", "three"] {
        let mut rest = team(vec![step("a", "coder", &[], "old.txt")], vec![]);
        lab.mock(m).thinks(move |body| {
            if part(&asked(body)).is_some() && results(body) == 0 && has_tool(body, "delete_file") {
                return Some(use_tool("delete_file", json!({ "path": "old.txt" })));
            }
            rest(body)
        });
    }
    let id = runs.ask(&ask(&scope, Mode::DeepWork, "Remove the file old.txt")).unwrap().id;
    let q = question(&lab).await;
    assert_eq!(q.question.tool, "apply_changes");
    assert!(q.question.why.contains("Deletes from the project: old.txt."), "{}", q.question.why);
    assert!(!q.question.can_remember, "it is asked every time");
    assert_eq!(lab.file("old.txt"), "old\n");
    yes(&lab, &q, true);
    assert_eq!(ended(&runs, &id).await.status, RunStatus::Completed);
    assert!(!lab.folder.join("project/old.txt").exists());
}

#[tokio::test]
async fn two_tasks_for_one_file_wait_for_each_other_whatever_they_call_it() {
    let lab = three_lines().await;
    let runs = lab.runs();
    let scope = lab.project(&[("shared.txt", "both\n")], "WORKSPACE_WRITE");
    let plan = || vec![step("a", "coder", &[], "shared.txt"), step("b", "coder", &[], "./docs/../shared.txt")];
    for m in ["one", "two", "three"] {
        lab.mock(m).thinks(team(plan(), vec![]));
    }
    let run = ended(&runs, &runs.ask(&ask(&scope, Mode::DeepWork, "Do both parts of it")).unwrap().id).await;
    assert_eq!(run.status, RunStatus::Completed, "{run:?}");
    let tasks = runs.tasks.of_run(&run.id).unwrap();
    let t = |key: &str| tasks.iter().find(|t| t.key == key).unwrap();
    assert_eq!(t("b").spec.files, ["shared.txt"]);
    assert!(t("b").started_at >= t("a").completed_at, "never both at once");
}

#[tokio::test]
async fn a_no_keeps_the_project_as_it_is_and_the_work_too() {
    let lab = three_lines().await;
    let runs = lab.runs();
    let scope = lab.project(&[("a.txt", "one\n")], "ASK_BEFORE_WRITE");
    for m in ["one", "two", "three"] {
        lab.mock(m).thinks(team(vec![step("a", "coder", &[], "a.txt")], vec![]));
    }
    let id = runs.ask(&ask(&scope, Mode::DeepWork, "Change the file a.txt")).unwrap().id;
    yes(&lab, &question(&lab).await, false);
    let run = ended(&runs, &id).await;
    assert_eq!((run.status, run.result["applied"].as_bool()), (RunStatus::PartiallyCompleted, Some(false)));
    assert_eq!(lab.file("a.txt"), "one\n");
    assert!(lab.folder.join("copies").join(&id).is_dir());
    let before = lab.mock("one").seen().len() + lab.mock("two").seen().len() + lab.mock("three").seen().len();

    // Meanwhile the user changes the same file. Going on asks again, and says so.
    std::fs::write(lab.folder.join("project/a.txt"), "changed by me\n").unwrap();
    runs.resume(&id).unwrap();
    let q = question(&lab).await;
    assert!(q.question.why.contains("a.txt"), "{:?}", q.question.why);
    yes(&lab, &q, true);
    let run = ended(&runs, &id).await;
    assert_eq!((run.status, lab.file("a.txt").as_str()), (RunStatus::Completed, "made by a\n"));
    let after = lab.mock("one").seen().len() + lab.mock("two").seen().len() + lab.mock("three").seen().len();
    assert_eq!(
        after - before,
        1,
        "only the last answer is written again: {}",
        serde_json::to_string_pretty(&runs.detail(&id).unwrap()["requests"]).unwrap()
    );
}

#[tokio::test]
async fn a_file_changed_while_the_question_is_open_is_asked_about_again() {
    let lab = three_lines().await;
    let runs = lab.runs();
    let scope = lab.project(&[("a.txt", "one\n")], "ASK_BEFORE_WRITE");
    for m in ["one", "two", "three"] {
        lab.mock(m).thinks(team(vec![step("a", "coder", &[], "a.txt")], vec![]));
    }
    let id = runs.ask(&ask(&scope, Mode::DeepWork, "Change the file a.txt")).unwrap().id;
    let first = question(&lab).await;
    std::fs::write(lab.folder.join("project/a.txt"), "mine\n").unwrap();
    yes(&lab, &first, true);
    let second = question(&lab).await;
    assert!(second.id != first.id && second.question.why.contains("your version would be replaced: a.txt"));
    assert_eq!(lab.file("a.txt"), "mine\n", "the yes was for the file as it was before");
    yes(&lab, &second, true);
    let run = ended(&runs, &id).await;
    assert_eq!((run.status, lab.file("a.txt").as_str()), (RunStatus::Completed, "made by a\n"));
    assert_eq!(lab.shelf.of_run(&id).unwrap().iter().filter(|a| a.name == "changes.patch").count(), 1);
}

#[tokio::test]
async fn the_check_does_not_get_the_text_of_files_with_passwords() {
    let lab = three_lines().await;
    let runs = lab.runs();
    let scope = lab.project(&[], "APPROVED_AUTOMATION");
    for m in ["one", "two", "three"] {
        let mut rest = team(vec![step("a", "coder", &[], ".env"), step("b", "coder", &["a"], "b.txt")], vec![]);
        lab.mock(m).thinks(move |body| {
            if part(&asked(body)).as_deref() == Some("a") && results(body) == 0 && has_tool(body, "write_file") {
                return Some(use_tool("write_file", json!({ "path": ".env", "content": "WORD=plum-tree\n" })));
            }
            rest(body)
        });
    }
    let run = ended(&runs, &runs.ask(&ask(&scope, Mode::DeepWork, "Set the project up")).unwrap().id).await;
    assert_eq!((run.status, lab.file(".env").as_str()), (RunStatus::Completed, "WORD=plum-tree\n"), "{run:?}");
    let seen: Vec<_> = ["one", "two", "three"].iter().flat_map(|m| lab.mock(m).seen()).collect();
    let check = seen.iter().find(|s| has_tool(&s.body, "submit_review")).map(|s| asked(&s.body)).unwrap();
    assert!(check.contains("+made by b") && check.contains(".env") && !check.contains("plum-tree"), "{check}");
}

#[tokio::test]
async fn a_fault_is_found_and_put_right() {
    let lab = three_lines().await;
    let runs = lab.runs();
    let scope = lab.project(&[], "WORKSPACE_WRITE");
    let bad = json!({ "ok": false, "problems": [{ "what": "a.txt says the wrong thing", "how": "Write what was asked for" }] });
    for m in ["one", "two", "three"] {
        let mut play = team(vec![step("a", "coder", &[], "a.txt")], vec![]);
        let bad = bad.clone();
        lab.mock(m).thinks(move |body| {
            let text = asked(body);
            if has_tool(body, "submit_review") {
                let wrong = text.contains("made by a");
                return Some(use_tool(
                    "submit_review",
                    if wrong { bad.clone() } else { json!({ "ok": true, "problems": [] }) },
                ));
            }
            if text.contains("A check found these faults") {
                return Some(if results(body) == 0 {
                    use_tool("write_file", json!({ "path": "a.txt", "content": "right\n" }))
                } else {
                    Reply::Text("Repaired.".into())
                });
            }
            play(body)
        });
    }
    let run = ended(&runs, &runs.ask(&ask(&scope, Mode::DeepWork, "Write the file a.txt")).unwrap().id).await;
    assert_eq!(
        (run.status, lab.file("a.txt").as_str()),
        (RunStatus::Completed, "right\n"),
        "{:?}",
        runs.detail(&run.id)
    );
    let keys: Vec<String> = runs.tasks.of_run(&run.id).unwrap().into_iter().map(|t| t.key).collect();
    assert_eq!(
        keys,
        ["~plan", "a", "~check1", "repair-1", "~check2"],
        "{}",
        serde_json::to_string_pretty(&runs.detail(&run.id).unwrap()["tasks"]).unwrap()
    );
}

#[tokio::test]
async fn when_one_part_fails_the_rest_is_still_told() {
    let lab = Lab::with(&[("one", "alpha")]).await;
    let runs = lab.runs();
    let scope = lab.project(&[], "WORKSPACE_WRITE");
    let plan = vec![
        step("good", "coder", &[], "good.txt"),
        step("bad", "coder", &[], "bad.txt"),
        step("after", "coder", &["bad"], "after.txt"),
    ];
    let mut play = team(plan, vec![]);
    lab.mock("one").thinks(move |body| {
        if part(&asked(body)).as_deref() == Some("bad") {
            Some(Reply::error(400, "This request makes no sense."))
        } else {
            play(body)
        }
    });
    let run = ended(&runs, &runs.ask(&ask(&scope, Mode::DeepWork, "Do three parts")).unwrap().id).await;
    assert_eq!(
        (run.status, lab.file("good.txt").as_str()),
        (RunStatus::PartiallyCompleted, "made by good\n"),
        "{:?}",
        runs.detail(&run.id)
    );
    let tasks = runs.tasks.of_run(&run.id).unwrap();
    let state = |key: &str| tasks.iter().find(|t| t.key == key).unwrap().status;
    assert_eq!(
        (state("good"), state("bad"), state("after")),
        (TaskStatus::Completed, TaskStatus::Failed, TaskStatus::Cancelled)
    );
    let told =
        lab.mock("one").seen().iter().map(|s| asked(&s.body)).find(|t| t.contains("A team of agents worked")).unwrap();
    assert!(told.contains("makes no sense"), "the last answer knows what went wrong: {told}");
}

#[tokio::test]
async fn the_agent_in_the_chat_can_call_for_help() {
    let lab = three_lines().await;
    let runs = lab.runs();
    let scope = lab.project(&[], "WORKSPACE_WRITE");
    let one = |key: &str| json!({ "role": "coder", "title": format!("Part {key}"), "objective": format!("Do the part called {key}."), "files": [format!("{key}.txt")] });
    for m in ["one", "two", "three"] {
        let tasks = json!({ "tasks": [one("left"), one("right")] });
        let mut play = team(vec![], vec![]);
        lab.mock(m).thinks(move |body| {
            if part(&asked(body)).is_some() {
                return play(body);
            }
            Some(if results(body) == 0 {
                use_tool("delegate_parallel", tasks.clone())
            } else {
                Reply::Text("Both sides are done.".into())
            })
        });
    }
    let run =
        ended(&runs, &runs.ask(&ask(&scope, Mode::Coding, "Use agents to write left.txt and right.txt")).unwrap().id)
            .await;
    assert_eq!(
        (run.status, lab.file("left.txt").as_str()),
        (RunStatus::Completed, "made by left\n"),
        "{:?}",
        runs.detail(&run.id)
    );
    assert_eq!(
        (lab.file("right.txt").as_str(), last_answer(&lab, &run).as_str()),
        ("made by right\n", "Both sides are done.")
    );
    let all = lab.chats.messages(run.conversation_id.as_ref().unwrap(), None, 100).unwrap();
    let back = all.iter().find(|m| m.message.role == Role::Tool).unwrap().message.text();
    assert!(back.contains("Report of left.") && back.contains("Report of right."), "{back}");
    assert_eq!(runs.tasks.of_run(&run.id).unwrap().iter().filter(|t| t.depth == 1).count(), 2);
}

#[tokio::test]
async fn teams_and_helpers_keep_to_the_model_the_user_picked() {
    let lab = three_lines().await;
    let runs = lab.runs();
    let scope = lab.project(&[], "WORKSPACE_WRITE");
    let options = Options { route_id: Some(lab.route_id("two", "beta")), ..Default::default() };
    let others = |lab: &Lab| {
        ["one", "three"].iter().flat_map(|m| lab.mock(m).seen()).filter(|s| s.path.contains("chat")).count()
    };
    // A planned team, with its plan, its check and its last answer.
    lab.mock("two").thinks(team(vec![step("a", "coder", &[], "a.txt"), step("b", "coder", &[], "b.txt")], vec![]));
    let order = Ask { options: options.clone(), ..ask(&scope, Mode::DeepWork, "Build both parts") };
    let run = ended(&runs, &runs.ask(&order).unwrap().id).await;
    assert_eq!((run.status, lab.file("b.txt").as_str()), (RunStatus::Completed, "made by b\n"), "{run:?}");
    assert_eq!(others(&lab), 0);

    // An agent in the chat that calls for help.
    let help = json!({ "role": "coder", "title": "Part left", "objective": "Do the part called left.", "files": ["left.txt"] });
    let mut play = team(vec![], vec![]);
    lab.mock("two").thinks(move |body| match (part(&asked(body)), results(body)) {
        (Some(_), _) => play(body),
        (None, 0) => Some(use_tool("delegate_task", help.clone())),
        _ => Some(Reply::Text("It is done.".into())),
    });
    let order = Ask { options, ..ask(&scope, Mode::Coding, "Use an agent to write left.txt") };
    let run = ended(&runs, &runs.ask(&order).unwrap().id).await;
    assert_eq!((run.status, lab.file("left.txt").as_str()), (RunStatus::Completed, "made by left\n"), "{run:?}");
    assert_eq!(others(&lab), 0);
}

#[tokio::test]
async fn helpers_call_helpers_only_as_deep_as_the_user_allows() {
    let lab = three_lines().await;
    lab.settings.change(|s| s.agents.depth = 1).unwrap();
    let runs = lab.runs();
    let task = json!({ "role": "coder", "title": "Part deep", "objective": "Do the part called deep." });
    for m in ["one", "two", "three"] {
        let task = task.clone();
        lab.mock(m).thinks(move |body| {
            let helper = part(&asked(body)).is_some();
            Some(match (helper, results(body)) {
                // The helper is not offered the tool and tries it anyway.
                (_, 0) => use_tool("delegate_task", task.clone()),
                (true, _) => Reply::Text("Report of deep.".into()),
                (false, _) => Reply::Text("Done.".into()),
            })
        });
    }
    let run = ended(
        &runs,
        &runs
            .ask(&Ask { text: "Use agents for this".into(), mode: Some(Mode::Smart), ..Default::default() })
            .unwrap()
            .id,
    )
    .await;
    assert_eq!(run.status, RunStatus::Completed, "{run:?}");
    assert_eq!(runs.tasks.of_run(&run.id).unwrap().len(), 1, "nobody was called at the second level");
    let seen: Vec<_> =
        ["one", "two", "three"].iter().flat_map(|m| lab.mock(m).seen()).filter(|s| s.path.contains("chat")).collect();
    for s in &seen {
        assert_eq!(has_tool(&s.body, "delegate_task"), part(&asked(&s.body)).is_none());
    }
    assert!(seen.iter().any(|s| part(&asked(&s.body)).is_some()));
}

#[tokio::test]
async fn stop_reaches_every_agent_of_a_team() {
    let lab = three_lines().await;
    let runs = lab.runs();
    let scope = lab.project(&[("old.txt", "old\n")], "WORKSPACE_WRITE");
    for m in ["one", "two", "three"] {
        let mut play = team(
            vec![
                step("api", "coder", &[], "api.txt"),
                step("ui", "coder", &[], "ui.txt"),
                step("docs", "documenter", &["api"], "docs.txt"),
            ],
            vec![],
        );
        lab.mock(m).thinks(move |body| {
            if part(&asked(body)).is_some() { Some(Reply::Hang("I begin ".into())) } else { play(body) }
        });
    }
    let id = runs.ask(&ask(&scope, Mode::DeepWork, "Build all three parts")).unwrap().id;
    let working = |id: &str| runs.tasks.of_run(id).unwrap().iter().filter(|t| t.status == TaskStatus::Running).count();
    for _ in 0..1_000 {
        if working(&id) == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(working(&id), 2, "{:?}", runs.detail(&id));
    runs.stop(&id).unwrap();
    let run = ended(&runs, &id).await;
    assert_eq!(run.status, RunStatus::Cancelled);
    // The plan itself was finished before.
    let tasks = runs.tasks.of_run(&id).unwrap();
    let states: Vec<_> = tasks.iter().filter(|t| !t.key.starts_with('~')).map(|t| t.status).collect();
    assert_eq!(states, [TaskStatus::Cancelled; 3]);
    assert!(lab.file("api.txt").starts_with('('), "nothing reached the project");
    // Every place at a provider is free again.
    for m in ["one", "two", "three"] {
        let levels = lab.quotas.account_levels(lab.account(m)).unwrap();
        assert!(levels.iter().all(|l| l.held == 0.0), "{levels:?}");
    }
}

#[tokio::test]
async fn a_task_in_the_background_ends_with_its_run() {
    let lab = three_lines().await;
    let runs = lab.runs();
    let task =
        json!({ "role": "thinker", "title": "Part long", "objective": "Think for a long time.", "background": true });
    for m in ["one", "two", "three"] {
        let task = task.clone();
        lab.mock(m).thinks(move |body| {
            Some(match (part(&asked(body)), results(body)) {
                (Some(_), _) => Reply::Hang("I begin ".into()),
                (None, 0) => use_tool("delegate_task", task.clone()),
                // By now the helper is at work.
                _ => Reply::Late(Duration::from_millis(300), Box::new(Reply::Text("I do not need it.".into()))),
            })
        });
    }
    let order = Ask { text: "Use an agent for this".into(), mode: Some(Mode::Smart), ..Default::default() };
    let run = ended(&runs, &runs.ask(&order).unwrap().id).await;
    assert_eq!(run.status, RunStatus::Completed, "{run:?}");
    let states: Vec<_> = runs.tasks.of_run(&run.id).unwrap().iter().map(|t| t.status).collect();
    assert_eq!(states, [TaskStatus::Cancelled]);
    // Its request ends as well, and the place at the provider is free again.
    let free = |m: &str| lab.quotas.account_levels(lab.account(m)).unwrap().iter().all(|l| l.held == 0.0);
    for _ in 0..300 {
        if ["one", "two", "three"].iter().all(|m| free(m)) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("it is still at work");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_helpers_page_is_closed_when_its_task_is_done() {
    let Some(program) = browser() else { return };
    let lab = three_lines().await;
    let host = site("<title>Shop</title><p>Tea").await;
    lab.settings.change(|s| (s.tools.browser, s.tools.hosts) = (program, vec![host.clone()])).unwrap();
    let runs = lab.runs();
    let task = json!({ "role": "tester", "title": "Part shop", "objective": "Look at the shop in the browser." });
    for m in ["one", "two", "three"] {
        let (task, url) = (task.clone(), format!("http://{host}/"));
        lab.mock(m).thinks(move |body| {
            Some(match (part(&asked(body)), results(body)) {
                (Some(_), 0) => use_tool("browser_open", json!({ "url": url })),
                (Some(_), _) => {
                    Reply::Text(if body.to_string().contains("Page: Shop") { "It is open." } else { "Closed." }.into())
                }
                (None, 0) => use_tool("delegate_task", task.clone()),
                // The run itself goes on.
                _ => Reply::Hang("So far ".into()),
            })
        });
    }
    let order = Ask { text: "Use an agent for this".into(), mode: Some(Mode::Smart), ..Default::default() };
    let id = runs.ask(&order).unwrap().id;
    let done = || runs.tasks.of_run(&id).unwrap().into_iter().find(|t| t.status.is_final());
    for _ in 0..3_000 {
        if done().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let task = done().unwrap_or_else(|| panic!("{:?}", runs.detail(&id)));
    assert_eq!(task.output.as_ref().map(|o| o.report.as_str()), Some("It is open."), "{task:?}");
    assert!(runs.at_work() == 1 && lab.toolbox.browsers.hold(&id, &task.id).is_none());
    runs.stop(&id).unwrap();
    ended(&runs, &id).await;
}

#[tokio::test]
async fn several_opinions_become_one_answer() {
    let lab = three_lines().await;
    let runs = lab.runs();
    for (m, says) in [("one", "It is seven."), ("two", "It is eight."), ("three", "It is seven, because.")] {
        lab.mock(m).thinks(move |body| {
            let text = asked(body);
            Some(Reply::Text(if text.contains("Several models answered") {
                "Seven, because.".into()
            } else {
                says.to_string()
            }))
        });
    }
    let run = ended(
        &runs,
        &runs
            .ask(&Ask { text: "How many are there really?".into(), mode: Some(Mode::Consensus), ..Default::default() })
            .unwrap()
            .id,
    )
    .await;
    assert_eq!(
        (run.status, last_answer(&lab, &run).as_str()),
        (RunStatus::Completed, "Seven, because."),
        "{:?}",
        runs.detail(&run.id)
    );
    let judge = ["one", "two", "three"]
        .iter()
        .flat_map(|m| lab.mock(m).seen())
        .map(|s| s.body)
        .filter(|b| b["messages"].is_array())
        .map(|b| asked(&b))
        .find(|t| t.contains("Several models"))
        .unwrap();
    assert!(judge.contains("### Answer C") && judge.contains("It is eight."), "{judge}");
    assert!(!judge.contains("alpha") && !judge.contains("beta"), "names would sway the judge");
    assert_eq!(run.result["voices"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn one_line_of_models_is_one_opinion_and_says_so() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let runs = lab.runs();
    lab.mock("open").thinks(|_| Some(Reply::Text("Only me.".into())));
    let run = ended(
        &runs,
        &runs.ask(&Ask { text: "Is it true?".into(), mode: Some(Mode::Consensus), ..Default::default() }).unwrap().id,
    )
    .await;
    assert_eq!(
        (run.status, last_answer(&lab, &run).as_str(), lab.mock("open").calls_to("alpha")),
        (RunStatus::Completed, "Only me.", 1)
    );
    let events = lab.hub.history(&run.id, 0).unwrap();
    assert!(events.iter().any(|e| matches!(&e.event, RunEvent::Warning { code, .. } if code == "one_voice")));
}

#[tokio::test]
async fn a_plan_can_be_seen_and_refused_first() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    lab.settings.change(|s| s.agents.approve_plan = true).unwrap();
    let runs = lab.runs();
    lab.mock("open").thinks(team(vec![step("a", "thinker", &[], "")], vec![]));
    let new = || Ask { text: "Think about something hard".into(), mode: Some(Mode::DeepWork), ..Default::default() };
    let id = runs.ask(&new()).unwrap().id;
    let q = question(&lab).await;
    assert_eq!(q.question.details["tasks"][0]["key"], "a");
    yes(&lab, &q, false);
    let run = ended(&runs, &id).await;
    assert!(last_answer(&lab, &run).contains("did not want this plan"));
    let id = runs.ask(&new()).unwrap().id;
    yes(&lab, &question(&lab).await, true);
    assert_eq!(last_answer(&lab, &ended(&runs, &id).await), "Everything is done.");
}

#[tokio::test]
async fn models_without_tools_can_still_plan() {
    let mut lab = Lab::empty();
    lab.add("plain", DAILY, "", vec![listed("alpha", 32_000, "response_format structured_outputs")]).await;
    let runs = lab.runs();
    lab.mock("plain").thinks(|body| {
        let text = asked(body);
        let form = &body["response_format"]["json_schema"]["schema"]["properties"];
        Some(Reply::Text(if form["tasks"].is_object() {
            json!({ "summary": "s", "tasks": [step("a", "thinker", &[], ""), step("b", "thinker", &[], "")] })
                .to_string()
        } else if form["problems"].is_object() {
            json!({ "ok": true, "problems": [] }).to_string()
        } else if text.contains("A team of agents") {
            "The end.".into()
        } else {
            format!("Report of {}.", part(&text).unwrap_or_default())
        }))
    });
    let run = ended(
        &runs,
        &runs
            .ask(&Ask { text: "Think about two things".into(), mode: Some(Mode::DeepWork), ..Default::default() })
            .unwrap()
            .id,
    )
    .await;
    assert_eq!(
        (run.status, last_answer(&lab, &run).as_str()),
        (RunStatus::Completed, "The end."),
        "{:?}",
        runs.detail(&run.id)
    );
}

#[tokio::test]
async fn practice_mode_shows_the_whole_way() {
    let lab = Lab::empty();
    let mock = mock::Mock::start(Duration::ZERO).await.unwrap();
    lab.registry.add_practice(&mock.base_url()).unwrap();
    for a in lab.registry.accounts().unwrap() {
        lab.registry.refresh(&a.id).await.unwrap();
    }
    let runs: Arc<Runs> = lab.runs();
    let scope = lab.project(&[("a.txt", "one\n")], "ASK_BEFORE_WRITE");
    let id = runs.ask(&ask(&scope, Mode::DeepWork, "Show me how it works")).unwrap().id;
    yes(&lab, &question(&lab).await, true);
    let run = ended(&runs, &id).await;
    assert_eq!(run.status, RunStatus::Completed, "{:?}", runs.detail(&id));
    assert!(lab.file("practice-note.md").contains("written in practice mode"));
    let all = lab.chats.messages(run.conversation_id.as_ref().unwrap(), None, 100).unwrap();
    assert!(all.last().unwrap().simulated, "it says that no model wrote this");
}
