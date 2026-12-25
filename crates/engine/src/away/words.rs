//! What the app says in a messenger, and how it shows a question there.

use super::Service;
use crate::approvals::Approval;
use bots::text::{Block, Span, plain, words};
use bots::{Button, Look, Trouble};
use domain::brand::brand;
use domain::task::Mode;
use serde_json::Value;

/// `(name, what it does, what can follow)`
pub const COMMANDS: [(&str, &str, Option<&str>); 6] = [
    ("new", "Start a new chat", Some("The first question")),
    ("stop", "Stop the answer", None),
    ("chats", "Your chats here", None),
    ("mode", "How it works: quick, smart, for code, as a team", None),
    ("project", "Choose the folder it works in", None),
    ("help", "What you can do here", None),
];

pub const MODES: [(Mode, &str, &str); 5] = [
    (Mode::Instant, "Instant", "The quickest answer."),
    (Mode::Smart, "Smart", "Finds the model that fits the question."),
    (Mode::Coding, "Coding", "Reads and changes files, and runs tests."),
    (Mode::DeepWork, "Deep Work", "A team for big jobs. It takes longer and uses more."),
    (Mode::Consensus, "Consensus", "Asks several models and tells you what they agree on."),
];

/// More of a question than this is not read on a telephone. Then only the app takes a yes.
const LONG: usize = 12_000;

pub fn say(text: impl AsRef<str>) -> Vec<Block> {
    vec![words(text.as_ref())]
}

/// Words with the most important one first.
fn led(first: &str, rest: &str) -> Block {
    Block::Words(vec![Span::Bold(vec![Span::Text(first.into())]), Span::Text(format!(" {rest}"))])
}

pub fn about() -> String {
    format!("The assistant on your own computer, made with {}. Only its owner can talk to it.", brand().name)
}

pub fn hello(service: Service, topics: bool) -> Vec<Block> {
    let chats = match topics {
        true => "Each topic is a chat of its own.",
        false => "/new starts a new chat.",
    };
    vec![
        led("It works.", &format!("Write something, and {} on your PC answers here. {chats}", brand().name)),
        words(&format!(
            "You find the same chats in the app. Your PC has to be on for an answer, with the app open. {} can read what is written here.",
            service.name()
        )),
    ]
}

pub fn help(service: Service, topics: bool) -> Vec<Block> {
    let line = |(name, does, _): &(&str, &str, Option<&str>)| format!("/{name}: {does}");
    let list = COMMANDS.iter().filter(|c| c.0 != "help").map(line).collect::<Vec<_>>().join("\n");
    let chats = match topics {
        true => "Each topic is a chat of its own. Open a new one, or write /new.",
        false => "Everything you write belongs to one chat, until you write /new.",
    };
    vec![
        words(&format!("Write a question, or send a picture or a file. {chats}")),
        words(&list),
        words(&format!(
            "Before something is changed or a program runs, you are asked here. Deleting and other risky things need your yes in the app itself. {} can read what is written here.",
            service.name()
        )),
    ]
}

/// What is wrong with the connection, and what helps.
pub fn trouble(service: Service, t: &Trouble) -> String {
    let name = service.name();
    match t {
        Trouble::Token => format!("{name} does not know this token. Copy it once more, all of it."),
        Trouble::Elsewhere => {
            "Another program reads the messages of this bot, maybe the app on another PC. Close it there, or make a bot of its own for this PC.".into()
        }
        Trouble::Wait(s) => format!("{name} wants a pause of {s} seconds. It goes on by itself."),
        Trouble::Away(why) => format!("{name} cannot be reached: {why}. It is tried again by itself."),
        Trouble::Closed => format!("{name} does not let the bot write to you."),
        Trouble::Refused(why) => format!("{name} refused: {why}."),
    }
}

/// What is put aside instead of asked, because its file is missing.
pub fn no_file(service: Service, name: &str, t: Option<&Trouble>) -> String {
    match t {
        None => format!(
            "{name} is larger than 20 MB, which is more than I can take from {}. Add it in the app on your PC.",
            service.name()
        ),
        Some(t) => format!("I could not get {name}: {t}. So I did not ask yet. Please send it again."),
    }
}

/// A question to the user. False: it cannot be shown here in full, so it cannot be answered with yes here either.
pub fn question(a: &Approval, all: bool) -> (Vec<Block>, bool) {
    let q = &a.question;
    let mut out = vec![Block::Heading(3, vec![Span::Text(q.title.clone())])];
    if !q.summary.is_empty() && q.summary != q.title {
        out.push(words(&q.summary));
    }
    let mut details = details(&q.details);
    let whole = all && plain(&details).len() <= LONG;
    if whole {
        out.append(&mut details);
    }
    if !q.why.is_empty() {
        out.push(words(&q.why));
    }
    if !whole {
        out.push(led("Not everything can be shown here.", "Look at it in the app before you say yes."));
    } else if q.in_app {
        out.push(led("This needs your yes in the app itself.", "Here you can only say no."));
    }
    (out, whole && !q.in_app)
}

pub fn yes_or_no(a: &Approval, may: bool) -> Vec<Vec<Button>> {
    let no = Button::new("No", format!("no:{}", a.id), Look::No);
    let yes = if a.question.tool == "plan" { "Start" } else { "Allow" };
    let yes = Button::new(yes, format!("yes:{}", a.id), Look::Yes);
    vec![if may { vec![yes, no] } else { vec![no] }]
}

