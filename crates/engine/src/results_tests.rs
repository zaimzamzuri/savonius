use super::*;
use crate::runs::{Ask, Run, Runs};
use crate::testkit::{self, DAILY, Lab, asked, ended, has_tool, listed, results, use_tool, yes};
use crate::toolbox::{Helper, Work};
use domain::chat::ToolCall;
use domain::task::{Mode, RunStatus};
use mock::Reply;
use std::sync::Arc;

fn read(text: &str, args: Value) -> (String, String) {
    part(text, &args).unwrap()
}

#[test]
fn a_long_text_is_read_page_by_page() {
    let text: String = (1..=5_000).map(|i| format!("entry {i}\n")).collect();
    let (mut start, mut pages, mut all) = (1, 0, Vec::new());
    loop {
        let (what, page) = read(&text, json!({ "start_line": start }));
        assert!(what.starts_with(&format!("Lines {start} to ")) && what.ends_with(" of 5000"), "{what}");
        assert!(page.len() < PAGE + 200, "{}", page.len());
        let page = page.strip_prefix(&format!("{what}:\n")).unwrap();
        pages += 1;
        let Some((lines, more)) = page.split_once("\n[Go on with start_line ") else {
            all.push(page.to_string());
            break;
        };
        all.push(lines.to_string());
        start = more.trim_end_matches(".]").parse().unwrap();
    }
    assert_eq!((pages, all.join("\n").as_str()), (5, text.trim_end()), "nothing is missing and nothing comes twice");
    assert!(part(&text, &json!({ "start_line": 5_001 })).unwrap_err().message.contains("only 5000 lines"));

    // One line without an end, in letters that take two bytes.
    let (what, page) = read(&"ä".repeat(30_000), json!({ "start_line": 75 }));
    assert_eq!((what.as_str(), page.matches('ä').count()), ("Lines 75 to 75 of 75", 400));
    // A page always has something in it, also when there is nothing.
    assert_eq!(read("", json!({})).1, "Lines 1 to 0 of 0:\n");
}

#[test]
fn words_are_found_with_the_lines_they_stand_in() {
    let text: String = (1..=5_000).map(|i| format!("entry {i}\n")).collect();
    let (what, found) = read(&text, json!({ "find": " ENTRY 4321 " }));
    assert_eq!(what, "1 of 5000 lines with \"ENTRY 4321\"");
    assert_eq!(found, format!("{what}:\n4321: entry 4321"));
    let (_, found) = read(&text, json!({ "find": "entry 1", "start_line": 1_000 }));
    assert!(found.starts_with("1000 of 5000 lines with \"entry 1\":\n1000: entry 1000\n"), "{found}");
    assert!(found.ends_with("\n1039: entry 1039\n[There are more. Go on with start_line 1040.]"), "{found}");
    assert_eq!(read(&text, json!({ "find": "tea" })).1, "None of its 5000 lines has these words.");
}

/// A document in the project with so many numbered entries.
fn paper(name: &str, entries: usize) -> String {
    (1..=entries).map(|i| format!("<p>{name} entry {i} of many</p>\n")).collect()
}

fn question(place: &Scope, chat: Option<&str>, text: &str) -> Ask {
    Ask {
        conversation_id: chat.map(Into::into),
        text: text.into(),
        mode: Some(Mode::Smart),
        project_id: place.project.as_ref().map(|p| p.id.clone()),
        ..Default::default()
    }
}

async fn done(runs: &Arc<Runs>, ask: &Ask) -> Run {
    let run = ended(runs, &runs.ask(ask).unwrap().id).await;
    assert_eq!(run.status, RunStatus::Completed, "{:?}", runs.detail(&run.id));
    run
}

/// What the tools have said in a request, one after the other.
fn told(body: &Value) -> Vec<String> {
    let all = body["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool");
    all.map(|m| m["content"].as_str().unwrap().to_string()).collect()
}

/// The id that stands below a result.
fn id_in(text: &str) -> String {
    text.split_once("read_result with the id ").map(|(_, t)| t.chars().take(8).collect()).unwrap_or_default()
}

