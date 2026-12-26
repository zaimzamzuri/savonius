use crate::approvals::{Approval, Remember, Verdict};
use crate::local_models::StandIn;
use crate::runs::Ask;
use crate::testkit::{DAILY, Lab, ended, has_tool, listed, question, results, use_tool, yes};
use crate::toolbox::{Done, Scope};
use domain::chat::ToolCall;
use domain::clock::{MINUTE, ManualClock, SystemClock};
use domain::ids::new_id;
use domain::task::{ExecutionStatus, Mode};
use mock::Reply;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tools::Failure;
use tools::admin::{Helper, NAME, serve};
use tools::permission::{PermissionMode, Rule, Say};
use tools::process::Launch;

/// Windows and its question, played here. It counts how often it was asked, and says yes or no.
fn windows(asked: &Arc<AtomicU32>, says_yes: bool) -> StandIn {
    let asked = asked.clone();
    let start = move || {
        asked.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            if !says_yes {
                return Err(Failure::refused("Windows asked for administrator rights and got no yes."));
            }
            let (ours, theirs) = tokio::io::duplex(4096);
            tokio::spawn(serve(theirs, true));
            Helper::over(ours, None).await
        }) as crate::admin::Starting
    };
    StandIn { admin: Some(Arc::new(start)), ..Default::default() }
}

fn lab(says_yes: bool) -> (Lab, Arc<AtomicU32>) {
    let asked = Arc::<AtomicU32>::default();
    (Lab::built(Arc::new(SystemClock), windows(&asked, says_yes)), asked)
}

fn order(args: Value) -> ToolCall {
    ToolCall { id: new_id("call"), name: NAME.into(), arguments: args.to_string() }
}

/// Prints a word.
fn echo(word: &str) -> Value {
    if cfg!(windows) {
        json!({ "program": "cmd", "args": ["/c", "echo", word] })
    } else {
        json!({ "program": "echo", "args": [word] })
    }
}

/// The script "do.cmd" of the project, and the command that runs it.
const SCRIPT: &str = "echo from the script\n";
fn script() -> Value {
    if cfg!(windows) {
        json!({ "program": "cmd", "args": ["/c", "do.cmd"] })
    } else {
        json!({ "program": "sh", "args": ["do.cmd"] })
    }
}

fn offers(lab: &Lab, scope: &Scope) -> bool {
    lab.toolbox.offers(scope).iter().any(|o| o.name == NAME)
}

/// Makes a call and answers its question. `between` happens while it is open.
async fn call(lab: &Lab, scope: &Scope, args: Value, says: bool, between: impl FnOnce(&Lab)) -> (Done, Approval) {
    let order = order(args);
    tokio::join!(lab.toolbox.call(&order, scope), async {
        let asked = question(&lab.desk).await;
        between(lab);
        yes(&lab.desk, &asked, says);
        asked
    })
}