/// The same question, when it is over.
pub fn answered(a: &Approval, state: &str) -> Vec<Block> {
    let end = match state {
        "approved" => "Allowed.",
        "denied" => "Not allowed.",
        _ => "No longer needed.",
    };
    let what = if a.question.summary.is_empty() { &a.question.title } else { &a.question.summary };
    vec![led(end, what)]
}

/// Everything the app shows of it too.
fn details(d: &Value) -> Vec<Block> {
    let text = |key: &str| d[key].as_str().filter(|t| !t.is_empty());
    let list = |key: &str| d[key].as_array().map(Vec::as_slice).unwrap_or_default();
    let code = |language: &str, text: &str| Block::Code { language: language.into(), text: text.into() };
    let mut out = Vec::new();
    for (name, value) in d["arguments"].as_object().into_iter().flatten() {
        out.push(led(&format!("{name}:"), ""));
        out.push(code("", &value.as_str().map_or_else(|| value.to_string(), String::from)));
    }
    out.extend(text("line").map(|t| code("sh", t)));
    if let Some(folder) = text("folder").filter(|f| *f != ".") {
        out.push(words(&format!("In the folder {folder}.")));
    }
    if d["background"] == true {
        out.push(words("It keeps running after this answer, until you stop it in the app."));
    }
    out.extend(text("sql").map(|t| code("sql", t)));
    if let Some(url) = text("url") {
        let host = url.split_once("://").map_or(url, |(_, rest)| rest).split(['/', '?', '#']).next().unwrap_or("");
        // Whom it leads to stands alone. A long address could hide that.
        out.push(led(host.rsplit('@').next().unwrap_or(host), ""));
        out.push(code("", url));
    }
    let steps: Vec<&str> = list("steps").iter().filter_map(Value::as_str).collect();
    if !steps.is_empty() {
        let lines: Vec<String> = steps.iter().enumerate().map(|(n, s)| format!("{}. {s}", n + 1)).collect();
        out.push(words(&lines.join("\n")));
    }
    if d["agree"] == true {
        out.push(words("If the page asks something in a box, the answer is OK."));
    }
    out.extend(text("diff").map(|t| code("diff", t)));
    let changed: Vec<&str> = list("conflicts").iter().filter_map(Value::as_str).collect();
    if !changed.is_empty() {
        out.push(words(&format!("You changed these files yourself in the meantime: {}", changed.join(", "))));
    }
    for file in list("files") {
        let name = file["path"].as_str().or(file.as_str()).unwrap_or("");
        out.push(led(name, file["kind"].as_str().filter(|k| *k != "changed").unwrap_or("")));
        match file["diff"].as_str().filter(|t| !t.is_empty()) {
            Some(diff) => out.push(code("diff", diff)),
            None if file["binary"] == true => out.push(words("Not a text file.")),
            None => {}
        }
    }
    for task in list("tasks") {
        let part = |key: &str| task[key].as_str().unwrap_or("");
        let title = if part("title").is_empty() { part("key") } else { part("title") };
        out.push(led(title, &format!("({})", part("role"))));
        out.push(words(part("objective")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approvals::Question;
    use serde_json::json;

    fn asks(question: Question) -> Approval {
        Approval { id: "ok_1".into(), state: "pending".into(), created_at: 0, resolved_at: None, question }
    }

    #[test]
    fn a_question_is_shown_in_full_or_cannot_be_answered_with_yes() {
        let details = json!({ "line": "npm test", "folder": "web", "background": true, "url": "https://user@example.com/a?b",
            "files": [{ "path": "a.txt", "diff": "+x", "kind": "new" }, { "path": "b.png", "binary": true, "kind": "changed" }],
            "tasks": [{ "key": "one", "title": "", "role": "writer", "objective": "Write it" }], "steps": ["click Buy"], "agree": true,
            "arguments": { "to": "team", "n": 3 }, "sql": "SELECT 1", "diff": "-y", "conflicts": ["c.txt"] });
        let ask = |details: Value, in_app| {
            let question = Question {
                title: "Run it?".into(),
                summary: "Tests".into(),
                why: "Runs a program.".into(),
                in_app,
                details,
                ..Default::default()
            };
            asks(question)
        };
        let a = ask(details, false);
        let (blocks, may) = question(&a, true);
        let shown = plain(&blocks);
        for part in [
            "Run it?",
            "Tests",
            "Runs a program.",
            "npm test",
            "In the folder web.",
            "keeps running",
            "example.com",
            "https://user@example.com/a?b",
            "a.txt new",
            "+x",
            "b.png",
            "Not a text file.",
            "one (writer)",
            "Write it",
            "1. click Buy",
            "in a box",
            "team",
            "SELECT 1",
            "-y",
            "c.txt",
        ] {
            assert!(shown.contains(part), "{part} is missing in: {shown}");
        }
        assert!(may && yes_or_no(&a, may)[0].len() == 2);
        // Something was left out before it came here.
        assert!(!question(&a, false).1);
        // Too long for a telephone: nobody would see all of it.
        let (blocks, may) = question(&ask(json!({ "diff": "+line\n".repeat(3_000) }), false), true);
        assert!(!may && plain(&blocks).len() < 400 && plain(&blocks).contains("Look at it in the app"));
        let risky = ask(json!({ "line": "rm -r x" }), true);
        let (blocks, may) = question(&risky, true);
        assert!(!may && plain(&blocks).contains("rm -r x") && plain(&blocks).contains("in the app itself"));
        let buttons = yes_or_no(&risky, may);
        assert_eq!((buttons[0].len(), buttons[0][0].sends.as_str()), (1, "no:ok_1"));
    }
}
