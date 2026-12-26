use super::*;
use crate::chats::{ConversationInput, Origin};
use crate::shelf::Owner;
use crate::testkit::Lab;
use domain::chat::ToolCall;
use mock::Reply;

fn call(id: &str) -> ToolCall {
    ToolCall { id: id.into(), name: "read_file".into(), arguments: "{}".into() }
}
fn asks(ids: &[&str]) -> Message {
    Message { tool_calls: ids.iter().map(|i| call(i)).collect(), ..Message::assistant("") }
}

#[test]
fn a_call_without_a_result_gets_one() {
    let messages = vec![
        Message::user("q"),
        asks(&["a", "b"]),
        Message::tool(&call("a"), "A"),
        Message::tool(&call("x"), "nobody asked"),
        Message::user("next"),
    ];
    let mended = mend(messages);
    let shape: Vec<(Role, String)> = mended.iter().map(|m| (m.role, m.text())).collect();
    assert_eq!(shape.len(), 5);
    assert_eq!(shape[2].1, "A");
    assert!(shape[3].0 == Role::Tool && shape[3].1.contains("stopped"));
    assert_eq!(mended[3].tool_call_id.as_deref(), Some("b"));
    assert_eq!(mend(mended.clone()), mended);
}

#[test]
fn old_results_get_shorter_and_old_turns_go_whole() {
    let long = "word ".repeat(4_000);
    let mut turn = vec![Message::user("now")];
    for id in ["1", "2", "3"] {
        turn.push(asks(&[id]));
        turn.push(Message::tool(&call(id), &long));
    }
    let before = turn.clone();
    shorten_old(&mut turn[..5]);
    assert_eq!(turn, before, "two steps stay as they are");
    shorten_old(&mut turn);
    assert!(turn[2].text().len() < 2_000 && turn[2].text().contains("only a part") && turn[3..] == before[3..]);

    let said = [Message::user("old"), Message::assistant(&long), Message::user("newer"), Message::assistant("Yes.")];
    let mut left = said.to_vec();
    drop_old(&mut left, weight(&said));
    assert_eq!(left, said, "nothing happens while there is room");
    drop_old(&mut left, weight(&said) - 1);
    assert_eq!(left, said[2..], "the oldest turn went, and only that");
}

#[test]
fn only_what_can_be_had_again_has_to_wait() {
    let result = |id: &str, name: &str| {
        Message::tool(&ToolCall { name: name.into(), ..call(id) }, format!("{id}: {}", "word ".repeat(2_000)))
    };
    let start = [
        asks(&["1", "2", "3", "4"]),
        result("1", "run_command"),
        result("2", "read_file"),
        Message { kept_as: Some("abcd1234".into()), ..result("3", "run_command") },
        Message::tool(&call("4"), "Short."),
    ];
    let (all, one) = (weight(&start), weight(&start[1..2]));
    let mut turn = start.to_vec();
    assert!(squeeze(&mut turn, all).is_empty() && turn == start, "there is room for everything");
    assert_eq!(squeeze(&mut turn, all - one + 200), ["3"]);
    assert_eq!((&turn[..3], &turn[4]), (&start[..3], &start[4]), "the others are as they were");
    assert!(turn[3].text().contains("read_result with the id abcd1234"), "{}", turn[3].text());
    assert_eq!(squeeze(&mut turn, all - 2 * one + 200), ["2"], "and nothing is told twice");
    assert!(turn[2].text().contains("use read_file for this one once more"), "{}", turn[2].text());
    assert_eq!(turn[1], start[1], "nobody could do this again only to read it");
    // Even that one alone is too much now.
    assert!(squeeze(&mut turn, 900).is_empty() && turn[1].text().contains("left out here") && weight(&turn) <= 900);

    // What nobody can do again only to read it is shown, although it came last.
    let start = [asks(&["1", "2"]), result("1", "read_file"), result("2", "run_command")];
    let mut turn = start.to_vec();
    assert_eq!(squeeze(&mut turn, weight(&start) - one / 2), ["1"]);
    assert_eq!(turn[2], start[2]);

    // Something is always shown, however little room there is.
    let mut turn = vec![asks(&["1", "2"]), result("1", "read_file"), result("2", "read_file")];
    assert_eq!(squeeze(&mut turn, 700), ["2"]);
    assert!(turn[1].text().starts_with("1: word") && turn[1].text().contains("only a part"));
}