#[tokio::test]
async fn every_command_is_asked_about_and_windows_asks_once() {
    let (lab, asked) = lab(true);
    // Even where everything else may be done without a question.
    let scope = lab.project(&[], "APPROVED_AUTOMATION");
    let everything = Rule { tool: NAME.into(), subject: None, say: Say::Allow };
    lab.approvals.add_rule(&everything, None, None, None).unwrap();
    let chat = scope.conversation_id.clone().unwrap();
    assert!(offers(&lab, &scope) && !lab.admin.is_on(&chat));

    let (done, first) = call(&lab, &scope, echo("one"), true, |_| {}).await;
    assert!(done.ok() && done.text.contains("one") && done.text.contains("exit code 0"), "{}", done.text);
    let q = &first.question;
    assert!(!q.can_remember && q.why.contains("everything on this computer"), "{}", q.why);
    assert!(q.summary.contains("with administrator rights"), "{}", q.summary);
    assert_eq!((&q.details["admin"], &q.details["windows_asks"]), (&json!(true), &json!(true)));
    assert_eq!((asked.load(Ordering::SeqCst), lab.admin.is_on(&chat)), (1, true));

    // A yes that wants to last is only for this one time.
    let args = order(echo("two"));
    let (done, second) = tokio::join!(lab.toolbox.call(&args, &scope), async {
        let asked = question(&lab.desk).await;
        lab.approvals
            .resolve(&asked.id, Verdict { yes: true, remember: Remember::Everywhere, ..Default::default() })
            .unwrap();
        asked
    });
    assert!(done.ok() && second.question.details["windows_asks"] == false);
    let (done, _) = call(&lab, &scope, echo("three"), false, |_| {}).await;
    assert_eq!((done.status, asked.load(Ordering::SeqCst)), (ExecutionStatus::Denied, 1));

    // Another chat has none of it.
    let other = Scope { conversation_id: Some(lab.conversation(None)), ..scope.clone() };
    let (done, third) = call(&lab, &other, echo("four"), true, |_| {}).await;
    assert!(done.ok() && third.question.details["windows_asks"] == true);
    assert_eq!((asked.load(Ordering::SeqCst), lab.admin.view().on.len()), (2, 2));
    // What the user never allows is not even asked about.
    let never = Rule { say: Say::Deny, ..everything };
    lab.approvals.add_rule(&never, None, None, None).unwrap();
    assert_eq!(lab.toolbox.call(&order(echo("five")), &scope).await.status, ExecutionStatus::Denied);
    let written: Vec<String> = lab
        .db
        .read(|c| {
            let mut s = c.prepare("SELECT kind FROM audit WHERE kind LIKE 'admin%'")?;
            Ok(s.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
        })
        .unwrap();
    assert_eq!(written, ["admin_on", "admin_on"]);
}

#[tokio::test]
async fn only_the_agent_of_a_chat_can_ask_for_them() {
    let (lab, asked) = lab(true);
    let scope = lab.project(&[], "WORKSPACE_WRITE");
    let chat = scope.conversation_id.clone().unwrap();
    let mut read_only = scope.project.as_deref().unwrap().clone();
    read_only.permission_mode = PermissionMode::ReadOnly;
    let without = [
        Scope { alone: true, ..scope.clone() },
        Scope { away: true, ..scope.clone() },
        Scope { planned: true, ..scope.clone() },
        Scope { copy: true, ..scope.clone() },
        Scope { depth: 1, ..scope.clone() },
        Scope { conversation_id: None, ..scope.clone() },
        Scope { workspace: None, project: None, ..scope.clone() },
        Scope { project: Some(Arc::new(read_only)), ..scope.clone() },
    ];
    let nobody = |lab: &Lab| without.iter().all(|s| !offers(lab, s));
    assert!(offers(&lab, &scope) && nobody(&lab));
    // The user can keep that to themselves. Then the tool is there as soon as they have switched the rights on.
    lab.settings.change(|s| s.tools.admin_ask = false).unwrap();
    assert!(!offers(&lab, &scope));
    assert_eq!(lab.toolbox.call(&order(echo("x")), &scope).await.status, ExecutionStatus::Failed);
    lab.admin.begin(&chat).await.unwrap();
    assert!(offers(&lab, &scope) && nobody(&lab));
    lab.admin.end(&chat, "");
    assert!(!offers(&lab, &scope));
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    // Where Windows cannot be asked there is no such tool, and nothing that could be switched on.
    let plain = Lab::empty();
    if !tools::admin::can_ask() {
        assert!(!offers(&plain, &plain.project(&[], "WORKSPACE_WRITE")));
        assert!(plain.admin.begin("x").await.is_err() && plain.admin.view().here != "ask");
    }
}

#[tokio::test]
async fn a_no_to_windows_is_a_no() {
    let (lab, asked) = lab(false);
    let scope = lab.project(&[], "ASK_BEFORE_WRITE");
    let (done, _) = call(&lab, &scope, echo("one"), true, |_| {}).await;
    assert_eq!(done.status, ExecutionStatus::Denied);
    assert!(
        done.text.contains("got no yes") && done.text.contains("Do not ask for these rights again"),
        "{}",
        done.text
    );
    let view = lab.admin.view();
    assert!(view.on.is_empty() && view.asks.is_none() && view.here == "ask");
    // Two chats at once: Windows asks for one after the other, and the window can say for which.
    let both = tokio::join!(lab.admin.begin("a"), lab.admin.begin("b"), async {
        tokio::time::sleep(Duration::from_millis(15)).await;
        lab.admin.view().asks
    });
    assert!(both.0.is_err() && both.1.is_err() && both.2.as_deref() == Some("a"));
    assert_eq!((asked.load(Ordering::SeqCst), lab.admin.view().asks), (3, None));
}

#[tokio::test]
async fn a_script_is_shown_and_only_that_is_run() {
    let (lab, asked) = lab(true);
    let scope = lab.project(&[("do.cmd", SCRIPT)], "WORKSPACE_WRITE");
    let (done, seen) = call(&lab, &scope, script(), true, |_| {}).await;
    assert_eq!(seen.question.details["runs"], json!([{ "path": "do.cmd", "text": SCRIPT, "lines": 1, "cut": false }]));
    assert!(done.ok() && done.text.contains("from the script"), "{}", done.text);
    // Somebody changes it while the user reads.
    let (done, _) = call(&lab, &scope, script(), true, |lab| {
        std::fs::write(lab.folder.join("project").join("do.cmd"), "echo something else\n").unwrap();
    })
    .await;
    assert!(done.status == ExecutionStatus::Failed && done.text.contains("has changed"), "{}", done.text);
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn they_end_with_the_chat_without_use_and_with_the_app() {
    let clock = ManualClock::at(1_700_000_000_000);
    let asked = Arc::<AtomicU32>::default();
    let lab = Lab::built(clock.clone(), windows(&asked, true));
    let scope = lab.project(&[], "WORKSPACE_WRITE");
    let chat = scope.conversation_id.clone().unwrap();
    let helper = lab.admin.begin(&chat).await.unwrap();
    let gone = || async {
        tokio::time::timeout(Duration::from_secs(5), helper.until_ended()).await.expect("the helper is still there")
    };
    clock.advance(59 * MINUTE);
    lab.admin.tidy();
    assert!(lab.admin.is_on(&chat));
    // Using them starts the time anew.
    lab.admin.begin(&chat).await.unwrap();
    clock.advance(59 * MINUTE);
    lab.admin.tidy();
    assert!(lab.admin.is_on(&chat) && lab.admin.view().on[0].since == 1_700_000_000_000);
    clock.advance(MINUTE);
    lab.admin.tidy();
    assert!(!lab.admin.is_on(&chat));
    gone().await;
    // Until the user ends them, if they want that.
    lab.settings.change(|s| s.tools.admin_minutes = 0).unwrap();
    let helper = lab.admin.begin(&chat).await.unwrap();
    clock.advance(10_000 * MINUTE);
    lab.admin.tidy();
    assert!(lab.admin.is_on(&chat));
    lab.forget_conversation(&chat).unwrap();
    assert!(!lab.admin.is_on(&chat));
    tokio::time::timeout(Duration::from_secs(5), helper.until_ended()).await.expect("deleted, and still there");
    // The end of the app is the end of all of them, and the next start knows nothing about it.
    let (a, b) = (lab.admin.begin("a").await.unwrap(), lab.admin.begin("b").await.unwrap());
    lab.admin.close();
    a.until_ended().await;
    b.until_ended().await;
    assert!(lab.admin.view().on.is_empty() && lab.start_again().admin.view().on.is_empty());
}

#[tokio::test]
async fn what_the_app_needs_itself_takes_one_question_and_leaves_no_rights_behind() {
    let print = |word: &str| {
        let order = echo(word);
        let args: Vec<&str> = order["args"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        Launch::new(order["program"].as_str().unwrap().into(), &args, &std::env::temp_dir())
    };
    let (over, asked) = (Arc::new(tokio::sync::Notify::new()), Arc::<AtomicU32>::default());
    let (ended, count) = (over.clone(), asked.clone());
    let start = move || {
        count.fetch_add(1, Ordering::SeqCst);
        let ended = ended.clone();
        Box::pin(async move {
            let (ours, theirs) = tokio::io::duplex(4096);
            tokio::spawn(async move {
                serve(theirs, true).await;
                ended.notify_one();
            });
            Helper::over(ours, None).await
        }) as crate::admin::Starting
    };
    let lab = Lab::built(Arc::new(SystemClock), StandIn { admin: Some(Arc::new(start)), ..Default::default() });
    let done = lab.admin.once(&[print("one"), print("two")]).await.unwrap();
    let said: Vec<_> = done.iter().map(|f| (f.code, f.output.trim())).collect();
    assert_eq!((said, asked.load(Ordering::SeqCst)), (vec![(Some(0), "one"), (Some(0), "two")], 1));
    tokio::time::timeout(Duration::from_secs(5), over.notified()).await.expect("the rights are still there");
    assert!(lab.admin.view().on.is_empty(), "no chat has got them by this");

    let no = self::lab(false).0.admin.once(&[print("one")]).await.err().unwrap();
    assert!(no.message.contains("got no yes"), "{no:?}");
    // Windows itself is never asked by a test.
    #[cfg(not(windows))]
    assert!(Lab::empty().admin.once(&[print("one")]).await.is_err());
}

#[tokio::test]
async fn a_helper_that_is_gone_is_not_shown_as_on() {
    let (lab, _) = lab(true);
    let helper = lab.admin.begin("a").await.unwrap();
    // As if somebody had ended it in the Task Manager.
    helper.end();
    helper.until_ended().await;
    assert!(!lab.admin.is_on("a"));
    for _ in 0..100 {
        let off = "SELECT count(*) FROM audit WHERE kind = 'admin_off'";
        if lab.db.read(|c| Ok(c.query_row(off, [], |r| r.get::<_, i64>(0))?)).unwrap() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(lab.admin.view().on.is_empty());
    assert!(lab.admin.begin("a").await.is_ok() && lab.admin.is_on("a"));
}

#[tokio::test]
async fn a_model_has_the_tool_at_hand_when_it_is_wanted() {
    let asked = Arc::<AtomicU32>::default();
    let mut lab = Lab::built(Arc::new(SystemClock), windows(&asked, true));
    lab.add("open", DAILY, "", vec![listed("alpha", 128_000, "tools response_format structured_outputs")]).await;
    let scope = lab.project(&[], "WORKSPACE_WRITE");
    let runs = lab.runs();
    lab.mock("open").thinks(|body| {
        let go = has_tool(body, NAME) && results(body) == 0;
        Some(if go { use_tool(NAME, echo("done as administrator")) } else { Reply::Text("All right.".into()) })
    });
    let ask = |text: &str| Ask {
        conversation_id: scope.conversation_id.clone(),
        text: text.into(),
        mode: Some(Mode::Smart),
        project_id: scope.project.as_ref().map(|p| p.id.clone()),
        ..Default::default()
    };
    let offered = |lab: &Lab| {
        let seen = lab.mock("open").seen();
        let last = seen.last().unwrap();
        let more = last.body["tools"].as_array().unwrap().iter().any(|t| {
            t["function"]["name"] == "more_tools" && t["function"]["description"].as_str().unwrap().contains("admin:")
        });
        (has_tool(&last.body, NAME), more)
    };
    // It costs nothing where nobody needs it: the model only reads that there is such a group.
    let run = runs.ask(&ask("Tidy up the folder")).unwrap();
    ended(&runs, &run.id).await;
    assert_eq!(offered(&lab), (false, true));
    // With the word in the question it is there, and it does what it says.
    let run = runs.ask(&ask("Open port 8080 in the firewall")).unwrap();
    let open = question(&lab.desk).await;
    yes(&lab.desk, &open, true);
    ended(&runs, &run.id).await;
    let told = lab.mock("open").seen().last().unwrap().body["messages"].to_string();
    assert!(told.contains("done as administrator") && asked.load(Ordering::SeqCst) == 1, "{told}");
}
