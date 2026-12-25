//! The handover card: what somebody has to know to go on with work whose beginning they cannot see. Nobody writes it.
//! The app reads it out of the steps and its own ledger, so it is right after every step, after a crash, and at the moment
//! another model takes over.

use crate::results::{READ_ON, waiting};
use domain::chat::{Message, Part, Role, ToolCall};
use domain::tokens::estimate_text;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use tools::short;

/// The tool with which a model keeps its plan.
pub const PLAN: &str = "update_plan";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Todo,
    Doing,
    Done,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    pub text: String,
    pub state: State,
}

/// One call as the ledger has it.
#[derive(Debug, Clone, Default)]
pub struct Line {
    pub call_id: String,
    pub tool: String,
    pub side_effect: String,
    pub status: String,
    pub summary: String,
    pub error: String,
    pub exit_code: Option<i64>,
    pub files: Vec<String>,
    /// The user took it back.
    pub undone: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Card {
    pub goal: String,
    /// What the user added on the way.
    pub said: Vec<String>,
    pub plan: Vec<Step>,
    pub decisions: Vec<String>,
    /// In the order it happened. Looking at something is not among it.
    pub done: Vec<String>,
    pub files: Vec<String>,
    pub looked: Vec<String>,
    /// There was no room for what came of it, and nobody has asked for it again.
    pub unseen: Vec<String>,
    pub failed: Vec<String>,
}

/// The beginning of the running work that no longer goes along, and what stands in for it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Folded {
    /// So many messages of the work are covered. The question before them always goes along.
    pub upto: usize,
    /// Word for word what the models read instead, so that providers can reuse it and a restart changes nothing.
    pub text: String,
    /// What a model wrote down about these steps.
    pub found: String,
    /// The last time nobody could write anything down. So nothing more is put away until there is no other way.
    pub silent: bool,
}

/// The words of a message without what the app has added to them, such as places in the project.
pub fn own_words(m: &Message) -> String {
    m.parts.iter().find_map(|p| if let Part::Text { text } = p { Some(text.clone()) } else { None }).unwrap_or_default()
}

/// How many messages at the beginning are the question.
pub fn question(turn: &[Message]) -> usize {
    turn.iter().take_while(|m| m.role == Role::User).count()
}

/// The plan as it was written last.
pub fn plan_in(turn: &[Message]) -> Vec<Step> {
    let calls = turn.iter().rev().flat_map(|m| m.tool_calls.iter().rev());
    calls.filter(|c| c.name == PLAN).map(|c| steps(&c.arguments)).find(|s| !s.is_empty()).unwrap_or_default()
}

fn steps(arguments: &str) -> Vec<Step> {
    let args: Value = serde_json::from_str(arguments).unwrap_or_default();
    // Models with a loose hand send the list as text.
    let list = match &args["steps"] {
        Value::String(text) => serde_json::from_str(text).unwrap_or_default(),
        list => list.clone(),
    };
    let read = |v: &Value| {
        let text = v["text"].as_str().or(v.as_str()).map(|t| short(t, 200)).filter(|t| !t.is_empty())?;
        Some(Step { text, state: serde_json::from_value(v["state"].clone()).unwrap_or_default() })
    };
    list.as_array().into_iter().flatten().filter_map(read).collect()
}

pub fn finished(plan: &[Step]) -> usize {
    plan.iter().filter(|s| s.state == State::Done).count()
}