#[tokio::test]
async fn old_turns_keep_their_words_and_a_long_conversation_is_summed_up() {
    let lab = Lab::with(&[("open", "alpha")]).await;
    let c = lab.chats.create(&ConversationInput::default()).unwrap();
    let add = |run: &str, m: Message| {
        lab.chats.add(&c.id, &m, &Origin { run_id: Some(run.into()), ..Default::default() }).unwrap()
    };
    for run in ["r1", "r2", "r3"] {
        add(run, Message::user(format!("question {run} {}", "filler ".repeat(300))));
        add(run, asks(&[run]));
        add(run, Message::tool(&call(run), "result ".repeat(1_000)));
        add(run, Message::assistant(format!("answer {run}")));
    }
    add("now", Message::user("the new question"));
    let get = || lab.chats.get(&c.id).unwrap();
    let past = lab.past(&get(), "now", 50_000).unwrap();
    let texts: Vec<String> = past.messages.iter().map(Message::text).collect();
    assert_eq!(texts.len(), 2 + 2 + 4);
    assert!(
        texts[1] == "answer r1"
            && texts[3] == "answer r2"
            && texts[6].contains("only a part")
            && past.left_out.is_none()
    );
    assert!(texts.iter().all(|t| !t.contains("the new question")));
    let small = lab.past(&get(), "now", 900).unwrap();
    assert!(small.left_out.is_some() && small.messages.len() == 4);

    assert!(!lab.summarize(&c.id, &Job::default(), false).await.unwrap(), "short enough as it is");
    lab.mock("open").will("alpha", [Reply::Text("They talked about r1.".into())]);
    assert!(lab.summarize(&c.id, &Job::default(), true).await.unwrap());
    let asked = lab.mock("open").seen().last().unwrap().body.to_string();
    assert!(asked.contains("question r1") && !asked.contains("result result"));
    let now = get();
    assert_eq!(now.summary, "They talked about r1.");
    let past = lab.past(&now, "now", 50_000).unwrap();
    assert!(!past.messages.iter().any(|m| m.text().contains("question r1")));
    let system = lab.system(&Frame { summary: &now.summary, ..Default::default() });
    assert!(system.contains("They talked about r1.") && !system.contains('{'), "{system}");
}

#[tokio::test]
async fn attached_files_become_text_and_long_ones_can_be_read_on() {
    let lab = Lab::empty();
    let owner = Owner::default();
    let long: String = (1..=5_000).map(|i| format!("entry {i}\n")).collect();
    let doc = lab.shelf.add(&owner, "list.txt", "text/plain", long.as_bytes()).unwrap();
    let picture = lab.shelf.add(&owner, "p.png", "image/png", &[1, 2, 3]).unwrap();
    let kept = |id: &str| format!("{KEPT}{id}");
    let message = Message {
        parts: vec![
            Part::Text { text: "look".into() },
            Part::File { name: "list.txt".into(), mime: "text/plain".into(), data: kept(&doc.id) },
            Part::Image { mime: "image/png".into(), data: kept(&picture.id) },
            Part::File { name: "gone.txt".into(), mime: "text/plain".into(), data: kept("nothing") },
        ],
        ..Message::user("")
    };
    let out = &lab.unpack(vec![message.clone()], 5, 2_000)[0];
    let Part::Text { text } = &out.parts[1] else { panic!() };
    assert!(
        text.contains("entry 1\n") && text.contains("entry 5000") && text.contains("only a part") && text.len() < 2_600
    );
    assert_eq!(out.parts[2], Part::Image { mime: "image/png".into(), data: "AQID".into() });
    assert!(out.text().contains("gone.txt is no longer kept"));
    let later = &lab.unpack(vec![message.clone()], 0, 2_000)[0];
    assert!(later.text().contains("A picture was attached here"));

    assert!(Attachments::of(&lab, [&message].into_iter(), 1 << 20).is_none());
    let helpers = vec![Attachments::of(&lab, [&message].into_iter(), 2_000).unwrap()];
    let scope = Scope { helpers, ..Default::default() };
    let read = |args: Value| {
        let call = ToolCall { id: "c".into(), name: "read_attachment".into(), arguments: args.to_string() };
        let (toolbox, scope) = (lab.toolbox.clone(), scope.clone());
        async move { toolbox.call(&call, &scope).await.text }
    };
    assert!(read(json!({ "name": "list.txt", "start_line": 2_500 })).await.contains(":\nentry 2500\nentry 2501\n"));
    assert!(read(json!({ "name": "list.txt", "find": "ENTRY 4321" })).await.ends_with("4321: entry 4321"));
    assert!(read(json!({ "name": "other.txt" })).await.starts_with("Error"));
}