#[tokio::test]
async fn a_model_reads_on_in_a_result_instead_of_doing_it_again() {
    let mut lab = Lab::empty();
    lab.add("open", DAILY, "", vec![listed("alpha", 128_000, "tools")]).await;
    let place = lab.project(&[("rice.html", &paper("rice", 600))], "WORKSPACE_WRITE");
    let runs = lab.runs();
    let list = "for (let i = 1; i <= 5000; i++) console.log(`tea entry ${i} of many`)";
    lab.mock("open").thinks(move |body| {
        Some(match results(body) {
            0 => use_tool("run_command", json!({ "program": "node", "args": ["-e", list], "timeout_seconds": 60 })),
            1 => use_tool(READ_ON, json!({ "id": id_in(&told(body)[0]), "find": "tea entry 2500 " })),
            2 => use_tool("extract_text", json!({ "path": "rice.html" })),
            _ => Reply::Text("Read.".into()),
        })
    });
    let run = runs.ask(&question(&place, None, "What do the lists say?")).unwrap();
    yes(&lab, &testkit::question(&lab).await, true);
    let run = ended(&runs, &run.id).await;
    let chat = run.conversation_id.as_deref().unwrap();
    let seen = lab.mock("open").seen();
    assert!(has_tool(&seen[0].body, READ_ON));
    let all = told(&seen.last().unwrap().body);
    assert!(all[0].contains("left out here") && !all[0].contains("entry 2500 ") && !id_in(&all[0]).is_empty());
    assert!(all[1].ends_with(": tea entry 2500 of many"), "{}", all[1]);
    assert!(all[2].contains("rice entry 300 ") && id_in(&all[2]).is_empty(), "this one was told whole");

    // With the next question both have become short, and both can still be read.
    lab.mock("open").thinks(|body| {
        let all = told(body);
        let old = all.len() - results(body);
        let look = |at: usize, words: &str| use_tool(READ_ON, json!({ "id": id_in(&all[at]), "find": words }));
        Some(match results(body) {
            0 => look(old - 3, "tea entry 2501 "),
            1 => look(old - 1, "rice entry 300 "),
            _ => Reply::Text("Read again.".into()),
        })
    });
    done(&runs, &question(&place, Some(chat), "And what else do the lists say?")).await;
    let all = told(&lab.mock("open").seen().last().unwrap().body);
    assert!(all[2].len() < 2_200 && !all[2].contains("rice entry 300 "), "{}", all[2]);
    assert!(all[3].ends_with(": tea entry 2501 of many") && all[4].ends_with(": rice entry 300 of many"), "{all:?}");
    assert!(all.iter().all(|t| t.starts_with(FROM_OUTSIDE)), "what came from outside stays that");
    let calls = runs.detail(&run.id).unwrap()["tools"].to_string();
    assert!(calls.contains("Read on: "), "{calls}");

    // Nobody reads there from another conversation.
    let id = id_in(&all[0]);
    lab.mock("open").thinks(move |body| {
        Some(match results(body) {
            0 => use_tool(READ_ON, json!({ "id": id })),
            _ => Reply::Text("No.".into()),
        })
    });
    done(&runs, &question(&place, None, "What do the lists say?")).await;
    let all = told(&lab.mock("open").seen().last().unwrap().body);
    assert!(all[0].contains("Nothing here has the id") && !all[0].contains("entry"), "{all:?}");
}

/// Offers the tool and does nothing.
struct Offers;

impl Helper for Offers {
    fn offers(&self, _: &Scope) -> Vec<Offer> {
        vec![offer()]
    }
    fn plan(&self, _: &str, _: &Value, _: &Scope) -> tools::Result<tools::Plan> {
        unreachable!()
    }
    fn run<'a>(&'a self, _: &'a str, _: &'a Value, _: &'a tools::Plan, _: &'a Scope) -> Work<'a> {
        unreachable!()
    }
}