impl Card {
    /// Of these messages, which begin with the question. `later`: those after them, which the model can still see itself.
    /// `lines`: the ledger, also with calls of other messages.
    pub fn of(turn: &[Message], later: &[Message], lines: &[Line]) -> Self {
        let mut said = turn.iter().filter(|m| m.role == Role::User).map(own_words).filter(|t| !t.trim().is_empty());
        let mut card = Self { goal: said.next().map(|t| short(&t, 600)).unwrap_or_default(), ..Default::default() };
        card.said = said.map(|t| short(&t, 400)).collect();
        card.plan = plan_in(turn);
        let known: HashMap<&str, &Line> = lines.iter().map(|l| (l.call_id.as_str(), l)).collect();
        fn calls(of: &[Message]) -> impl Iterator<Item = &ToolCall> {
            of.iter().flat_map(|m| &m.tool_calls)
        }
        let opened = calls(turn).chain(calls(later)).filter(|c| c.name == READ_ON);
        let opened: HashSet<String> = opened.filter_map(|c| id_in(&c.arguments)).collect();
        let mut waits = waiting(turn);
        waits.retain(|_, name| !name.is_some_and(|n| opened.contains(n)));
        for call in calls(turn) {
            if call.name == PLAN {
                let args: Value = serde_json::from_str(&call.arguments).unwrap_or_default();
                let new = args["decisions"].as_array().into_iter().flatten().filter_map(Value::as_str);
                new.for_each(|d| add(&mut card.decisions, short(d, 300)));
            } else if let Some(line) = known.get(call.id.as_str()) {
                card.take(line, waits.get(call.id.as_str()).copied());
            }
        }
        // What was asked for once more stands there, or a word that it still has to wait.
        let again: HashSet<String> = calls(later).filter_map(|c| Some(known.get(c.id.as_str())?.what())).collect();
        card.unseen.retain(|w| !again.contains(w) && !card.looked.contains(w));
        card
    }

    /// `waits`: there was no room for what came of it. It is kept under this name, or can be asked for again.
    fn take(&mut self, line: &Line, waits: Option<Option<&str>>) {
        let mut what = line.what();
        if let Some(Some(name)) = waits {
            what = format!("{what} ({READ_ON} with the id {name} shows what came of it)");
        }
        match line.status.as_str() {
            "SUCCEEDED" if line.undone => self.done.push(format!("{what} (the user took this back)")),
            "SUCCEEDED" => {
                let only_looked = matches!(line.side_effect.as_str(), "none" | "read_only" | "uses_network");
                // Work that was given away changes nothing by itself, but nobody should give it away twice.
                let given = line.tool.starts_with("delegate") || line.tool == "review_result";
                match line.exit_code.filter(|c| *c != 0) {
                    Some(code) => self.done.push(format!("{what}: it failed with the code {code}")),
                    None if only_looked && !given && waits.is_some() => add(&mut self.unseen, what),
                    None if only_looked && !given => add(&mut self.looked, what),
                    None => self.done.push(what),
                }
                line.files.iter().for_each(|f| add(&mut self.files, f.clone()));
            }
            // What was stopped before it began is as good as never asked for.
            "CANCELLED" | "REQUESTED" | "APPROVED" | "APPROVAL_PENDING" | "RUNNING" => {}
            _ => self.failed.push(format!("{what}: {}", short(&line.error, 240))),
        }
    }

    pub fn is_empty(&self) -> bool {
        let lists = [&self.said, &self.decisions, &self.done, &self.looked, &self.unseen, &self.failed];
        self.plan.is_empty() && lists.iter().all(|l| l.is_empty())
    }

    /// In words, for a model. Old entries give way when it would be longer than `most` tokens.
    pub fn words(&self, most: u32) -> String {
        let all = [80, 40, 20, 10, 5].map(|keep| (keep, self.text(keep)));
        let fits = all.iter().find(|(_, text)| estimate_text(text) <= most).or(all.last());
        fits.map(|(_, text)| text.clone()).unwrap_or_default()
    }

    fn text(&self, keep: usize) -> String {
        let sign = |s: &Step| match s.state {
            State::Todo => "[ ]",
            State::Doing => "[>]",
            State::Done => "[x]",
        };
        let plan: Vec<String> = self.plan.iter().map(|s| format!("{} {}", sign(s), s.text)).collect();
        let plan = (!plan.is_empty())
            .then(|| format!("The plan ([x] done, [>] being done, [ ] still to do):\n{}", plan.join("\n")));
        let parts = [
            list("The user added", &self.said, keep),
            plan,
            list("Decided", &self.decisions, keep),
            list("Done, in this order", &self.done, keep),
            row("Files changed", &self.files, keep),
            row("Looked at", &self.looked, keep),
            row("Asked for, but not shown yet, because there was no room", &self.unseen, keep),
            list("Did not work", &self.failed, keep),
        ];
        parts.into_iter().flatten().collect::<Vec<_>>().join("\n")
    }
}

impl Line {
    fn what(&self) -> String {
        if self.summary.is_empty() { self.tool.replace('_', " ") } else { short(&self.summary, 200) }
    }
}