#[tokio::test]
async fn of_two_files_with_one_name_the_newer_one_is_read() {
    let lab = Lab::empty();
    let with = |text: &str| {
        let kept = lab.shelf.add(&Owner::default(), "list.txt", "text/plain", text.as_bytes()).unwrap();
        let file =
            Part::File { name: "list.txt".into(), mime: "text/plain".into(), data: format!("{KEPT}{}", kept.id) };
        Message { parts: vec![file], ..Message::user("") }
    };
    let messages = [with("the first version"), Message::user("wrong one"), with("the second version")];
    let helper = Attachments::of(&lab, messages.iter(), 5).unwrap();
    let names = &helper.offers(&Scope::default())[0].input["properties"]["name"]["enum"];
    assert_eq!(names, &json!(["list.txt"]));
    let args = json!({ "name": "list.txt" });
    let plan = helper.plan("read_attachment", &args, &Scope::default()).unwrap();
    let out = helper.run("read_attachment", &args, &plan, &Scope::default()).await.unwrap();
    assert!(out.text.ends_with("the second version"), "{}", out.text);
}

#[tokio::test]
async fn a_question_about_the_project_comes_with_places_to_look() {
    let lab = Lab::empty();
    let scope = lab.project(
        &[("src/pay.rs", "/// Sends the invoice to the customer.\nfn send_invoice() {}\n"), ("tea.md", "Green tea\n")],
        "READ_ONLY",
    );
    let (p, w) = (scope.project.clone().unwrap(), scope.workspace.clone().unwrap());
    let cancel = CancellationToken::new();
    let hits = lab.look_up(&p, &w, "Where does the invoice get sent to customers?", &cancel).await;
    assert_eq!(hits[0].path, "src/pay.rs");
    let (short, whole) = (lab.hints(&hits, true), lab.hints(&hits, false));
    assert!(short.contains("- src/pay.rs:1-2  /// Sends the invoice") && !short.contains("fn send_invoice"));
    assert!(whole.contains("fn send_invoice"));
    assert!(lab.look_up(&p, &w, "ok, go", &cancel).await.is_empty(), "small talk needs no search");
    let system = lab.system(&Frame { project: Some(&p), workspace: Some(&w), tools: true, ..Default::default() });
    assert!(system.contains("src/pay.rs") && system.contains("read only") && !system.contains("\n\n\n"), "{system}");
}

/// A small model goes wherever it is pointed, so a place that nobody asked for has to have more to do with a question.
#[tokio::test]
async fn one_word_in_common_brings_no_place_along() {
    let lab = Lab::empty();
    let changes = "- Orders can be split into two parcels\n- Prices with tax\n";
    let files = [("CHANGES.txt", changes), ("src/pay.rs", "fn send_invoice() {}\n"), ("tea.md", "Green tea\n")];
    let scope = lab.project(&files, "READ_ONLY");
    let (p, w) = (scope.project.clone().unwrap(), scope.workspace.clone().unwrap());
    for (text, place) in [
        ("Write a friendly letter to a neighbour who orders too much wine", ""),
        ("Can customers have an order in several parcels?", "CHANGES.txt"),
        ("How does our pricing treat the tax of other countries?", "CHANGES.txt"),
        ("What does send_invoice do on a rainy day in autumn?", "src/pay.rs"),
        ("Tell me about the invoice and the weather, and pay attention", "src/pay.rs"),
        ("Which parcels?", "CHANGES.txt"),
    ] {
        let hits = lab.look_up(&p, &w, text, &CancellationToken::new()).await;
        let paths: Vec<&str> = hits.iter().map(|h| h.path.as_str()).collect();
        assert_eq!(paths.first().copied().unwrap_or(""), place, "{text}: {paths:?}");
        let asked = lab.places(&p, text, 6, Duration::from_secs(1)).await.unwrap();
        assert!(asked.len() >= hits.len() && !asked.is_empty(), "whoever asks for places gets all: {text}");
    }
}