#[tokio::test]
async fn below_a_part_of_a_result_stands_how_to_get_the_rest() {
    let lab = Lab::empty();
    let mut place = lab.project(&[("long.txt", &"words ".repeat(20_000))], "WORKSPACE_WRITE");
    place.helpers.push(Arc::new(Offers));
    let list =
        json!({ "program": "node", "args": ["-e", "console.log('tea\\n'.repeat(20000))"], "timeout_seconds": 60 });
    let run = async |id: &str| {
        let call = ToolCall { id: id.into(), name: "run_command".into(), arguments: list.to_string() };
        let (done, ()) = tokio::join!(lab.toolbox.call(&call, &place), async {
            yes(&lab, &testkit::question(&lab).await, true);
        });
        (call, done)
    };
    let (call, done) = run("one").await;
    let id = done.kept_as.unwrap();
    assert!(done.execution_id.ends_with(&id) && done.text.ends_with(&only_a_part(Some(&id))), "{}", done.text);
    // The app was closed before the conversation got the result.
    let again = lab.toolbox.recall(&call, &place).unwrap().unwrap();
    assert!(again.kept_as == Some(id.clone()) && again.text.ends_with(&only_a_part(Some(&id))), "{}", again.text);

    // A file may have changed since, so it is read once more.
    let read =
        ToolCall { id: "two".into(), name: "read_file".into(), arguments: json!({ "path": "long.txt" }).to_string() };
    let done = lab.toolbox.call(&read, &place).await;
    assert!(done.kept_as.is_none() && done.text.ends_with(&only_a_part(None)), "{}", done.text);

    // Nobody is sent to a tool that is not there.
    let named = |scope: &Scope| lab.toolbox.offers(scope).iter().any(|o| o.name == READ_ON);
    assert!(named(&place));
    let only = |names: &[&str]| Scope { only: Some(names.iter().map(|n| n.to_string()).collect()), ..place.clone() };
    assert!(named(&only(&["fetch_url", READ_ON])) && !named(&only(&["calculator", READ_ON])));
    lab.settings.change(|s| s.tools.off = vec![READ_ON.into()]).unwrap();
    assert!(!named(&place));
    let (_, done) = run("three").await;
    assert!(done.kept_as.is_none() && done.text.ends_with(&only_a_part(None)), "{}", done.text);
}

#[tokio::test]
async fn an_agent_with_a_task_reads_on_in_what_it_has_put_aside() {
    let mut lab = Lab::empty();
    lab.add("open", DAILY, "", vec![listed("alpha", 24_000, "tools")]).await;
    let papers: Vec<(String, String)> =
        ["ale", "bun", "cod", "dip"].map(|n| (format!("{n}.html"), paper(n, 500))).to_vec();
    let files: Vec<(&str, &str)> = papers.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let place = lab.project(&files, "READ_ONLY");
    let runs = lab.runs();
    let task =
        json!({ "role": "extractor", "title": "Read them", "objective": "Read the four papers of the kitchen." });
    lab.mock("open").thinks(move |body| {
        let mine = asked(body).contains("the four papers");
        Some(match (mine, results(body)) {
            (false, 0) => use_tool("delegate_task", task.clone()),
            (false, _) => Reply::Text("They are read.".into()),
            (true, n @ 0..4) => {
                use_tool("extract_text", json!({ "path": format!("{}.html", ["ale", "bun", "cod", "dip"][n]) }))
            }
            (true, 4) => use_tool(READ_ON, json!({ "id": id_in(&told(body)[0]), "find": "ale entry 250 " })),
            (true, _) => Reply::Text("Ale has 500 entries.".into()),
        })
    });
    let run = done(&runs, &question(&place, None, "Let an agent read the papers of the kitchen")).await;
    let seen = lab.mock("open").seen();
    let last = seen.iter().rfind(|s| asked(&s.body).contains("the four papers")).unwrap();
    let all = told(&last.body);
    assert!(all[0].ends_with(" shows the rest.]") && !all[0].contains("ale entry 250 "), "{}", all[0]);
    assert!(all[4].ends_with(": ale entry 250 of many"), "{:?}\n{}", runs.detail(&run.id), all[4]);
}

#[test]
fn it_only_goes_along_with_tools_that_can_say_much() {
    let kits = crate::kits::Kits::default();
    let offers = |names: &[&str]| -> Vec<Offer> {
        let mut all: Vec<Offer> = tools::specs().iter().map(Offer::from).chain(crate::helpers::known(&kits)).collect();
        all.retain(|o| names.contains(&o.name.as_str()));
        all
    };
    let chosen = |names: &[&str], text: &str| -> Vec<String> {
        kits.choose(offers(names), text, Mode::Instant, &Default::default()).into_iter().map(|o| o.name).collect()
    };
    assert_eq!(
        chosen(&[READ_ON, "fetch_url", "calculator"], "What is on https://example.com?"),
        ["fetch_url", READ_ON]
    );
    assert_eq!(chosen(&[READ_ON, "fetch_url", "calculator"], "What is 12 * 7?"), ["calculator"]);
    assert!(chosen(&[READ_ON, "fetch_url"], "Hello there").is_empty(), "a plain question needs no tools at all");
}