fn id_in(arguments: &str) -> Option<String> {
    let args: Value = serde_json::from_str(arguments).ok()?;
    args["id"].as_str().map(str::to_string)
}

/// The newest entries, and a word about the others.
fn newest<'a>(title: &str, all: &'a [String], keep: usize) -> Option<(String, &'a [String])> {
    let old = all.len().saturating_sub(keep);
    let title = if old > 0 { format!("{title} ({old} older ones are not listed)") } else { title.to_string() };
    (!all.is_empty()).then(|| (title, &all[old..]))
}

fn list(title: &str, all: &[String], keep: usize) -> Option<String> {
    let (title, shown) = newest(title, all, keep)?;
    Some(format!("{title}:\n{}", shown.iter().map(|l| format!("- {l}")).collect::<Vec<_>>().join("\n")))
}

fn row(title: &str, all: &[String], keep: usize) -> Option<String> {
    let (title, shown) = newest(title, all, keep)?;
    Some(format!("{title}: {}", shown.join("; ")))
}

fn add(list: &mut Vec<String>, new: String) {
    if !new.is_empty() && !list.contains(&new) {
        list.push(new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::results::not_shown;
    use serde_json::json;

    fn call(id: &str, name: &str, args: Value) -> ToolCall {
        ToolCall { id: id.into(), name: name.into(), arguments: args.to_string() }
    }
    fn asks(calls: Vec<ToolCall>) -> Message {
        Message { tool_calls: calls, ..Message::assistant("") }
    }
    fn line(id: &str, tool: &str, side: &str, status: &str, summary: &str) -> Line {
        let of = |t: &str| t.to_string();
        let (call_id, tool, side_effect) = (of(id), of(tool), of(side));
        Line { call_id, tool, side_effect, status: of(status), summary: of(summary), ..Default::default() }
    }

    #[test]
    fn a_card_says_what_happened_and_nothing_else() {
        let step = |text: &str, state: &str| json!({ "text": text, "state": state });
        let turn = vec![
            Message {
                parts: vec![Part::Text { text: "Build a shop".into() }, Part::Text { text: "[hints]".into() }],
                ..Message::user("")
            },
            asks(vec![call(
                "p1",
                PLAN,
                json!({ "steps": [step("Read", "doing"), step("Write", "todo")], "decisions": ["SQLite, because it needs no server"] }),
            )]),
            asks(vec![call("a", "read_file", json!({})), call("b", "read_file", json!({}))]),
            asks(vec![call("c", "write_file", json!({})), call("d", "run_tests", json!({}))]),
            Message::user("Use blue."),
            asks(vec![
                call("e", "delete_file", json!({})),
                call("f", "delegate_task", json!({})),
                call("g", "write_file", json!({})),
            ]),
            asks(vec![call(
                "p2",
                PLAN,
                json!({ "steps": [step("Read", "done"), step("Write", "doing")], "decisions": ["SQLite, because it needs no server"] }),
            )]),
        ];
        let lines = vec![
            line("a", "read_file", "read_only", "SUCCEEDED", "Read a.txt"),
            line("b", "read_file", "read_only", "SUCCEEDED", "Read a.txt"),
            Line {
                files: vec!["shop.py".into()],
                ..line("c", "write_file", "changes_files", "SUCCEEDED", "Write shop.py")
            },
            Line { exit_code: Some(1), ..line("d", "run_tests", "runs_programs", "SUCCEEDED", "Run the tests") },
            Line {
                error: "The user said no.".into(),
                ..line("e", "delete_file", "changes_files", "DENIED", "Delete old.py")
            },
            line("f", "delegate_task", "none", "SUCCEEDED", "1 of 1 tasks finished"),
            Line { undone: true, ..line("g", "write_file", "changes_files", "SUCCEEDED", "Write bad.py") },
            line("z", "write_file", "changes_files", "SUCCEEDED", "Write from another run"),
        ];
        let card = Card::of(&turn, &[], &lines);
        assert_eq!((card.goal.as_str(), card.said.as_slice()), ("Build a shop", &["Use blue.".to_string()][..]));
        assert_eq!(finished(&card.plan), 1);
        assert_eq!(card.decisions.len(), 1, "the same decision is kept once");
        assert_eq!(card.looked, ["Read a.txt"]);
        assert_eq!(card.files, ["shop.py"]);
        let text = card.words(2_000);
        for part in [
            "[x] Read\n[>] Write",
            "- Write shop.py\n- Run the tests: it failed with the code 1\n- 1 of 1 tasks finished\n- Write bad.py (the user took this back)",
            "Did not work:\n- Delete old.py: The user said no.",
        ] {
            assert!(text.contains(part), "{part}\n--- is not in\n{text}");
        }
        assert!(!text.contains("another run") && !text.contains("hints"));
        // Only the beginning, as it is when the first steps are put away.
        let early = Card::of(&turn[..3], &turn[3..], &lines);
        assert!(early.done.is_empty() && early.plan[0].state == State::Doing && early.said.is_empty());
    }

    /// A model that reads "looked at" does not look again. So what nobody has seen must not stand there.
    #[test]
    fn what_had_to_wait_was_not_looked_at() {
        let read = |id: &str| call(id, "read_file", json!({}));
        let shown = |id: &str| Message::tool(&read(id), "All of it.");
        let waits = |id: &str, name: Option<&str>| Message {
            kept_as: name.map(str::to_string),
            ..Message::tool(&read(id), not_shown("read_file", name))
        };
        let turn = vec![
            Message::user("Read them all"),
            asks(vec![read("a1"), read("b1"), read("c1"), read("d1"), call("t", "run_tests", json!({}))]),
            shown("a1"),
            waits("b1", None),
            waits("c1", None),
            waits("d1", None),
            waits("t", Some("k1")),
            asks(vec![read("b2"), read("c2")]),
            shown("b2"),
            waits("c2", None),
            asks(vec![read("c3")]),
            shown("c3"),
        ];
        let of = |id: &str| {
            let name = id[..1].to_string();
            line(id, "read_file", "read_only", "SUCCEEDED", &format!("Read {name}.txt"))
        };
        let mut lines = ["a1", "b1", "c1", "d1", "b2", "c2", "c3"].map(of).to_vec();
        lines.push(line("t", "run_tests", "runs_programs", "SUCCEEDED", "Run the tests"));
        let card = Card::of(&turn[..7], &turn[7..], &lines);
        assert_eq!(card.looked, ["Read a.txt"]);
        assert_eq!(card.unseen, ["Read d.txt"], "the other two were asked for once more");
        assert_eq!(card.done, ["Run the tests (read_result with the id k1 shows what came of it)"]);
        assert!(card.words(2_000).contains("not shown yet, because there was no room: Read d.txt"));
        let card = Card::of(&turn[..10], &turn[10..], &lines);
        assert_eq!(
            (card.looked, card.unseen),
            (vec!["Read a.txt".into(), "Read b.txt".into()], vec!["Read d.txt".into()])
        );
        let card = Card::of(&turn, &[], &lines);
        assert_eq!(card.looked, ["Read a.txt", "Read b.txt", "Read c.txt"]);
        // Whoever has read on in it has seen it.
        let mut turn = turn;
        turn.push(asks(vec![call("r", READ_ON, json!({ "id": "k1" }))]));
        assert_eq!(Card::of(&turn, &[], &lines).done, ["Run the tests"]);
    }

    #[test]
    fn a_long_card_leaves_out_what_is_old() {
        let done: Vec<String> = (0..500).map(|i| format!("Write the file number {i}")).collect();
        let card = Card { done, ..Default::default() };
        let text = card.words(300);
        assert!(estimate_text(&text) <= 300 && text.contains("number 499") && !text.contains("number 5\n"), "{text}");
        assert!(text.contains("older ones are not listed"));
    }

    #[test]
    fn a_plan_in_an_odd_form_is_still_read() {
        let of = |args: Value| plan_in(&[asks(vec![call("p", PLAN, args)])]);
        assert_eq!(of(json!({ "steps": "[{\"text\":\"One\",\"state\":\"done\"}]" }))[0].state, State::Done);
        assert_eq!(of(json!({ "steps": ["One", "Two"] })).len(), 2);
        assert_eq!(of(json!({ "steps": [{ "text": "One", "state": "finished?" }] }))[0].state, State::Todo);
        assert!(of(json!({ "steps": 5 })).is_empty() && plan_in(&[]).is_empty());
    }
}
